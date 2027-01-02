"""Validate, reproduce and publish one signed Bown release from GitHub Actions."""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import urllib.request
from dataclasses import asdict, dataclass
from pathlib import Path

SIGNERS = Path(__file__).resolve().with_name("allowed_signers")
REPOSITORY = "Celestial-0/Bown"
GITHUB = f"https://github.com/{REPOSITORY}"
TOOLCHAIN = "1.101.0-x86_64-pc-windows-msvc"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def output(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, encoding="utf-8").strip()


@dataclass(frozen=True)
class Source:
    tag: str
    tag_object: str
    commit: str
    digest: str

    @property
    def version(self):
        return self.tag[1:]

    @property
    def crate(self):
        return f"bown-{self.version}.crate"

    def check_manifest(self, data):
        require(
            data == f"{self.digest}  {self.crate}\n".encode(),
            "SHA256SUMS differs from the signed tag",
        )

    def check_crate(self, data, label):
        actual = hashlib.sha256(data).hexdigest()
        require(
            actual == self.digest,
            f"{label} SHA-256 {actual} differs from signed {self.digest}",
        )

    def check_event(self, env, release_id, *, upload):
        event = env.get("GITHUB_EVENT_NAME")
        if event == "release":
            require(
                env["GITHUB_REF"] == f"refs/tags/{self.tag}"
                and env["GITHUB_SHA"] == self.commit
                and env["BOWN_RELEASE_ID"] == str(release_id),
                "Release event does not match the signed tag, commit and release ID",
            )
        elif event == "workflow_dispatch":
            require(env["GITHUB_REF"] == "refs/heads/main", "Dispatch only from main")
            require(
                not upload or env.get("BOWN_PUBLISH") == "true",
                "Manual run is read-only",
            )
        else:
            require(not event and not upload, "Unexpected publication trigger")


def signed_source(tag, signers=SIGNERS):
    number = r"(?:0|[1-9][0-9]*)"
    require(
        re.fullmatch(rf"v{number}\.{number}\.{number}", tag),
        "Expected a stable vX.Y.Z tag",
    )
    oid = output("git", "rev-parse", "--verify", f"refs/tags/{tag}")
    require(output("git", "cat-file", "-t", oid) == "tag", "Expected an annotated tag")
    raw = output("git", "cat-file", "tag", oid)
    header, message = raw.split("\n\n", 1)
    commit = header.splitlines()[0].removeprefix("object ")
    require(
        re.fullmatch(r"[0-9a-f]{40}", commit)
        and header.splitlines()[1:3] == ["type commit", f"tag {tag}"],
        "Tag does not name the requested release commit",
    )

    # The allowed keys come from the workflow checkout, never from the requested tag.
    git = [
        "git",
        "-c",
        "gpg.format=ssh",
        "-c",
        f"gpg.ssh.allowedSignersFile={signers.as_posix()}",
    ]
    signed_text, marker, signature = message.partition(
        "\n-----BEGIN SSH SIGNATURE-----"
    )
    require(
        marker and signature.endswith("-----END SSH SIGNATURE-----"),
        "Missing SSH tag signature",
    )
    commit_header = output("git", "cat-file", "commit", commit).split("\n\n", 1)[0]
    require(
        "\ngpgsig -----BEGIN SSH SIGNATURE-----" in commit_header,
        "Missing SSH commit signature",
    )
    subprocess.run([*git, "verify-tag", oid], check=True)
    subprocess.run([*git, "verify-commit", commit], check=True)
    subprocess.run(["git", "merge-base", "--is-ancestor", commit, "HEAD"], check=True)

    version = tag[1:]
    hashes = re.findall(
        rf"^([0-9a-f]{{64}})  bown-{re.escape(version)}\.crate$",
        signed_text,
        re.MULTILINE,
    )
    require(
        len(hashes) == 1, "Expected one signed SHA-256 for the versioned bown crate"
    )
    workspace = tomllib.loads(output("git", "show", f"{commit}:workspace/Cargo.toml"))
    package = tomllib.loads(
        output("git", "show", f"{commit}:workspace/bown/Cargo.toml")
    )["package"]
    manual = json.loads(output("git", "show", f"{commit}:documentation/package.json"))
    require(
        package["name"] == "bown"
        and package["version"] == {"workspace": True}
        and workspace["workspace"]["package"]["version"]
        == manual["version"]
        == version,
        "Cargo, manual and tag versions must agree",
    )
    return Source(tag, oid, commit, hashes[0])


