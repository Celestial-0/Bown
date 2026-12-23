# Bown

The `bown` package provides a CLI and Rust library for preparing and verifying
unsigned release candidates from prebuilt Windows x64 applications. Bown does
not build your application or discover its dependencies.

## Install the CLI

Install Bown 0.0.1 from crates.io on Windows x64 with Rust 1.96.0 or later and
the Windows MSVC C++ tools.

```powershell
cargo install bown --locked
bown --version
```

The CLI also needs the x64 Microsoft Visual C++ runtime. To install a checkout
for development, run `cargo install --path workspace/bown --locked` from the
repository root.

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

`bown::initialize`, `bown::package` and `bown::verify` perform the same operations
and return results for the caller to present. For library-only use, set
`default-features = false` on the `bown` dependency to omit the default `cli`
feature and its Clap dependency.
