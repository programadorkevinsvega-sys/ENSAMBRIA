#!/usr/bin/env python3
"""Validate a development backend release archive before VM mutation."""
from __future__ import annotations

import hashlib
import re
import sys
import tarfile
from pathlib import PurePosixPath

BINARIES = {
    "core",
    "core-migrate",
    "core-email-worker",
    "core-identity-auth-dev-e2e",
    "core-tenant-onboarding-e2e",
    "business",
    "business-migrate",
    "platform",
    "platform-migrate",
}
MIGRATIONS = (
    re.compile(r"core-migrations/(?:[a-z0-9_-]+/)*[0-9]{14}_[a-z0-9_]+\.sql\Z"),
    re.compile(r"business-migrations/(?:[a-z0-9_-]+/)*[0-9]{14}_[a-z0-9_]+\.sql\Z"),
    re.compile(r"platform-migrations/(?:[a-z0-9_-]+/)*[0-9]{14}_[a-z0-9_]+\.sql\Z"),
)
MIGRATION_ROOTS = ("core-migrations", "business-migrations", "platform-migrations")
CHECKSUM_LINE = re.compile(r"([0-9a-f]{64})  ([A-Za-z0-9_./-]+)\Z")


class PackageValidationError(ValueError):
    pass


def _is_migration_file(name: str) -> bool:
    return any(pattern.fullmatch(name) for pattern in MIGRATIONS)


def _is_migration_directory(name: str) -> bool:
    return any(name.startswith(f"{root}/") for root in MIGRATION_ROOTS)


def validate(path: str) -> tuple[int, int, int]:
    try:
        archive = tarfile.open(path, mode="r:gz")
    except (OSError, tarfile.TarError) as error:
        raise PackageValidationError(f"cannot open development package: {error}") from error

    with archive:
        files: dict[str, tarfile.TarInfo] = {}
        for member in archive.getmembers():
            name = member.name.rstrip("/")
            pure = PurePosixPath(name)
            if not name or pure.is_absolute() or ".." in pure.parts or "." in pure.parts:
                raise PackageValidationError(f"unsafe archive path: {member.name!r}")
            if member.issym() or member.islnk() or not (member.isfile() or member.isdir()):
                raise PackageValidationError(f"non-regular archive entry: {member.name!r}")
            if member.isdir():
                if name not in MIGRATION_ROOTS and not _is_migration_directory(name):
                    raise PackageValidationError(f"unexpected directory: {name}")
                continue
            if name in files:
                raise PackageValidationError(f"duplicate archive entry: {name}")
            if name in BINARIES:
                if member.size <= 0 or not (member.mode & 0o111):
                    raise PackageValidationError(f"binary is empty or not executable: {name}")
            elif name == "SHA256SUMS":
                if member.size <= 0:
                    raise PackageValidationError("SHA256SUMS is empty")
            elif _is_migration_file(name):
                if member.size <= 0:
                    raise PackageValidationError(f"empty migration file: {name}")
            else:
                raise PackageValidationError(f"unexpected archive file: {name}")
            files[name] = member

        missing = BINARIES - files.keys()
        if missing:
            raise PackageValidationError("missing required binaries: " + ", ".join(sorted(missing)))
        migration_counts = tuple(
            sum(name.startswith(f"{root}/") and _is_migration_file(name) for name in files)
            for root in MIGRATION_ROOTS
        )
        if not all(migration_counts):
            raise PackageValidationError("CORE, BUSINESS and PLATFORM SQL migrations are required")
        if "SHA256SUMS" not in files:
            raise PackageValidationError("SHA256SUMS is required")

        checksum_stream = archive.extractfile(files["SHA256SUMS"])
        if checksum_stream is None:
            raise PackageValidationError("cannot read SHA256SUMS")
        try:
            manifest = checksum_stream.read().decode("ascii")
        except UnicodeError as error:
            raise PackageValidationError("SHA256SUMS is not ASCII") from error
        expected: dict[str, str] = {}
        for line in manifest.splitlines():
            match = CHECKSUM_LINE.fullmatch(line)
            if not match:
                raise PackageValidationError("invalid SHA256SUMS entry")
            digest, name = match.groups()
            if name in expected or name == "SHA256SUMS":
                raise PackageValidationError(f"duplicate or invalid checksum entry: {name}")
            expected[name] = digest

        required_hashes = set(files) - {"SHA256SUMS"}
        if set(expected) != required_hashes:
            raise PackageValidationError("SHA256SUMS does not cover exactly every release file")
        for name, digest in expected.items():
            stream = archive.extractfile(files[name])
            if stream is None:
                raise PackageValidationError(f"cannot read archive file: {name}")
            if hashlib.sha256(stream.read()).hexdigest() != digest:
                raise PackageValidationError(f"checksum mismatch: {name}")

        return migration_counts


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: validate_development_package.py ARCHIVE", file=sys.stderr)
        return 2
    try:
        counts = validate(sys.argv[1])
    except (PackageValidationError, OSError, UnicodeError, tarfile.TarError) as error:
        print(f"development package rejected: {error}", file=sys.stderr)
        return 1
    print(
        "development package validated: 9 executable binaries, "
        f"{sum(counts)} SQL migrations, checksums verified"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
