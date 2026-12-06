//! Exercises the release CLI and preservation rules using disposable Linux trees.
#![deny(missing_docs)]

use std::process::Command;

/// Starts the same executable that a local release user would invoke.
fn foldermerge() -> Command {
    Command::new(env!("CARGO_BIN_EXE_foldermerge"))
}

/// Keeps the published option allowlist synchronized with the actual CLI.
#[test]
fn help_lists_exactly_the_supported_options() {
    let output = foldermerge().arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("Usage: foldermerge [OPTIONS] <BASE> <NEW>"));
    let mut options: Vec<_> = help
        .lines()
        .filter(|line| line.trim_start().starts_with('-'))
        .flat_map(|line| {
            line.split_whitespace()
                .take_while(|word| word.starts_with('-'))
        })
        .map(|option| option.trim_end_matches(','))
        .collect();
    options.sort_unstable();
    assert_eq!(
        options,
        ["--dry-run", "--help", "--threads", "--version", "-V", "-h"]
    );

    for deferred in [
        "--compare",
        "--backup",
        "--keep-both",
        "--diff",
        "--json",
        "--exclude",
        "--cache",
        "--reflink",
        "--resume",
        "--interactive",
        "--skip-existing",
        "--overwrite",
    ] {
        let result = foldermerge()
            .args(["unused-base", "unused-new", deferred])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{deferred}");
    }
}

#[cfg(target_os = "linux")]
mod linux {
    //! Drives actual terminal prompts through a pseudoterminal with a deadline.

