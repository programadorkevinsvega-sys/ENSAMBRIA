from __future__ import annotations

import hashlib
import io
import tarfile
import tempfile
import unittest
from pathlib import Path

from validate_development_package import PackageValidationError, validate


BINARIES = (
    "core",
    "core-migrate",
    "core-email-worker",
    "core-identity-auth-dev-e2e",
    "core-tenant-onboarding-e2e",
    "business",
    "business-migrate",
    "platform",
    "platform-migrate",
)
MIGRATIONS = (
    "core-migrations/20261122000001_core_test.sql",
    "core-migrations/bootstrap/00000000000000_core_schema.sql",
    "business-migrations/20261122000001_business_test.sql",
    "business-migrations/bootstrap/00000000000000_business_schema.sql",
    "platform-migrations/product_catalog/20261122000001_platform_test.sql",
    "platform-migrations/tenant_onboarding/20261122000002_onboarding_test.sql",
)


def make_archive(path: Path, *, extra: dict[str, bytes] | None = None) -> None:
    files = {name: b"binary" for name in BINARIES}
    files.update({name: b"SELECT 1;\n" for name in MIGRATIONS})
    if extra:
        files.update(extra)
    manifest = "".join(
        f"{hashlib.sha256(content).hexdigest()}  {name}\n"
        for name, content in sorted(files.items())
    ).encode("ascii")
    with tarfile.open(path, "w:gz") as archive:
        for name, content in files.items():
            info = tarfile.TarInfo(name)
            info.size = len(content)
            info.mode = 0o550 if name in BINARIES else 0o440
            archive.addfile(info, io.BytesIO(content))
        info = tarfile.TarInfo("SHA256SUMS")
        info.size = len(manifest)
        info.mode = 0o440
        archive.addfile(info, io.BytesIO(manifest))


class DevelopmentPackageValidationTests(unittest.TestCase):
    def test_accepts_complete_module_binaries_migrations_and_checksums(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            archive = Path(directory) / "release.tar.gz"
            make_archive(archive)
            self.assertEqual(validate(str(archive)), (2, 2, 2))

    def test_rejects_path_traversal(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            archive = Path(directory) / "release.tar.gz"
            make_archive(archive, extra={"../outside": b"bad"})
            with self.assertRaisesRegex(PackageValidationError, "unsafe archive path"):
                validate(str(archive))

    def test_rejects_unlisted_files(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            archive = Path(directory) / "release.tar.gz"
            make_archive(archive, extra={"unexpected": b"bad"})
            with self.assertRaisesRegex(PackageValidationError, "unexpected archive file"):
                validate(str(archive))

    def test_rejects_checksum_mismatch(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            archive = Path(directory) / "release.tar.gz"
            make_archive(archive)
            # Rewrite one binary while retaining the original checksum manifest.
            with tarfile.open(archive, "r:gz") as source:
                members = [(member, source.extractfile(member).read() if member.isfile() else None)
                           for member in source.getmembers()]
            rewritten = Path(directory) / "tampered.tar.gz"
            with tarfile.open(rewritten, "w:gz") as target:
                for member, content in members:
                    if member.name == "core" and content is not None:
                        content = b"tampered"
                        member.size = len(content)
                    if content is None:
                        target.addfile(member)
                    else:
                        target.addfile(member, io.BytesIO(content))
            with self.assertRaisesRegex(PackageValidationError, "checksum mismatch"):
                validate(str(rewritten))


if __name__ == "__main__":
    unittest.main()
