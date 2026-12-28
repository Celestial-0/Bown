#![doc = env!("CARGO_PKG_DESCRIPTION")]
//!
//! Use the Rust library to prepare and verify a release candidate for
//! `x86_64-pc-windows-msvc`. Supply a prebuilt PE32+ executable. Bown does
//! not build, sign, install, start or publish the application.
//!
//! 1. Call [`initialize`] to create a TOML configuration file.
//! 2. Add a file mapping for each runtime file and license notice.
//! 3. Call [`package()`] to create `candidate.zip` and `inventory.json` in a new directory.
//! 4. Call [`verify()`] to compare the ZIP archive with the inventory.
//!
//! Each function returns a receipt or a report. Your code controls how to
//! show the results. To use only the library, set `default-features = false`
//! on the `bown` dependency. This setting excludes the `cli` feature and its
//! argument parser.
//!
//! # Check an existing candidate
//!
//! This example reads `candidate/inventory.json` and the ZIP archive in the
//! same directory. It does not write or extract any files.
//!
//! Both files are unsigned. Anyone who replaces both files can make them
//! match. Verification cannot identify the publisher or show that the
//! application is safe to run.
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
//! Use stable directories under your control. Bown checks paths for symbolic
//! links and Windows reparse points. On Windows, it blocks write and delete
//! access while it holds an input file open. These checks cannot prevent
//! concurrent changes to the directory tree.
//!
//! For initialization and packaging, Bown prepares the output in a staging
//! directory next to the final path. It then moves the output to that path.
//! It does not replace existing files or directories. A power failure can
//! cause data loss even after the operation succeeds.
//!
//! To include the causes of an error, format the [`anyhow::Error`] with
//! `{error:#}`. If cleanup also fails, see [`OperationFailure`].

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
