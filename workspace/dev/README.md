# Develop Bown

Use Windows x64 with the Microsoft C++ build tools (MSVC), Rust 1.96.0 or later
and [just](https://just.systems/). Add an `sh`-compatible shell such as Git Bash
to `PATH`. The examples use PowerShell 7.

The publisher tests also need OpenSSH with `ssh-keygen -Y sign` support.
They create temporary Ed25519 keys. Bown verifies signatures without OpenSSH.

Run the commands from the repository root. To list all recipes, run `just`.
The [justfile](../../justfile) calls Cargo directly.

## Build and test

```powershell
just fmt
just check
just build
just run --version
just test
```

Cargo uses [bown](../bown/) as the default package. The CLI and the library
each have private unit tests. To test the library without the default CLI
feature, run
`cargo test --manifest-path workspace/Cargo.toml --locked --no-default-features`.

`just test` includes the private `bown-dev` package, regression tests for its
scripts and all acceptance tests. To run only acceptance tests, choose a recipe.

- Run `just test-cli` for all CLI acceptance tests.
- Run `just test-package` for the `bown package` tests.
- Run `just test-verify` for the `bown verify` tests.

By default, the acceptance tests build the CLI and use the executable path
that Cargo reports. To test an existing installation, set `BOWN_EXE` to the
absolute path of its executable. Library calls still use the checkout.

Run `just test` and `just test-cli` in a terminal without administrator
privileges. Git Bash can enable backup and restore privileges for an
administrator. These privileges can let the `bown init` permission tests write
to directories that should block writes. The
[Windows workflow](../../.github/workflows/windows.yml) runs the `test` recipe
in PowerShell to keep these privileges disabled on the hosted runner.

## Check a release

Start with a clean checkout of the commit you want to test. Choose a path
outside the checkout for a new output directory.

`just release-check` uses Git and Windows `tar`. The recipe builds the crate
and checks its contents. It extracts the crate into the output directory and
installs the CLI from that copy. The CLI smoke tests check the version and
command help.

The recipe prints the SHA-256 digest of the crate and the path to the
executable. It keeps the files for review.

```powershell
$run = Join-Path $env:TEMP (New-Guid).Guid
just release-check $run
$cli = Join-Path $run 'local/bin/bown.exe'
$env:BOWN_EXE = $cli
try { just test-cli } finally { Remove-Item Env:BOWN_EXE }
```

`just publish-dry-run` asks Cargo to check the `bown` crate for publication
on crates.io. The recipe uses the locked dependencies. Cargo may need network
access. The recipe always passes `--dry-run`, so Cargo stops before the
upload. No recipe publishes a crate.

## Automated crate publication

The GitHub Actions `Publish bown` workflow checks a signed stable GitHub
Release before it can upload `bown`. Draft releases and prereleases do not
publish. The workflow also checks that `SHA256SUMS`, the GitHub crate asset and
the package that Cargo builds from a fresh checkout all match the digest in the
signed annotated tag. It repeats the Windows, Linux, macOS and documentation
checks on the exact tag commit.

1. Make a signed version commit and an annotated `vX.Y.Z` tag. Put the
   `bown-X.Y.Z.crate` SHA-256 in the signed tag message. Add the same crate and
   `SHA256SUMS` file to a stable GitHub Release. Keep the Cargo version, manual
   version and release name in agreement.
2. Publish that GitHub Release. For a new stable release, GitHub starts the
   workflow automatically. To work with the existing `v0.0.3` release, dispatch
   `Publish bown` from the current `main` branch. Set `tag` to `v0.0.3`.
3. Leave `publish` false for an upload-free check. The workflow verifies the
   tag, both Git signatures, all release files, and any existing crates.io
   entry. It runs the four CI gates. On Windows it reproduces and installs the
   package, runs the CLI acceptance suite and checks the Rust example. Cargo
   runs its locked publication check with `--dry-run`.
4. Review that run. To publish a version that is absent from crates.io, dispatch
   the same tag again and set `publish` to true. The protected `crates-io`
   environment restricts deployment to `main` and `v*.*.*` release tags. Only
   this publication job requests the GitHub OIDC token. The official crates.io
   action exchanges it for a temporary token. The workflow does not store a
   long-lived crates.io token.
5. Let the workflow check the sparse index, download the exact crate, install
   that version to a fresh root and run `just test-cli` with `BOWN_EXE` set to
   that installed executable. Read the `Upload bown to crates.io` and `Verify
   the crates.io download and installed CLI` job summaries separately.

If the registry already lists the version, the workflow skips authentication
and upload only after it verifies that the version is not yanked and that the
index and download match the signed SHA-256. It still repeats the four CI gates
and the isolated installation check. A retry therefore cannot replace a crate.
If upload succeeds but registry verification is not ready, wait for the index
entry. Then dispatch the same tag again with `publish` false. This repeats the
checks and the installed-CLI test. If Cargo reports that a competing upload
already completed, the workflow skips a second upload only after it verifies
the existing index and download. Stop if the version is yanked or if the
registry or GitHub bytes differ from the tag.

To stop future uploads, disable the workflow in GitHub Actions and remove the
Trusted Publisher entry for `bown` from crates.io. Cancel any pending runs. The
active version-tag rules allow repository administrators to create `v*` tags
and prevent users without bypass permission from changing or deleting them.

## Publication record

The GitHub workflow published `bown 0.0.3` to crates.io on 2027-01-02.
[Run 53275142356](https://github.com/Celestial-0/Bown/actions/runs/53275142356)
used the signed `v0.0.3` tag. Windows, Ubuntu, macOS and documentation checks
passed. The Windows run reproduced the 31-file crate and passed all 131 CLI
acceptance tests. The upload used a temporary crates.io OIDC token. The
[crates.io record](https://crates.io/api/v1/crates/bown/0.0.3) identifies the
GitHub workflow run. The signed crate SHA-256 is
`e7a9507a7d38e8778c32d0e81ecb4bd8c776b8447990eeb900e70e604abef3f0`.

The [upload-free repeat in run 53276217569](https://github.com/Celestial-0/Bown/actions/runs/53276217569)
used `publish=false`. It repeated the checks, installed the published crate
and passed all 131 CLI tests. The upload job was skipped. The retry required no
publishing token.

The intended release `v0.0.3` is now published. No later version has been
selected. For a future stable release, use a new versioned tag and release
assets. Do not change or reuse a published version.

## Check a GPUI fixture

Build the [Windows fixture](../../fixtures/windows-gpui-fixture/README.md)
separately. Use `$cli` and `$run` from the release check. Choose a new output
directory for `just candidate`. This example uses `$run/fixture`.

```powershell
$fixtureDir = 'fixtures/windows-gpui-fixture'
$fixture = "$fixtureDir/target/x86_64-pc-windows-msvc/release/bown-gpui-fixture.exe"
just candidate $cli $fixture "$run/fixture"
```

`just candidate` runs Bown. It does not start the fixture. It packages the six
input files twice and compares the results. It also checks that `bown verify`
rejects a modified ZIP archive and an inventory with a legacy field.

Review both release candidates, the extracted files, the SHA-256 digests and
the rejection logs in the output directory.

Before you generate the notices again, fetch the fixture dependencies. Use a
new directory for the review. The notice generator overwrites both output
files if they exist.

```powershell
$review = New-Item -ItemType Directory -Path (Join-Path $env:TEMP (New-Guid).Guid)
cargo metadata --manifest-path fixtures/windows-gpui-fixture/Cargo.toml --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc > "$review/metadata.json"
just notices "$review/metadata.json" "$review/notices.txt" "$review/ledger.json"
```

Review the license ledger. Add any missing license texts before you
redistribute the fixture.

## Optional Windows desktop check

`just native-launch` **starts the application**. Use only an extracted
executable that you trust. The Rust launcher uses a PowerShell 7 adapter to
capture the window and inspect the process.

Choose an existing working directory unrelated to the fixture. Specify a new
evidence directory. Its parent directory must already exist.

```powershell
just native-launch "$run/fixture/Extracted/bown-gpui-fixture.exe" $env:TEMP "$run/window"
```

Inspect the captured window, the module list and the launch record. The
regular test suite does not run desktop checks.

To test how the fixture handles a missing SVG file, use a separate copy.

1. Remove `resources/runtime-marker.svg` from that copy.
2. Choose a new evidence directory.
3. Run `just native-launch` on the copy with `--expect-missing-resource` as the last argument.
