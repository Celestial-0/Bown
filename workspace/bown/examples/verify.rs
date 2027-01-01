//! Check a ZIP archive against the inventory in the same directory.
//! This example does not extract files. Run this command from the Cargo workspace.
//! `cargo run -p bown --no-default-features --example verify -- candidate/inventory.json`
//! To also check independent layout rules, add their path after the inventory:
//! `cargo run -p bown --no-default-features --example verify -- candidate/inventory.json rules.toml`

use std::env;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

fn main() -> io::Result<ExitCode> {
    let mut args = env::args_os().skip(1);
    let Some(inventory) = args.next() else {
        writeln!(
            io::stderr(),
            "Usage: verify <path-to-inventory.json> [path-to-layout-rules.toml]"
        )?;
        return Ok(ExitCode::from(2));
    };
    let expected_layout = args.next();
    if args.next().is_some() {
        writeln!(
            io::stderr(),
            "Usage: verify <path-to-inventory.json> [path-to-layout-rules.toml]"
        )?;
        return Ok(ExitCode::from(2));
    }

    let result = match expected_layout {
        Some(path) => bown::verify_with_options(
            Path::new(&inventory),
            bown::VerificationOptions::default().with_expected_layout(Path::new(&path)),
        )
        .map(|report| report.integrity),
        None => bown::verify(Path::new(&inventory)),
    };
    let report = match result {
        Ok(report) => report,
        Err(error) => {
            writeln!(io::stderr(), "Verification failed: {error:#}")?;
            return Ok(ExitCode::FAILURE);
        }
    };

    writeln!(
        io::stdout(),
        "{} ({} bytes, {} files) matches the unsigned inventory.\n\
         A match cannot identify the publisher or show that the application is safe to run.",
        report.archive_filename,
        report.archive_size_bytes,
        report.payload_count
    )?;
    Ok(ExitCode::SUCCESS)
}
