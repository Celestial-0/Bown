#![doc = env!("CARGO_PKG_DESCRIPTION")]
//!
//! Use the Rust library to prepare and verify Windows x64 MSVC or Linux x64
//! GNU release candidates. Supply a prebuilt PE32+ or ELF64 executable for the
//! selected target. Bown does not build, sign, install, start or publish the application.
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
//! Anyone who replaces both files can make them match. A match alone cannot
//! identify the publisher. No check shows that the application is safe to run.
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
//! # Require additional checks
//!
//! Obtain the expected principal, public keys and layout rules independently
//! of the candidate. A detached OpenSSH Ed25519 signature covers the exact
//! inventory bytes in the `bown-inventory` namespace. The policy applies at
//! verification time. It does not establish a signing date or authorize an update.
//! The layout rules name files relative to the executable inside the archive.
//! Static Windows import inspection is advisory and unavailable for Linux inputs.
//!
//! ```no_run
//! use bown::{PublisherPolicy, VerificationOptions, verify_with_options};
//! use std::path::Path;
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let options = VerificationOptions::default()
//!         .with_publisher(PublisherPolicy {
//!             signature: Path::new("inventory.json.sig"),
//!             allowed_signers: Path::new("policy/allowed_signers"),
//!             principal: "release@example.org",
//!             revoked_keys: Some(Path::new("policy/revoked_keys")),
//!         })
//!         .with_expected_layout(Path::new("policy/rules.toml"))
//!         .with_imports();
//!     let report = verify_with_options(Path::new("candidate/inventory.json"), options)?;
//!     println!("{} files verified", report.integrity.payload_count);
//!     Ok(())
//! }
//! ```
//!
//! # Filesystem and errors
//!
//! Use stable directories under your control. Bown rejects linked path
//! components, Windows reparse points and nonregular input files. On Windows,
//! it blocks write and delete access while it holds an input file open. Unix
//! descriptors do not prevent concurrent writes or directory-tree changes.
//!
//! For initialization and packaging, Bown prepares the output in a staging
//! directory next to the final path. It then moves the output to that path.
//! It does not replace existing files or directories. A power failure can
//! cause data loss even after the operation succeeds.
//!
//! To include the causes of an error, format the [`anyhow::Error`] with
//! `{error:#}`. If cleanup also fails, see [`OperationFailure`].

mod contract;
mod elf;
mod init;
mod native;
mod package;
mod pe;
mod stream;
#[cfg(test)]
mod test_pe;
mod verify;

pub use init::{InitOptions, InitReceipt, initialize};
pub use native::{CleanupFailure, OperationFailure};
pub use package::{PackageReceipt, package};
pub use verify::{
    ImportAdvisory, ImportLocation, ImportReport, IntegrityReport, LayoutAssertionReport,
    PublisherPolicy, PublisherReport, VerificationOptions, VerificationReport, verify,
    verify_with_options,
};

const ARCHIVE_FILE: &str = "candidate.zip";
const MAX_ARCHIVE_BYTES: u64 = contract::MAX_TOTAL_PAYLOAD_BYTES + contract::INVENTORY_MAX_BYTES;
