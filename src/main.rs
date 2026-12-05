//! Entry point for the FolderMerge command-line interface.
#![deny(missing_docs)]

mod cli;

use std::process::ExitCode;

/// Dispatches command-line handling and returns its process exit status.
fn main() -> ExitCode {
    cli::run()
}
