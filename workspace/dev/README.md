# Develop Bown

Run these commands from the repository root on Windows x64 with the MSVC tools,
Rust 1.96 or newer, [just](https://just.systems/) and an sh-compatible shell on
PATH (for example, Git Bash). The examples use PowerShell 7. Run `just` for the
full recipe list. The [justfile](../../justfile) calls Cargo directly.

## Build and test

```powershell
just fmt
just check
just build
just run --version
just test
```

Cargo defaults to [bown](../bown/). Its CLI and library keep their private
unit tests. To test the library without the default CLI feature, run
`cargo test --manifest-path workspace/Cargo.toml --locked --no-default-features`.

`just test` includes the private `bown-dev` package, its script regressions and
all acceptance cases. Use `just test-cli` for acceptance alone or narrow it to
`just test-package` or `just test-verify`. By default these tests build the CLI
and use the executable path reported by Cargo. To test an existing installation,
set `BOWN_EXE` to its absolute file path. Library calls still use the checkout.

## Check a release

Start with a clean commit and a new directory outside the checkout. The release
check uses Git and Windows tar. It builds the package, checks its contents,
installs a fresh extraction under the chosen directory and runs CLI smoke tests.
It prints the archive hash and executable path. It leaves the files for review.

```powershell
$run = Join-Path $env:TEMP (New-Guid).Guid
just release-check $run
$cli = Join-Path $run 'local/bin/bown.exe'
$env:BOWN_EXE = $cli
try { just test-cli } finally { Remove-Item Env:BOWN_EXE }
```

`just publish-dry-run` asks Cargo to verify a locked crates.io upload for
`bown`. It may access the network. It always passes `--dry-run` and stops before
upload. No recipe publishes a crate.

## Check a GPUI fixture

Build the [Windows fixture](../../examples/windows-gpui-fixture/README.md)
separately. With the variables from the release check, run the following.

```powershell
$example = 'examples/windows-gpui-fixture'
$fixture = "$example/target/x86_64-pc-windows-msvc/release/bown-gpui-fixture.exe"
just candidate $cli $fixture "$run/fixture"
```

Choose a new output directory. This runs Bown and leaves the fixture executable
unlaunched. Review the two packages, extracted files, hashes and rejection logs
under the output directory. The checks cover all six inputs, repeated packaging,
a modified ZIP and a legacy inventory field.

To regenerate notices after fetching the fixture dependencies, use a fresh
review directory. The generator writes both output files, replacing existing
contents. Review the ledger and resolve any missing texts before redistribution.

```powershell
$review = New-Item -ItemType Directory -Path (Join-Path $env:TEMP (New-Guid).Guid)
cargo metadata --manifest-path examples/windows-gpui-fixture/Cargo.toml --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc > "$review/metadata.json"
just notices "$review/metadata.json" "$review/notices.txt" "$review/ledger.json"
```

## Optional Windows desktop check

Only run this on a trusted extracted executable. The Rust launcher uses a
PowerShell 7 adapter for window capture and process inspection. Use an unrelated
existing working directory and a fresh evidence directory with an existing
parent. The command **launches the application**.

```powershell
just native-launch "$run/fixture/Extracted/bown-gpui-fixture.exe" $env:TEMP "$run/window"
```

Inspect the captured window, module list and launch record. To test a separate
copy with its runtime SVG removed, pass `--expect-missing-resource` as the last
argument and use a new evidence path. Desktop checks stay outside ordinary tests.
