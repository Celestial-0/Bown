//! Complete local release operations for the first Windows x64 release lane.
//!
//! Operations return facts about completed work. Callers own terminal presentation.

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
