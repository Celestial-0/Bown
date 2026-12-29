<p align="center">
  <a href="https://bown.vercel.app/media/bown-launch-x.mp4"><img src="https://bown.vercel.app/media/bown-launch-x.webp" alt="A paper swallow carries a GPUI app’s SVG as Bown packages six files into an unsigned ZIP and checks it against the inventory. Open this silent loop to watch the full film with sound." width="100%"></a>
</p>

<p align="center">
  <a href="https://bown.vercel.app/media/bown-launch-x.mp4"><strong>Watch the 40-second launch film with sound</strong></a>
</p>

# Bown is a command-line toolkit for GPUI developers.

Bown 0.0.2 supports Windows x64 only. It packages prebuilt applications into
unsigned ZIP archives and verifies their contents offline.

## Install Bown

To build Bown, install Rust 1.96.0 or later and the Microsoft C++ build tools
(MSVC). To run Bown, install the x64 Microsoft Visual C++ runtime.

The [bown crate on crates.io](https://crates.io/crates/bown) contains the
command-line interface (CLI) and the Rust library. Install the latest
published version. Then check the version number.

```powershell
cargo install bown --locked
bown --version
```

To install the CLI from this checkout, run `cargo install --path workspace/bown --locked`
from the repository root. For this build, `bown --version` shows `bown 0.0.2`.

<a name="package-your-app"></a>

## Package your application

Build your application first. This example uses `Demo.exe` in the `project`
directory. Run the commands from the parent directory of `project`.

1. Create a configuration file.

   ```powershell
   bown init --config project/bown-release.toml --name "Demo App" --app-version 1.2.3 --executable Demo.exe
   ```

2. In `project/bown-release.toml`, list each required resource, DLL and license
   notice. Source paths are relative to the directory that contains the
   configuration file. Bown includes only the files you list.
3. Package the application in a new directory outside `project`.

   ```powershell
   bown package --config project/bown-release.toml --output candidate
   ```

4. Compare the ZIP archive with the inventory.

   ```powershell
   bown verify --inventory candidate/inventory.json
   ```

The `candidate` directory contains the unsigned ZIP archive (`candidate.zip`)
and its inventory (`inventory.json`). The inventory lists the files in the
archive. `bown verify` checks the archive without running the application.
The check cannot identify the publisher or show that the application is safe
to run. Test the extracted application separately.

Use separate tools to build, sign, install and publish the application.

## Learn more

- [Getting started](documentation/content/docs/guides/getting-started.mdx)
- [Include runtime files](documentation/content/docs/guides/runtime-files.mdx)
- [Rust library](workspace/bown/README.md#rust-library)
- [Windows validation results](documentation/content/docs/validation/index.mdx)
- [Current status and roadmap](documentation/content/docs/project/index.mdx)

## Develop Bown

The [`workspace/bown`](workspace/bown/) directory contains the CLI and the
Rust library. The private [developer package](workspace/dev/README.md)
contains the release tools and tests. Run `just` to list the commands.
Use `just test` for the regular test suite. Run the desktop checks separately.
