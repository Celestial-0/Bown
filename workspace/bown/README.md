# Bown

Bown is a command-line toolkit for GPUI developers.

Bown 0.0.3 supports Windows x64 and Linux x64 release inputs. It packages
prebuilt applications into unsigned ZIP archives and verifies their contents offline.

The crate contains the command-line interface (CLI) and a Rust library.
Both use the executable and the runtime files that you specify.

## Install the CLI

Install Rust 1.96.0 or later. On Windows, install the Microsoft C++ build tools (MSVC).
Use Cargo to install the latest [published crate](https://crates.io/crates/bown).
Then check the version number.

```powershell
cargo install bown --locked
bown --version
```

On Windows, the CLI needs the x64 Microsoft Visual C++ runtime. Your application
can have other runtime requirements.

To install from this checkout, run `cargo install --path workspace/bown --locked`
from the repository root. For this build, `bown --version` shows `bown 0.0.3`.

## Prepare and verify a release candidate

1. Run `bown init` with the application name, version and path to the prebuilt
   executable. This command creates a TOML configuration file.
2. List each resource, library and notice in the configuration file.
3. Run `bown package` to create a release candidate. Bown writes the unsigned
   archive `candidate.zip` and the inventory `inventory.json` in a new directory.
4. Run `bown verify` to compare the archive and each file with the inventory.
   Bown does not extract files or run the application.

The default release target is `x86_64-pc-windows-msvc`. For a Linux x64 release
input, pass `--target x86_64-unknown-linux-gnu` to `bown init`. Linux requires
an ELF64 executable for x86-64.

Anyone who can replace the archive and the inventory can make them match.
A match alone cannot identify the publisher. To check a detached OpenSSH
signature, supply `--signature`, `--allowed-signers` and `--principal` together.
Use your own publisher policy. Add `--revoked-keys` to exclude revoked keys.
Use `--expect` to check independent layout rules. The optional `--imports`
scan reports static Windows DLL imports. Missing DLLs cause warnings.
None of these checks shows that the application is safe to run.
Bown does not sign, install, update or publish applications.

## Rust library

The [Rust API](https://docs.rs/bown/) provides `bown::initialize`, `bown::package`
and `bown::verify`. Your code controls how to show the results. To use only the
library, set `default-features = false` on the `bown` dependency. This setting
excludes the `cli` feature and its Clap dependency.

`bown::verify_with_options` accepts `VerificationOptions` and returns a
`VerificationReport`. Use `with_publisher` for a detached Ed25519 signature
and an independent `PublisherPolicy`. Use `with_expected_layout` for file
requirements and `with_imports` for import advice.

Run `workspace/bown/examples/verify.rs` from the repository root. The first
command checks integrity. The second also requires the files in your TOML
rules. Both commands leave the archive intact.

```powershell
cargo run --manifest-path workspace/Cargo.toml --locked -p bown --no-default-features --example verify -- candidate/inventory.json
cargo run --manifest-path workspace/Cargo.toml --locked -p bown --no-default-features --example verify -- candidate/inventory.json policy/rules.toml
```
