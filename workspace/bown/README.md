# Bown

Bown 0.0.2 provides a CLI and a Rust library for preparing and verifying
unsigned release candidates from prebuilt Windows x64 applications. You build
the application and specify the files it needs at runtime.

## Install the CLI

On Windows x64, install Rust 1.96.0 or later and the Microsoft C++ build tools
(MSVC). Use Cargo to install the latest [published crate](https://crates.io/crates/bown)
and check its version.

```powershell
cargo install bown --locked
bown --version
```

The CLI also needs the x64 Microsoft Visual C++ runtime. Your application may
have its own runtime requirements.

To install from a Bown 0.0.2 checkout, run `cargo install --path workspace/bown --locked`
from the repository root. For that build, `bown --version` reports `bown 0.0.2`.

## Prepare and verify a release candidate

1. Use `bown init` to write a versioned TOML configuration from your application
   identity and prebuilt executable. Edit it to declare each runtime resource,
   DLL and notice.
2. Run `bown package` to create an unsigned `candidate.zip` and a separate
   release inventory, `inventory.json`, in a new directory.
3. Run `bown verify` to check the archive and payload bytes against the supplied
   inventory without extracting or executing the application.

Anyone who can replace both files can make them match. Verification does not
authenticate the publisher or establish that the application is safe to run.
Bown does not sign, install, update or publish applications.

## Rust library

The [Rust API](https://docs.rs/bown/) exposes `bown::initialize`, `bown::package`
and `bown::verify`. They return results for the caller to present. For library-only
use, set `default-features = false` on the `bown` dependency to omit the default
`cli` feature and its Clap dependency.

The `examples/verify.rs` example calls `bown::verify` without extracting the
ZIP. From the repository root, pass the path to an existing inventory.

```powershell
cargo run --manifest-path workspace/Cargo.toml --locked -p bown --no-default-features --example verify -- candidate/inventory.json
```
