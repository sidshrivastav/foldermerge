//! Converts exactly one completed terminal response into a per-file decision.

use std::{
    io::{self, BufRead, Read, Write},
    path::Path,
};

use crate::constants::MAX_PROMPT_LINE_BYTES;

/// The relative path and exact byte sizes observed for a regular-file conflict.
#[derive(Debug)]
pub struct Conflict<'a> {
    /// The native path within both roots. Display it escaped in terminal prompts.
    pub relative_path: &'a Path,
    /// The size of the observed base version in bytes.
    pub base_bytes: u64,
    /// The size of the observed incoming version in bytes.
    pub incoming_bytes: u64,
}

/// One decision about the current file, with no effect on later approvals.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    /// Authorizes replacement of the presented source and destination versions only.
    Approve,
    /// Preserves the base entry and continues.
    Reject,
    /// Stops before the current and remaining entries.
    Cancel,
    /// Preserves the base entry because a terminal prompt is unavailable.
    Unavailable,
}

/// Prompts for one decision if both input and prompt output are terminals.
///
/// The caller supplies terminal availability separately so tests can inject
/// streams. Only a complete Y response approves. Empty or invalid lines decline,
/// and Q or an incomplete line cancels. Oversized responses are incomplete. Input and output failures are returned to the
/// executor, which stops scheduling work after a failed prompt.
///
/// # Errors
///
/// Returns any error encountered while displaying the prompt or reading input.
pub fn resolve(
    conflict: &Conflict<'_>,
    terminal_available: bool,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> io::Result<Decision> {
    if !terminal_available {
        return Ok(Decision::Unavailable);
    }
    write!(
        output,
        "Replace {:?} (base {} bytes, incoming {} bytes)? [y/N/q] ",
        conflict.relative_path, conflict.base_bytes, conflict.incoming_bytes
    )?;
    output.flush()?;

    let mut response = Vec::new();
    input
        .take(MAX_PROMPT_LINE_BYTES)
        .read_until(b'\n', &mut response)?;
    if !response.ends_with(b"\n") {
        return Ok(Decision::Cancel);
    }
    let answer = response.trim_ascii();
    if answer.eq_ignore_ascii_case(b"y") {
        Ok(Decision::Approve)
    } else if answer.eq_ignore_ascii_case(b"q") {
        Ok(Decision::Cancel)
    } else {
        Ok(Decision::Reject)
    }
}
