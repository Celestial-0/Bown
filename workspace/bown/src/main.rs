mod presentation;

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "bown",
    version,
    about,
    long_about = concat!(
        env!("CARGO_PKG_DESCRIPTION"),
        "\n\nSupply a PE32+ executable for x86_64-pc-windows-msvc. ",
        "Bown does not search for a project or build the application.",
        "\n\n1. Run `bown init` to create a TOML configuration file.",
        "\n2. List each runtime file in the configuration file, including resources, DLLs and notices.",
        "\n3. Run `bown package` to create a deterministic ZIP archive and a separate JSON inventory.",
        "\n4. Run `bown verify` to compare the archive and its contents with the inventory.",
        "\n\nBown does not extract or run files during verification. ",
        "A match does not identify the publisher or show that the application is safe to run. ",
        "Test installation and operation on each target system separately. ",
        "Bown does not sign, install or publish applications."
    )
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create a configuration file for a prebuilt application.
    Init {
        /// Path to a new TOML configuration file in an existing directory.
        #[arg(long, value_name = "FILE")]
        config: PathBuf,
        /// Name of your application (1 to 64 ASCII bytes).
        #[arg(long)]
        name: String,
        /// Version of your application in SemVer format. This value is independent of the Bown version.
        #[arg(long, value_name = "VERSION")]
        app_version: String,
        /// Path to the executable relative to the configuration directory. Use '/' as the separator.
        #[arg(long, value_name = "SOURCE")]
        executable: String,
        /// ASCII path in the ZIP archive. The default is the source filename.
        #[arg(long, value_name = "PATH")]
        destination: Option<String>,
        /// Release target (Windows x64 MSVC only).
        #[arg(long, default_value = "x86_64-pc-windows-msvc")]
        target: String,
    },
    /// Create a ZIP archive and an inventory in a new directory.
    Package {
        /// Path to the TOML configuration file. Source paths are relative to its directory.
        #[arg(long, value_name = "FILE")]
        config: PathBuf,
        /// Path to a new output directory. The parent directory must exist.
        #[arg(long, value_name = "DIR")]
        output: PathBuf,
    },
    /// Check the ZIP archive against its inventory without extracting files.
    Verify {
        /// Path to the JSON inventory. The ZIP archive it names must be a regular file in the same directory.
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
