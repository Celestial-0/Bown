//! Prepare and verify unsigned release candidates on Windows x64.
//!
//! Bown supports `x86_64-pc-windows-msvc`. Supply a prebuilt PE32+ executable
//! and declare each runtime file your application needs. Bown does not build,
//! sign, install, launch or publish the application.
//!
//! 1. [`initialize`] writes a TOML configuration. Edit it to add file mappings.
//! 2. [`package()`] creates a directory containing `candidate.zip` and a separate
//!    release inventory, `inventory.json`.
//! 3. [`verify()`] checks the ZIP against the supplied inventory without extraction.
//!
//! Each operation returns a receipt or report for the caller to present. For
//! library-only use, set `default-features = false` on the `bown` dependency
//! to omit the `cli` feature and its argument parser.
//!
//! # Check an existing candidate
//!
//! This example reads `candidate/inventory.json` and the ZIP in the same
//! directory without writing any files. Both files are unsigned. Anyone who
//! replaces both can make them match. Verification cannot authenticate the
//! publisher or tell you whether the application is safe to run.
//!
//! ```no_run
//! use std::path::Path;
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let report = bown::verify(Path::new("candidate/inventory.json"))?;
//!     println!(
//!         "{} matches the inventory ({} files)",
//!         report.archive_filename, report.payload_count
//!     );
//!     Ok(())
//! }
//! ```
//!
//! # Filesystem and errors
//!
//! Use stable directories under your control. Bown checks paths for symlinks and
//! Windows reparse points and denies write and delete sharing on open inputs.
//! These checks cannot prevent concurrent changes to the directory tree.
//!
//! Initialization and packaging stage their output beside its final path, then
//! move it into place without replacing existing files or directories. Success
//! means local completion; it does not guarantee persistence after power loss.
//! On failure, format the returned [`anyhow::Error`] with `{error:#}` to include
//! its causes. If removing temporary files also failed, see [`OperationFailure`].

mod contract;
mod init;
mod native;
mod package;
mod pe;
mod stream;
mod verify;

pub use init::{InitOptions, InitReceipt, initialize};
pub use native::{CleanupFailure, OperationFailure};
pub use package::{PackageReceipt, package};
pub use verify::{IntegrityReport, verify};

const ARCHIVE_FILE: &str = "candidate.zip";
const MAX_ARCHIVE_BYTES: u64 = contract::MAX_TOTAL_PAYLOAD_BYTES + contract::INVENTORY_MAX_BYTES;
