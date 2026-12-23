# Root developer command surface for the nested Rust workspace.
set positional-arguments

manifest := "workspace/Cargo.toml"

default:
    @just --list

# Check Rust formatting without changing files.
fmt:
    cargo fmt --manifest-path {{manifest}} --all -- --check

# Print Cargo workspace metadata.
metadata:
    cargo metadata --manifest-path {{manifest}} --locked --format-version 1

# Compile every workspace target, including developer scripts and acceptance tests.
check:
    cargo check --manifest-path {{manifest}} --locked --workspace --all-targets

# Build the product.
build:
    cargo build --manifest-path {{manifest}} --locked -p bown

# Run Bown with the supplied CLI arguments.
run *args:
    cargo run --manifest-path {{manifest}} --locked -p bown -- "$@"

# Run tests for every workspace package.
test:
    cargo test --manifest-path {{manifest}} --locked --workspace

# Run all acceptance cases. Set BOWN_EXE to exercise an installed CLI.
test-cli:
    cargo test --manifest-path {{manifest}} --locked -p bown-dev --test cli_acceptance

# Run packaging acceptance cases.
test-package:
    cargo test --manifest-path {{manifest}} --locked -p bown-dev --test cli_acceptance -- cases::package::

# Run verification acceptance cases.
test-verify:
    cargo test --manifest-path {{manifest}} --locked -p bown-dev --test cli_acceptance -- cases::verify::

# Verify a prebuilt fixture with an explicit Bown executable without launching the fixture.
candidate bown fixture output:
    cargo run --manifest-path {{manifest}} --locked -p bown-dev --bin candidate -- "$@"

# Generate the Windows GPUI fixture's notices and license ledger.
notices metadata-file notices-file ledger-file:
    cargo run --manifest-path {{manifest}} --locked -p bown-dev --bin notices -- "$@"

# Launch a trusted extracted fixture on Windows. Optionally pass --expect-missing-resource.
native-launch exe working-dir evidence-dir *options:
    cargo run --manifest-path {{manifest}} --locked -p bown-dev --bin native-launch -- "$@"

# Package, inspect and install Bown in a new directory.
release-check output:
    cargo run --manifest-path {{manifest}} --locked -p bown-dev --bin release-check -- "$@"

# Verify a crates.io upload without publishing.
publish-dry-run:
    cargo publish --manifest-path {{manifest}} --locked --dry-run --registry crates-io -p bown
