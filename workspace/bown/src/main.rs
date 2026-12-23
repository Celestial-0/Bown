mod presentation;

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "bown",
    version,
    about = "Prepare an unsigned Windows x64 ZIP candidate from a prebuilt executable and explicit runtime files.",
    long_about = "Bown supports `init`, `package` and `verify`. Initialization creates explicit release configuration without building or discovering a project. Packaging copies a configured x86-64 Windows PE executable and explicit runtime files (assets, DLLs and notices) into a deterministic unsigned ZIP candidate with an external JSON inventory. Verification compares archive and payload bytes with that inventory without extraction or execution; it does not establish who published it, portability, installability, or safety to execute. Signing, installation and publishing are not implemented."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create release configuration from explicit application identity and a prebuilt executable.
    Init {
        /// New TOML configuration file; its parent directory must already exist.
        #[arg(long, value_name = "FILE")]
        config: PathBuf,
        /// Application name (1–64 ASCII bytes); independent from the Bown tool name.
        #[arg(long)]
        name: String,
        /// Application SemVer version; independent from the Bown CLI version.
        #[arg(long, value_name = "VERSION")]
        app_version: String,
        /// Prebuilt executable source, relative to the CONFIG directory; use '/' separators.
        #[arg(long, value_name = "SOURCE")]
        executable: String,
        /// Executable path inside the archive; defaults to the source filename (ASCII policy).
        #[arg(long, value_name = "PATH")]
        destination: Option<String>,
        /// Release target (only Windows x64 MSVC is supported).
        #[arg(long, default_value = "x86_64-pc-windows-msvc")]
        target: String,
    },
    /// Package a prebuilt x86-64 Windows executable and declared files into a fresh candidate directory.
    Package {
        /// Versioned TOML release configuration (paths within it are config-relative).
        #[arg(long, value_name = "FILE")]
        config: PathBuf,
        /// New output directory; its parent must already exist.
        #[arg(long, value_name = "DIR")]
        output: PathBuf,
    },
    /// Check a candidate archive against its external inventory without extracting or executing it.
    Verify {
        /// Versioned release inventory; the ZIP must be its safe regular sibling named in the inventory.
        #[arg(long, value_name = "FILE")]
        inventory: PathBuf,
    },
}

fn main() -> std::process::ExitCode {
    match Cli::try_parse() {
        Ok(cli) => presentation::exit_status(run(cli.command)),
        Err(error) => presentation::arguments(&error),
    }
}

fn run(command: Command) -> anyhow::Result<()> {
    match command {
        Command::Init {
            config,
            name,
            app_version,
            executable,
            destination,
            target,
        } => {
            let receipt = bown::initialize(bown::InitOptions {
                config_path: config,
                name,
                app_version,
                executable,
                destination,
                target,
            })?;
            presentation::initialized(&receipt)
        }
        Command::Package { config, output } => {
            let receipt = bown::package(&config, &output)?;
            presentation::packaged(&receipt)
        }
        Command::Verify { inventory } => {
            let report = bown::verify(&inventory)?;
            presentation::verified(&report)
        }
    }
}
