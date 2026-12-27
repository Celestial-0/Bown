# ![Bown](documentation/public/bown-logo.svg)

Bown is a toolkit for GPUI apps. Bown 0.0.2 packages and checks apps that
you have already built for Windows x64.

## Install Bown

On Windows x64, install Rust 1.96.0 or later and the Microsoft C++ build tools
(MSVC) to build Bown from the crate. You also need the x64 Microsoft Visual
C++ runtime to run Bown.

The [bown crate on crates.io](https://crates.io/crates/bown) includes both the
CLI and the Rust library. Install the latest published version and check
which version you have.

```powershell
cargo install bown --locked
bown --version
```

To build the CLI from this checkout, run `cargo install --path workspace/bown --locked`
from the repository root. For this build, `bown --version` reports `bown 0.0.2`.

## Package your app

Build your app first. This example uses an existing `project` folder containing
`Demo.exe`. Run the commands from the folder that contains `project`.

1. Create a release configuration.

   ```powershell
   bown init --config project/bown-release.toml --name "Demo App" --app-version 1.2.3 --executable Demo.exe
   ```

2. Edit `project/bown-release.toml` to list the files you need to ship, such as
   images, DLLs and license notices. Use paths relative to the configuration
   file. Bown adds only the extra files you list.
3. Package the app into a new folder outside `project` and check the result.

   ```powershell
   bown package --config project/bown-release.toml --output candidate
   bown verify --inventory candidate/inventory.json
   ```

The output contains an unsigned ZIP (`candidate.zip`) and an inventory
(`inventory.json`) that records what's in it. Verification checks the ZIP
against the inventory without running the app. It can't tell you who made
the ZIP or whether the app is safe. Extract it and test the app separately.

Bown handles packaging and verification. Building, signing, installing and
publishing the app are separate steps.

## Learn more

- [Getting started](documentation/content/docs/guides/getting-started.mdx)
- [Include runtime files](documentation/content/docs/guides/runtime-files.mdx)
- [Rust library](workspace/bown/README.md#rust-library)
- [Windows validation results](documentation/content/docs/validation/index.mdx)
- [Current status and roadmap](documentation/content/docs/project/index.mdx)

## Develop Bown

The CLI and library live in [`workspace/bown`](workspace/bown/). The private
[developer package](workspace/dev/README.md) contains release tools and tests.
Run `just` to list commands and `just test` to run the full test suite.
