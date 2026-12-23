# Windows GPUI fixture

This independently authored `MIT OR Apache-2.0` application provides example
input for Bown's local Windows x64 packaging workflow. It is a separate Cargo
workspace; building the product workspace does not compile GPUI.

The fixture reads `resources/runtime-marker.svg` beside its executable before
opening a window. It has no checkout, working-directory or embedded-resource
fallback. Keep the external SVG and all required application and dependency
notices with any distributed fixture build.

## Build

Build from this directory so `.cargo/config.toml` applies. Set the shader tool
path for your installed Windows SDK:

```powershell
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
cargo build --release --locked --jobs 4
```

The release executable is `target/x86_64-pc-windows-msvc/release/bown-gpui-fixture.exe`.
The runtime SVG is at `resources/runtime-marker.svg`.

## Release inputs

The example guide in `documentation/content/docs/guides/windows-gpui.mdx`
shows how to prepare these inputs with Bown:

```text
bown-gpui-fixture.exe
resources/runtime-marker.svg
LICENSE-MIT
LICENSE-APACHE
THIRD-PARTY-NOTICES.txt
RUST-THIRD-PARTY.html
```

The notice generator collects normal and build dependencies conservatively; it
does not automatically approve license expressions. Regenerate and review the
bundle when dependency locks change. System DLLs and fonts are not copied.
See the [developer instructions](../../workspace/dev/README.md) for the
`just notices`, `just candidate` and opt-in `just native-launch` commands.