def download(url):
    request = urllib.request.Request(
        url, headers={"User-Agent": f"Bown release ({GITHUB})"}
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        require(response.status == 200, f"Unexpected HTTP status {response.status}")
        data = response.read(16 * 1024 * 1024 + 1)
        require(0 < len(data) <= 16 * 1024 * 1024, "Empty or oversized response")
        return data


def published_release(source):
    ref = f"refs/tags/{source.tag}"
    remote = output(
        "git",
        "ls-remote",
        "--refs",
        "--exit-code",
        GITHUB + ".git",
        ref,
        "refs/heads/main",
    )
    refs = {name: oid for oid, name in (line.split() for line in remote.splitlines())}
    require(refs.get(ref) == source.tag_object, "Remote tag changed")
    subprocess.run(
        ["git", "merge-base", "--is-ancestor", source.commit, refs["refs/heads/main"]],
        check=True,
    )
    release = json.loads(
        output("gh", "api", f"repos/{REPOSITORY}/releases/tags/{source.tag}")
    )
    require(
        release["tag_name"] == source.tag
        and release["name"] == f"Bown {source.tag}"
        and release["published_at"]
        and not release["draft"]
        and not release["prerelease"],
        "Expected a published stable release",
    )
    require(
        release["target_commitish"] in (source.commit, "main"),
        "Unexpected release target",
    )
    names = {
        asset["name"] for asset in release["assets"] if asset["state"] == "uploaded"
    }
    require({source.crate, "SHA256SUMS"} <= names, "Missing GitHub release assets")
    url = f"{GITHUB}/releases/download/{source.tag}"
    source.check_manifest(download(f"{url}/SHA256SUMS"))
    source.check_crate(download(f"{url}/{source.crate}"), "GitHub asset")
    return release["id"]


def snapshot(tag, *, upload=False):
    source = signed_source(tag)
    release_id = published_release(source)
    source.check_event(os.environ, release_id, upload=upload)
    if os.getenv("GITHUB_EVENT_NAME") == "workflow_dispatch":
        require(
            os.environ["GITHUB_SHA"] == output("git", "rev-parse", "HEAD"),
            "Dispatch the current main workflow",
        )
    return source, json.dumps(
        {**asdict(source), "release_id": release_id}, separators=(",", ":")
    )


def current_release_data(source, repo):
    require(
        output("git", "rev-parse", "HEAD", cwd=repo) == source.commit,
        "Release job checks the wrong tag commit",
    )
    require(
        output("git", "rev-parse", "HEAD^{tree}", cwd=repo)
        == output("git", "rev-parse", "refs/tags/" + source.tag + "^{tree}", cwd=repo),
        "Release commit and tag tree differ",
    )
    require(
        output(
            "git",
            "status",
            "--porcelain",
            "--ignored",
            "--untracked-files=all",
            cwd=repo,
        )
        == "",
        "Release checkout is not clean",
    )


def in_index(source, data):
    # A lookup error, missing index or partial response must never authorize an upload.
    require(data.endswith(b"\n"), "Empty or truncated crates.io index")
    versions = {}
    for line in data.splitlines():
        item = json.loads(line)
        require(
            isinstance(item, dict)
            and item.get("name") == "bown"
            and isinstance(item.get("vers"), str)
            and item["vers"]
            and item["vers"] not in versions
            and isinstance(item.get("yanked"), bool)
            and re.fullmatch("[0-9a-f]{64}", item.get("cksum", "")),
            "Invalid crates.io index",
        )
        versions[item["vers"]] = item
    entry = versions.get(source.version)
    if entry is None:
        return False
    require(not entry["yanked"], "Version is yanked")
    require(
        entry["cksum"] == source.digest, "Registry checksum differs from signed tag"
    )
    return True


def registered(source):
    if not in_index(source, download("https://index.crates.io/bo/wn/bown")):
        return False
    crate = download(f"https://static.crates.io/crates/bown/{source.crate}")
    source.check_crate(crate, "crates.io download")
    return True


def note(message):
    print(message, flush=True)
    if path := os.getenv("GITHUB_STEP_SUMMARY"):
        with Path(path).open("a", encoding="utf-8") as f:
            print(message, file=f)


def emit(**values):
    if path := os.getenv("GITHUB_OUTPUT"):
        with Path(path).open("a", encoding="utf-8") as f:
            for name, value in values.items():
                print(f"{name}={value}", file=f)


def inspect(tag):
    source, record = snapshot(tag)
    exists = registered(source)
    note(f"Signed release: `{record}`")
    note(
        f"The crates.io index and download {'match' if exists else 'do not contain'} `{source.crate}`."
    )
    note(
        "Already published. Registry index and download match. No upload."
        if exists
        else "Version is absent. Rehearse the package before an upload."
    )
    emit(commit=source.commit, snapshot=record, registered=str(exists).lower())


def checked_snapshot(*, upload=False):
    expected = os.environ["BOWN_SNAPSHOT"]
    source, actual = snapshot(json.loads(expected)["tag"], upload=upload)
    require(expected == actual, "Release, tag object, commit or checksum changed")
    os.environ.pop("GH_TOKEN", None)
    return source


def run(*args, cwd):
    subprocess.run(args, cwd=cwd, check=True)


def clean(repo, source):
    require(
        output("git", "rev-parse", "HEAD", cwd=repo) == source.commit, "Wrong checkout"
    )
    require(
        not output(
            "git",
            "status",
            "--porcelain",
            "--ignored",
            "--untracked-files=all",
            cwd=repo,
        ),
        "Release checkout is not clean",
    )


def build_environment(area):
    os.environ["RUSTUP_TOOLCHAIN"] = TOOLCHAIN
    os.environ["CARGO_TARGET_DIR"] = str(area / "target")
    git_bin = Path(os.environ["ProgramFiles"]) / "Git/bin"
    os.environ["PATH"] = str(git_bin) + os.pathsep + os.environ["PATH"]


def checkout(source, area):
    build_environment(area)
    # Cargo includes the working file bytes in the crate. Set CRLF before the first checkout.
    repo = area / "source"
    run("git", "clone", "-q", "--local", "--no-checkout", ".", repo, cwd=Path.cwd())
    run("git", "config", "core.autocrlf", "true", cwd=repo)
    run("git", "config", "core.eol", "crlf", cwd=repo)
    run("git", "checkout", "-q", "--detach", source.commit, cwd=repo)
    clean(repo, source)
    if TOOLCHAIN not in output("rustup", "toolchain", "list").split():
        run(
            "rustup",
            "toolchain",
            "install",
            TOOLCHAIN,
            "--profile",
            "minimal",
            "--no-self-update",
            cwd=area,
        )
    versions = {
        name: output(name, "--version", cwd=area) for name in ("rustc", "cargo")
    }
    expected = TOOLCHAIN.split("-")[0]
    require(
        all(version.split()[1] == expected for version in versions.values()),
        "Wrong Rust toolchain",
    )
    endings = output(
        "git", "ls-files", "--eol", "--", "workspace/bown/Cargo.toml", cwd=repo
    )
    require(
        "w/crlf" in endings, "Release sources did not use the reviewed CRLF checkout"
    )
    note(
        f"Toolchain `{TOOLCHAIN}`. {versions['rustc']}. {versions['cargo']}. CRLF checkout confirmed."
    )
    return repo


def test_cli(repo, source, exe):
    require(
        output(exe, "--version") == f"bown {source.version}",
        "Incorrect installed CLI version",
    )
    os.environ["BOWN_EXE"] = str(exe.resolve(strict=True))
    # PowerShell preserves the permissions used by the Windows ACL tests.
    run(
        "just",
        "--shell",
        "pwsh.exe",
        "--shell-arg",
        "-NoProfile",
        "--shell-arg",
        "-NonInteractive",
        "--shell-arg",
        "-CommandWithArgs",
        "test-cli",
        cwd=repo,
    )


def rehearse(area):
    source = checked_snapshot()
    repo = checkout(source, area)
    meta = json.loads(
        output(
            "cargo",
            "metadata",
            "--manifest-path",
            "workspace/Cargo.toml",
            "--locked",
            "--no-deps",
            "--format-version=1",
            cwd=repo,
        )
    )
    product = [p for p in meta["packages"] if p["name"] == "bown"]
    require(
        len(product) == 1 and product[0]["version"] == source.version,
        "Wrong Cargo package",
    )

    built = area / "release"
    run("just", "release-check", built, cwd=repo)
    source.check_crate((built / "package" / source.crate).read_bytes(), "Release check")
    exe = built / "local/bin/bown.exe"
    test_cli(repo, source, exe)

    inputs = area / "input"
    inputs.mkdir()
    shutil.copyfile(exe, inputs / "bown.exe")
    config = inputs / "app.toml"
    run(
        exe,
        "init",
        "--config",
        config,
        "--name",
        "Bown",
        "--app-version",
        source.version,
        "--executable",
        "bown.exe",
        cwd=area,
    )
    run(exe, "package", "--config", config, "--output", "candidate", cwd=area)
    run(
        "cargo",
        "run",
        "--locked",
        "--no-default-features",
        "--example",
        "verify",
        "--",
        area / "candidate/inventory.json",
        cwd=built / f"bown-{source.version}",
    )

    clean(repo, source)
    run("just", "publish-dry-run", cwd=repo)
    # Cargo 1.101 keeps the publish inputs separate from `cargo package` output.
    for copy in ("tmp-crate", "tmp-registry"):
        archive = area / "target/package" / copy / source.crate
        source.check_crate(archive.read_bytes(), f"Cargo dry run ({copy})")
    clean(repo, source)
    source.check_crate(
        (built / "package" / source.crate).read_bytes(), "Installed release check"
    )
    note(
        f"Rehearsal passed: `{source.crate}` SHA-256 `{source.digest}`. No upload in this job."
    )
    emit(tested=os.environ["BOWN_SNAPSHOT"])


def prepare_upload(area):
    source = checked_snapshot(upload=True)
    if registered(source):
        note("Already published. Skip authentication and upload.")
        emit(upload="false")
        return

    area.mkdir()
    repo = checkout(source, area)
    # Recreate the archive before authentication. The read-only job already built and tested it.
    run(
        "cargo",
        "package",
        "--manifest-path",
        "workspace/Cargo.toml",
        "--locked",
        "--no-verify",
        "-p",
        f"bown@{source.version}",
        cwd=repo,
    )
    clean(repo, source)
    source.check_crate(
        (area / "target/package" / source.crate).read_bytes(), "Pre-upload package"
    )
    emit(upload="true")


def publish_version(source, repo, token):
    """Publish once, or accept a matching version when a previous upload won a retry race."""
    clean(repo, source)
    if registered(source):
        note("The matching version appeared before upload. Skip Cargo publication.")
        emit(upload="false")
        return
    try:
        subprocess.run(
            [
                "cargo",
                "publish",
                "--manifest-path",
                "workspace/Cargo.toml",
                "--locked",
                "--registry",
                "crates-io",
                "-p",
                f"bown@{source.version}",
            ],
            cwd=repo,
            env={**os.environ, "CARGO_REGISTRY_TOKEN": token},
            check=True,
        )
        note(f"Cargo accepted the upload for `bown@{source.version}`.")
    except subprocess.CalledProcessError as error:
        # A preceding upload may have committed while its registry index entry propagated.
        if not registered(source):
            raise
        note(
            f"Cargo returned {error.returncode}, but the complete matching version is now available."
        )
    require(
        registered(source),
        "Published version is not available in the complete crates.io index",
    )
    emit(upload="verified", digest=source.digest)
    note(
        f"Registry verification passed for `bown@{source.version}` with SHA-256 `{source.digest}`."
    )


def upload(area):
    token = os.environ.pop("CARGO_REGISTRY_TOKEN")
    require(token, "Expected GitHub Trusted Publishing")
    source = checked_snapshot(upload=True)
    if registered(source):
        note("Already published. Skip upload and verify the registry installation.")
        return

    build_environment(area)
    repo = area / "source"
    clean(repo, source)
    source.check_crate(
        (area / "target/package" / source.crate).read_bytes(), "Pre-upload package"
    )
    current_release_data(source, repo)
    # Keep the token in the Cargo child environment only.
    publish_version(source, repo, token)


def verify(area):
    source = checked_snapshot()
    require(
        registered(source),
        "Version absent from the registry index. Retry verification later.",
    )
    repo = checkout(source, area)
    home = area / "cargo-home"
    install = area / "install"
    os.environ["CARGO_HOME"] = str(home)
    run(
        "cargo",
        "install",
        "bown",
        "--version",
        f"={source.version}",
        "--locked",
        "--registry",
        "crates-io",
        "--root",
        install,
        "--target-dir",
        area / "install-target",
        cwd=area,
    )
    cached = list(home.glob(f"registry/cache/*/{source.crate}"))
    require(len(cached) == 1, "Expected one downloaded crate in the fresh Cargo cache")
    source.check_crate(cached[0].read_bytes(), "Installed registry package")
    test_cli(repo, source, install / "bin/bown.exe")
    clean(repo, source)
    note(
        f"Verified `bown@{source.version}`: index, download, Cargo cache, CLI version and acceptance tests."
    )


if __name__ == "__main__":
    if sys.argv[1:2] == ["inspect"] and len(sys.argv) == 3:
        inspect(sys.argv[2])
    elif sys.argv[1:] in (["rehearse"], ["verify"]):
        with tempfile.TemporaryDirectory(dir=os.getenv("RUNNER_TEMP")) as folder:
            (rehearse if sys.argv[1] == "rehearse" else verify)(Path(folder))
    elif sys.argv[1:] in (["prepare"], ["upload"]):
        area = Path(os.environ["RUNNER_TEMP"]) / "bown-upload"
        (prepare_upload if sys.argv[1] == "prepare" else upload)(area)
    else:
        sys.exit(
            "Expected: release.py inspect vX.Y.Z | rehearse | prepare | upload | verify"
        )