    use std::{
        collections::BTreeMap,
        ffi::{CStr, OsStr},
        fs::{self, File},
        io::{self, Read, Write},
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::{
                ffi::OsStrExt,
                fs::{OpenOptionsExt, symlink},
            },
        },
        path::{Path, PathBuf},
        process::{Output, Stdio},
        time::{Duration, Instant},
    };

    use super::foldermerge;

    /// Marks the end of a complete approval prompt.
    const PROMPT_END: &[u8] = b"[y/N/q] ";

    /// Prevents a broken prompt or child from hanging the suite.
    const TERMINAL_TIMEOUT: Duration = Duration::from_secs(10);

    /// One test fixture entry captured without following links.
    #[derive(Debug, PartialEq, Eq)]
    enum Entry {
        /// A directory at this exact relative path.
        Directory,
        /// Bytes of a regular file.
        File(Vec<u8>),
        /// The native symlink target.
        Link(PathBuf),
    }

    /// Captures paths and bytes from a disposable tree without opening link targets.
    fn snapshot(root: &Path) -> BTreeMap<PathBuf, Entry> {
        walkdir::WalkDir::new(root)
            .min_depth(1)
            .into_iter()
            .map(|entry| {
                let entry = entry.unwrap();
                let path = entry.path();
                let kind = if entry.file_type().is_symlink() {
                    Entry::Link(fs::read_link(path).unwrap())
                } else if entry.file_type().is_dir() {
                    Entry::Directory
                } else {
                    Entry::File(fs::read(path).unwrap())
                };
                (path.strip_prefix(root).unwrap().to_owned(), kind)
            })
            .collect()
    }

    /// Opens a PTY without exposing its descriptors to other test subprocesses.
    fn terminal_pair() -> io::Result<(File, File)> {
        // SAFETY: posix_openpt accepts the supplied open flags and returns a new fd.
        let fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
        if fd == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: The successful call returned an owned descriptor.
        let master = unsafe { File::from_raw_fd(fd) };
        // SAFETY: This descriptor is a live PTY master.
        if unsafe { libc::grantpt(fd) } == -1 || unsafe { libc::unlockpt(fd) } == -1 {
            return Err(io::Error::last_os_error());
        }

        let mut name = [0; 128];
        // SAFETY: ptsname_r writes at most the supplied length into name and
        // NUL-terminates the slave path on success. The master stays open.
        let rc = unsafe { libc::ptsname_r(fd, name.as_mut_ptr(), name.len()) };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }
        // SAFETY: The successful ptsname_r initialized a NUL-terminated path.
        let name = unsafe { CStr::from_ptr(name.as_ptr()) };
        let slave = File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY)
            .open(OsStr::from_bytes(name.to_bytes()))?;
        Ok((master, slave))
    }

    /// Drains terminal output and replies only once a whole named prompt is visible.
    fn answer_prompts(
        terminal: &mut File,
        replies: &[(&str, &[u8])],
    ) -> io::Result<(Vec<String>, String)> {
        let deadline = Instant::now() + TERMINAL_TIMEOUT;
        let mut pending = Vec::new();
        let mut received = Vec::new();
        let mut transcript = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let mut fd = libc::pollfd {
                fd: terminal.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: The kernel can examine the one initialized pollfd, and its
            // descriptor remains owned by terminal throughout the wait.
            let ready = unsafe { libc::poll(&mut fd, 1, remaining.as_millis() as libc::c_int) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if ready == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "CLI terminal did not close",
                ));
            }

            let mut buffer = [0; 1024];
            let n = match terminal.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                // Linux reports EIO on the master after the last slave closes.
                Err(error) if error.raw_os_error() == Some(libc::EIO) => break,
                Err(error) => return Err(error),
            };
            pending.extend_from_slice(&buffer[..n]);
            transcript.extend_from_slice(&buffer[..n]);
            while let Some(end) = pending
                .windows(PROMPT_END.len())
                .position(|tail| tail == PROMPT_END)
            {
                let prompt = String::from_utf8_lossy(&pending[..end]);
                let expected = replies
                    .iter()
                    .find(|(name, _)| prompt.contains(&format!("Replace {name:?} ")));
                let Some((name, answer)) = expected else {
                    return Err(io::Error::other(format!(
                        "unexpected terminal prompt {prompt:?}"
                    )));
                };
                if received.iter().any(|previous| previous == name) {
                    return Err(io::Error::other(format!(
                        "duplicate terminal prompt for {name}"
                    )));
                }
                received.push((*name).to_owned());
                terminal.write_all(answer)?;
                pending.drain(..end + PROMPT_END.len());
            }
        }
        Ok((received, String::from_utf8_lossy(&transcript).into_owned()))
    }

    /// Executes write mode with real terminal input and reaps the child even on timeout.
    fn interactive(
        base: &Path,
        incoming: &Path,
        replies: &[(&str, &[u8])],
    ) -> (Output, Vec<String>, String) {
        let (mut master, slave) = terminal_pair().unwrap();
        let mut child = foldermerge()
            .args([base, incoming])
            .args(["--threads", "8"])
            .stdin(slave.try_clone().unwrap())
            .stderr(slave)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let result = answer_prompts(&mut master, replies);
        if result.is_err() {
            let _ = child.kill();
        }
        let output = child.wait_with_output().unwrap();
        let (prompts, transcript) = result.unwrap();
        (output, prompts, transcript)
    }

    /// Proves dry-run, selective approval, and repeat merge preserve every other entry.
    #[test]
    fn mixed_release_merge_preserves_unapproved_files() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().join("base");
        let incoming = fixture.path().join("incoming");
        let outside = fixture.path().join("outside");
        fs::create_dir_all(base.join("base-only")).unwrap();
        fs::create_dir_all(incoming.join("new/empty")).unwrap();
        fs::create_dir_all(incoming.join("blocked")).unwrap();
        fs::create_dir_all(incoming.join("dangling")).unwrap();
        fs::write(&outside, b"outside").unwrap();
        fs::write(base.join("base-only/original"), b"original only").unwrap();
        fs::write(base.join("blocked"), b"keep file").unwrap();
        symlink("missing", base.join("dangling")).unwrap();
        symlink(&outside, incoming.join("external-link")).unwrap();
        fs::write(incoming.join("blocked/hidden"), b"never added").unwrap();
        fs::write(incoming.join("new/added"), b"new bytes").unwrap();
        for root in [&base, &incoming] {
            fs::write(root.join("identical"), b"same").unwrap();
        }
        for name in ["approve", "decline"] {
            fs::write(base.join(name), b"before").unwrap();
            fs::write(incoming.join(name), b"after!").unwrap();
        }
        let before_base = snapshot(&base);
        let before_incoming = snapshot(&incoming);

        let preview = foldermerge()
            .args([&base, &incoming])
            .args(["--dry-run", "--threads", "8"])
            .output()
            .unwrap();
        assert!(
            preview.status.success(),
            "{}",
            String::from_utf8_lossy(&preview.stderr)
        );
        assert!(preview.stderr.is_empty());
        let listing = String::from_utf8(preview.stdout).unwrap();
        assert!(listing.contains("Planned file additions: 1"));
        assert!(listing.contains("Changed files awaiting approval: 2"));
        assert!(listing.contains("Type conflicts skipped: 2"));
        assert_eq!(snapshot(&base), before_base);
        assert_eq!(snapshot(&incoming), before_incoming);

        let mut original_handle = File::open(base.join("approve")).unwrap();
        let replies: &[(&str, &[u8])] = &[("approve", b"Y\n"), ("decline", b"N\n")];
        let (result, prompts, transcript) = interactive(&base, &incoming, replies);
        assert!(result.status.success(), "{transcript}");
        assert_eq!(prompts.len(), 2, "{transcript}");
        assert_eq!(
            transcript
                .matches("(base 6 bytes, incoming 6 bytes)?")
                .count(),
            2
        );
        let listing = String::from_utf8(result.stdout).unwrap();
        assert!(listing.contains("REPLACED FILE: \"approve\""));
        assert!(listing.contains("SKIP (replacement declined): \"decline\""));
        assert!(listing.contains("Files added: 1"));
        assert!(listing.contains("Directories added: 2"));
        assert!(listing.contains("Files replaced: 1"));
        assert!(listing.contains("Type conflicts skipped: 2"));
        assert!(listing.contains("Unsupported entries skipped: 1"));

        let mut expected = before_base;
        expected.insert("new".into(), Entry::Directory);
        expected.insert("new/empty".into(), Entry::Directory);
        expected.insert("new/added".into(), Entry::File(b"new bytes".to_vec()));
        expected.insert("approve".into(), Entry::File(b"after!".to_vec()));
        assert_eq!(snapshot(&base), expected);
        assert_eq!(snapshot(&incoming), before_incoming);
        assert_eq!(fs::read(&outside).unwrap(), b"outside");
        let mut original = Vec::new();
        original_handle.read_to_end(&mut original).unwrap();
        assert_eq!(original, b"before");

        let replay = foldermerge()
            .args([&base, &incoming])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(replay.status.success());
        let listing = String::from_utf8(replay.stdout).unwrap();
        assert!(listing.contains("Files added: 0"));
        assert!(listing.contains("Files replaced: 0"));
        assert!(listing.contains("Changed conflicts skipped: 1 (declined: 0, no terminal: 1)"));
        assert_eq!(snapshot(&base), expected);
        assert_eq!(snapshot(&incoming), before_incoming);
    }

    /// Verifies that terminal EOF cancels without implicitly approving a replacement.
    #[test]
    fn terminal_eof_preserves_both_versions() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().join("base");
        let incoming = fixture.path().join("incoming");
        fs::create_dir(&base).unwrap();
        fs::create_dir(&incoming).unwrap();
        fs::write(base.join("changed"), b"before").unwrap();
        fs::write(incoming.join("changed"), b"after!").unwrap();

        let (result, prompts, transcript) = interactive(&base, &incoming, &[("changed", b"\x04")]);
        assert_eq!(result.status.code(), Some(1), "{transcript}");
        assert_eq!(prompts, ["changed"]);
        assert!(transcript.contains("CANCELLED:"), "{transcript}");
        let listing = String::from_utf8(result.stdout).unwrap();
        assert!(listing.contains("Files replaced: 0"));
        assert!(listing.contains("Errors: 0"));
        assert_eq!(fs::read(base.join("changed")).unwrap(), b"before");
        assert_eq!(fs::read(incoming.join("changed")).unwrap(), b"after!");
    }
}
