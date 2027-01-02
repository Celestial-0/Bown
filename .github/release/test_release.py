"""Use the published Git objects in a full clone. These tests do not upload files."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

import release


class ReleaseTests(unittest.TestCase):
    def test_signed_003_binds_the_tag_commit_and_crate(self):
        source = release.signed_source("v0.0.3")
        self.assertEqual(source.tag_object, "5d427bf99efd9b46994c406e959d7d92a1ca263f")
        self.assertEqual(source.commit, "701856ee6eea802ba647d157341551af9bed8509")
        self.assertEqual(source.crate, "bown-0.0.3.crate")
        self.assertEqual(
            source.digest,
            "e7a9507a7d38e8778c32d0e81ecb4bd8c776b8447990eeb900e70e604abef3f0",
        )

    def test_only_stable_tag_names(self):
        for tag in ("main", "v1.02.3", "v1.0.0-beta.1", "v1.0.2\n", "v0.0.3^{}"):
            with self.subTest(tag=tag), self.assertRaisesRegex(ValueError, "stable"):
                release.signed_source(tag)

    def test_unapproved_signer(self):
        with tempfile.TemporaryDirectory() as folder:
            policy = Path(folder) / "allowed_signers"
            policy.touch()
            with self.assertRaises(subprocess.CalledProcessError):
                release.signed_source("v0.0.3", policy)

    def test_wrong_version_or_checksum_does_not_identify_the_release(self):
        source = release.signed_source("v0.0.3")
        source.check_manifest(f"{source.digest}  bown-0.0.3.crate\n".encode())
        for line in [
            f"{source.digest}  bown-0.0.2.crate\n",
            f"{'0' * 64}  {source.crate}\n",
        ]:
            with (
                self.subTest(line=line),
                self.assertRaisesRegex(ValueError, "SHA256SUMS"),
            ):
                source.check_manifest(line.encode())
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            source.check_crate(b"", "Truncated download")

    def test_upload_requires_a_stable_release_or_an_explicit_main_retry(self):
        source = release.signed_source("v0.0.3")
        event = {
            "GITHUB_EVENT_NAME": "release",
            "GITHUB_REF": "refs/tags/v0.0.3",
            "GITHUB_SHA": source.commit,
            "BOWN_RELEASE_ID": "507319667",
        }
        retry = {
            "GITHUB_EVENT_NAME": "workflow_dispatch",
            "GITHUB_REF": "refs/heads/main",
            "BOWN_PUBLISH": "true",
        }
        source.check_event(event, 507319667, upload=True)
        source.check_event(retry, 507319667, upload=True)
        for invalid in (
            event | {"GITHUB_REF": "refs/tags/v0.0.2"},
            event | {"BOWN_RELEASE_ID": "499966921"},
            event | {"GITHUB_SHA": "adbbc6b"},
            retry | {"BOWN_PUBLISH": "false"},
            retry | {"GITHUB_REF": "refs/heads/other"},
            retry | {"GITHUB_EVENT_NAME": "push"},
        ):
            with self.subTest(event=invalid), self.assertRaises(ValueError):
                source.check_event(invalid, 507319667, upload=True)

    def test_registry_requires_a_complete_index_and_available_identical_bytes(self):
        source = release.signed_source("v0.0.2")
        # Relevant fields of the two real sparse index records.
        first = b'{"name":"bown","vers":"0.0.1","cksum":"5434f39b1714ec5dbee5fd15dcd50237f81459130d0362e5fad41ebdc650810c","yanked":false}\n'
        second = {
            "name": "bown",
            "vers": "0.0.2",
            "cksum": source.digest,
            "yanked": False,
        }
        entry = json.dumps(second).encode() + b"\n"
        self.assertFalse(release.in_index(source, first))
        self.assertTrue(release.in_index(source, first + entry))
        for invalid in (b"", b"{}\n", first[:-1], first + b"error\n", entry * 2):
            with self.subTest(data=invalid), self.assertRaises(ValueError):
                release.in_index(source, invalid)
        for change in ({"yanked": True}, {"cksum": "0" * 64}, {"name": "bown-dev"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                release.in_index(source, json.dumps(second | change).encode() + b"\n")
