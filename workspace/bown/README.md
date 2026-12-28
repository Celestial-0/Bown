# Bown

Bown is a command-line toolkit for GPUI developers.

Bown 0.0.2 supports Windows x64 only. It packages prebuilt applications into
unsigned ZIP archives and verifies their contents offline.

The crate contains the command-line interface (CLI) and a Rust library.
Both use the executable and the runtime files that you specify.

## Install the CLI

Install Rust 1.96.0 or later and the Microsoft C++ build tools (MSVC).
Use Cargo to install the latest [published crate](https://crates.io/crates/bown).
Then check the version number.

```powershell
cargo install bown --locked
bown --version
```

The CLI needs the x64 Microsoft Visual C++ runtime. Your application can
have other runtime requirements.

To install from this checkout, run `cargo install --path workspace/bown --locked`
from the repository root. For this build, `bown --version` shows `bown 0.0.2`.

## Prepare and verify a release candidate

1. Run `bown init` with the application name, version and path to the prebuilt
   executable. This command creates a TOML configuration file.
2. List each resource, DLL and notice in the configuration file.
3. Run `bown package` to create a release candidate. Bown writes the unsigned
   archive `candidate.zip` and the inventory `inventory.json` in a new directory.
4. Run `bown verify` to compare the archive and each file with the inventory.
   Bown does not extract files or run the application.

Anyone who can replace the archive and the inventory can make them match.
Verification cannot identify the publisher or show that the application is safe to run.
Bown does not sign, install, update or publish applications.

## Rust library

The [Rust API](https://docs.rs/bown/) provides `bown::initialize`, `bown::package`
and `bown::verify`. Your code controls how to show the results. To use only the
library, set `default-features = false` on the `bown` dependency. This setting
excludes the `cli` feature and its Clap dependency.

The example in `examples/verify.rs` calls `bown::verify` without extracting the
archive. Run the example from the repository root with the path to an existing inventory.

```powershell
cargo run --manifest-path workspace/Cargo.toml --locked -p bown --no-default-features --example verify -- candidate/inventory.json
```
