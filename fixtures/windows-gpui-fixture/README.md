# Windows GPUI fixture

Use this example application to test local packaging with Bown on Windows x64.
The authors wrote the application independently and licensed it under
`MIT OR Apache-2.0`. It has its own Cargo workspace. A build of the Bown
workspace does not compile GPUI.

Before it opens a window, the application reads `resources/runtime-marker.svg`
relative to the directory that contains the executable. If the file is missing,
the application does not search the checkout or the working directory. It has
no embedded copy.

When you distribute a build, include the external SVG file. Include all
required notices for the application and its dependencies.

## Build

Set `GPUI_FXC_PATH` to the path of the x64 shader compiler `fxc.exe` in your
Windows SDK. Run these commands from this directory so that Cargo uses the
configuration file `.cargo/config.toml`.

```powershell
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
cargo build --release --locked --jobs 4
```

Cargo creates `target/x86_64-pc-windows-msvc/release/bown-gpui-fixture.exe`.
The SVG file is at `resources/runtime-marker.svg`.

## Release inputs

The guide in `documentation/content/docs/guides/windows-gpui.mdx` shows how
to package these six files with Bown.

```text
bown-gpui-fixture.exe
resources/runtime-marker.svg
LICENSE-MIT
LICENSE-APACHE
THIRD-PARTY-NOTICES.txt
RUST-THIRD-PARTY.html
```

The generator collects notices for normal and build dependencies. This can
include dependencies that you use only during the build. The generator does
not approve license expressions automatically. The release candidate excludes
system DLLs and fonts.

When the locked dependencies change, generate the notices again. Review the
complete set of notices before distribution.

See the [developer instructions](../../workspace/dev/README.md) for
`just notices`, `just candidate` and the optional `just native-launch` command.
