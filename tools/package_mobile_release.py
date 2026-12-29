#!/usr/bin/env python3
"""Deterministic mobile release artifact bundler and SHA-256 verifier for Kokis Mobile.

Usage:
  Package artifacts:
    python3 tools/package_mobile_release.py \\
      --platform <android|ios> \\
      --version <semver> \\
      --commit <40-hex-sha> \\
      --out <dir> \\
      (--signed | --allow-unsigned-preview) \\
      <artifact_path>...

  Verify an existing packaged directory:
    python3 tools/package_mobile_release.py --verify <dir>
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import sys
import zipfile

ALLOWED_PLATFORMS = ("android", "ios")
ALLOWED_EXTENSIONS = frozenset({".apk", ".aab", ".ipa", ".zip"})
RESERVED_NAMES = frozenset({"BUILD_INFO.json", "SHA256SUMS.txt"})

COMMIT_RE = re.compile(r"^[0-9a-f]{40}$")
VERSION_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.]+)?$")
SAFE_FILENAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
ZIP_LOCAL_HEADER_MAGIC = b"PK\x03\x04"
HASH_CHUNK_SIZE = 65536


class PackagingError(ValueError):
    """Raised when release inputs, signing policy, or checksums fail validation."""


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        while True:
            chunk = handle.read(HASH_CHUNK_SIZE)
            if not chunk:
                break
            digest.update(chunk)
    return digest.hexdigest()


def validate_version(version: str) -> str:
    if not VERSION_RE.fullmatch(version):
        raise PackagingError(
            f"Invalid --version {version!r}; expected semver matching "
            f"^[0-9]+\\.[0-9]+\\.[0-9]+(?:-[A-Za-z0-9.]+)?$"
        )
    if ".." in version or version.endswith("."):
        raise PackagingError(f"Invalid --version {version!r}; unsafe dot sequence")
    return version


def validate_commit(commit: str) -> str:
    if not COMMIT_RE.fullmatch(commit):
        raise PackagingError(
            f"Invalid --commit {commit!r}; expected 40-character lowercase hex SHA"
        )
    return commit


def validate_safe_filename(name: str, *, label: str = "filename") -> str:
    if (
        not name
        or "/" in name
        or "\\" in name
        or "\x00" in name
        or ".." in name
        or Path(name).name != name
        or not SAFE_FILENAME_RE.fullmatch(name)
    ):
        raise PackagingError(f"Unsafe {label} rejected (path traversal or illegal chars): {name!r}")
    return name


def validate_mobile_artifact(path: Path) -> int:
    if not path.exists():
        raise PackagingError(f"Artifact does not exist: {path}")
    if not path.is_file():
        raise PackagingError(f"Artifact is not a regular file: {path}")

    size = path.stat().st_size
    if size <= 0:
        raise PackagingError(f"Artifact is empty (0 bytes): {path}")

    ext = path.suffix.lower()
    if ext not in ALLOWED_EXTENSIONS:
        raise PackagingError(
            f"Disallowed artifact extension {ext!r} for {path.name!r}; "
            f"allowed: {', '.join(sorted(ALLOWED_EXTENSIONS))}"
        )

    with path.open("rb") as handle:
        magic = handle.read(4)
    if magic != ZIP_LOCAL_HEADER_MAGIC:
        raise PackagingError(
            f"Artifact {path.name!r} failed ZIP/APK/AAB/IPA magic-byte check "
            f"(expected PK\\x03\\x04, got {magic!r})"
        )

    if not zipfile.is_zipfile(path):
        raise PackagingError(f"Artifact {path.name!r} is not a valid ZIP archive")

    try:
        with zipfile.ZipFile(path, "r") as archive:
            names = archive.namelist()
            if not names:
                raise PackagingError(f"Artifact {path.name!r} ZIP archive contains no entries")
            bad_entry = archive.testzip()
            if bad_entry is not None:
                raise PackagingError(
                    f"Artifact {path.name!r} has corrupted ZIP entry: {bad_entry!r}"
                )
    except zipfile.BadZipFile as exc:
        raise PackagingError(f"Artifact {path.name!r} is a corrupted ZIP archive: {exc}") from exc

    return size


def deterministic_dest_name(platform: str, version: str, original_name: str) -> str:
    clean_name = validate_safe_filename(original_name, label="artifact basename")
    if clean_name in RESERVED_NAMES:
        raise PackagingError(f"Artifact basename collides with reserved metadata file: {clean_name!r}")

    prefix = f"KokisMobile-{version}-{platform}-"
    if clean_name.startswith(prefix):
        dest_name = clean_name
    else:
        dest_name = f"{prefix}{clean_name}"

    validate_safe_filename(dest_name, label="output filename")
    return dest_name


def ensure_within_dir(directory: Path, filename: str) -> Path:
    validate_safe_filename(filename)
    raw_candidate = directory / filename
    if raw_candidate.is_symlink():
        raise PackagingError(f"Symlink rejected inside release directory: {filename!r}")
    resolved_dir = directory.resolve()
    candidate = (resolved_dir / filename).resolve()
    if candidate.parent != resolved_dir:
        raise PackagingError(f"Path traversal detected for {filename!r} outside {resolved_dir}")
    return candidate


def verify_package_dir(package_dir: Path) -> dict:
    if not package_dir.exists() or not package_dir.is_dir():
        raise PackagingError(f"Package directory does not exist or is not a directory: {package_dir}")

    build_info_path = ensure_within_dir(package_dir, "BUILD_INFO.json")
    sums_path = ensure_within_dir(package_dir, "SHA256SUMS.txt")

    if not build_info_path.is_file():
        raise PackagingError(f"Missing BUILD_INFO.json in {package_dir}")
    if not sums_path.is_file():
        raise PackagingError(f"Missing SHA256SUMS.txt in {package_dir}")

    try:
        info = json.loads(build_info_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise PackagingError(f"Failed to parse BUILD_INFO.json: {exc}") from exc

    if not isinstance(info, dict):
        raise PackagingError("BUILD_INFO.json root must be a JSON object")

    platform = info.get("platform")
    if platform not in ALLOWED_PLATFORMS:
        raise PackagingError(f"Invalid platform in BUILD_INFO.json: {platform!r}")

    version = info.get("version")
    if not isinstance(version, str):
        raise PackagingError("Missing or non-string version in BUILD_INFO.json")
    validate_version(version)

    source_commit = info.get("source_commit")
    if not isinstance(source_commit, str):
        raise PackagingError("Missing or non-string source_commit in BUILD_INFO.json")
    validate_commit(source_commit)

    signed = info.get("signed")
    preview_unsigned = info.get("preview_unsigned")
    if not isinstance(signed, bool) or not isinstance(preview_unsigned, bool):
        raise PackagingError("BUILD_INFO.json must contain boolean signed and preview_unsigned")
    if signed == preview_unsigned:
        raise PackagingError(
            f"Inconsistent signing flags in BUILD_INFO.json: "
            f"signed={signed}, preview_unsigned={preview_unsigned}"
        )

    files = info.get("files")
    if not isinstance(files, list) or not files:
        raise PackagingError("BUILD_INFO.json must list at least one packaged artifact in 'files'")

    expected_from_info: dict[str, tuple[int, str]] = {}
    for entry in files:
        if not isinstance(entry, dict):
            raise PackagingError("Each BUILD_INFO.json file entry must be an object")
        name = entry.get("name")
        size_bytes = entry.get("size_bytes")
        expected_sha = entry.get("sha256")
        if not isinstance(name, str):
            raise PackagingError("BUILD_INFO.json file entry missing string 'name'")
        validate_safe_filename(name, label="BUILD_INFO.json file name")
        if name in RESERVED_NAMES:
            raise PackagingError(f"Reserved file {name!r} must not appear in BUILD_INFO.json 'files'")
        if name in expected_from_info:
            raise PackagingError(f"Duplicate file entry in BUILD_INFO.json: {name!r}")
        if not isinstance(size_bytes, int) or isinstance(size_bytes, bool) or size_bytes <= 0:
            raise PackagingError(f"Invalid size_bytes for {name!r} in BUILD_INFO.json")
        if not isinstance(expected_sha, str) or not SHA256_RE.fullmatch(expected_sha):
            raise PackagingError(f"Invalid sha256 for {name!r} in BUILD_INFO.json")
        expected_from_info[name] = (size_bytes, expected_sha)

    raw_sums = sums_path.read_text(encoding="utf-8")
    sum_lines = raw_sums.splitlines()
    if not sum_lines:
        raise PackagingError("SHA256SUMS.txt is empty")

    recorded_sums: dict[str, str] = {}
    recorded_order: list[str] = []
    for line_no, line in enumerate(sum_lines, start=1):
        parts = line.split("  ", 1)
        if len(parts) != 2:
            raise PackagingError(f"Malformed SHA256SUMS.txt line {line_no}: {line!r}")
        digest, name = parts
        if not SHA256_RE.fullmatch(digest):
            raise PackagingError(f"Invalid SHA-256 digest on line {line_no} of SHA256SUMS.txt")
        validate_safe_filename(name, label="SHA256SUMS.txt filename")
        if name in recorded_sums:
            raise PackagingError(f"Duplicate filename in SHA256SUMS.txt: {name!r}")
        recorded_sums[name] = digest
        recorded_order.append(name)

    if recorded_order != sorted(recorded_order):
        raise PackagingError("SHA256SUMS.txt entries are not deterministically sorted")

    expected_sum_names = set(expected_from_info.keys()) | {"BUILD_INFO.json"}
    if set(recorded_sums.keys()) != expected_sum_names:
        missing = sorted(expected_sum_names - set(recorded_sums.keys()))
        extra = sorted(set(recorded_sums.keys()) - expected_sum_names)
        raise PackagingError(
            f"SHA256SUMS.txt file set mismatch (missing={missing}, extra={extra})"
        )

    # Verify every checksum and artifact integrity on disk.
    for name in sorted(recorded_sums.keys()):
        target_path = ensure_within_dir(package_dir, name)
        if not target_path.is_file():
            raise PackagingError(f"Packaged file listed in SHA256SUMS.txt is missing: {name}")
        actual_sha = sha256_file(target_path)
        if actual_sha != recorded_sums[name]:
            raise PackagingError(
                f"SHA-256 checksum mismatch for {name}: "
                f"expected {recorded_sums[name]}, got {actual_sha}"
            )

        if name != "BUILD_INFO.json":
            expected_size, info_sha = expected_from_info[name]
            if actual_sha != info_sha:
                raise PackagingError(
                    f"BUILD_INFO.json checksum mismatch for {name}: "
                    f"expected {info_sha}, got {actual_sha}"
                )
            actual_size = validate_mobile_artifact(target_path)
            if actual_size != expected_size:
                raise PackagingError(
                    f"Byte size mismatch for {name}: "
                    f"expected {expected_size}, got {actual_size}"
                )

    return info


def package_release(
    *,
    platform: str,
    version: str,
    commit: str,
    out_dir: Path,
    signed: bool,
    allow_unsigned_preview: bool,
    artifact_paths: list[Path],
) -> dict:
    if platform not in ALLOWED_PLATFORMS:
        raise PackagingError(f"Unsupported --platform {platform!r}; expected android or ios")

    validate_version(version)
    validate_commit(commit)

    if signed and allow_unsigned_preview:
        raise PackagingError("Specify either --signed or --allow-unsigned-preview, not both")
    if not signed and not allow_unsigned_preview:
        raise PackagingError(
            "Refusing to package unsigned mobile release artifacts. "
            "Pass --signed for signed release artifacts or --allow-unsigned-preview "
            "for explicitly marked unsigned preview builds."
        )

    if not artifact_paths:
        raise PackagingError("At least one artifact path must be provided")

    # Validate every input completely before touching the output directory.
    staged_inputs: list[tuple[Path, str, int]] = []
    seen_dest_names: set[str] = set()
    for raw_path in artifact_paths:
        size = validate_mobile_artifact(raw_path)
        dest_name = deterministic_dest_name(platform, version, raw_path.name)
        if dest_name in seen_dest_names:
            raise PackagingError(f"Duplicate output artifact filename: {dest_name!r}")
        seen_dest_names.add(dest_name)
        staged_inputs.append((raw_path, dest_name, size))

    out_dir.mkdir(parents=True, exist_ok=True)

    file_records: list[dict[str, object]] = []
    checksum_map: dict[str, str] = {}

    for src_path, dest_name, _expected_size in sorted(staged_inputs, key=lambda item: item[1]):
        dest_path = ensure_within_dir(out_dir, dest_name)
        if src_path.resolve() != dest_path.resolve():
            shutil.copy2(src_path, dest_path)
        actual_size = dest_path.stat().st_size
        digest = sha256_file(dest_path)
        file_records.append(
            {
                "name": dest_name,
                "sha256": digest,
                "size_bytes": actual_size,
            }
        )
        checksum_map[dest_name] = digest

    build_info = {
        "files": file_records,
        "platform": platform,
        "preview_unsigned": bool(allow_unsigned_preview),
        "schema_version": 1,
        "signed": bool(signed),
        "source_commit": commit,
        "version": version,
    }

    build_info_path = ensure_within_dir(out_dir, "BUILD_INFO.json")
    build_info_path.write_text(
        json.dumps(build_info, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    checksum_map["BUILD_INFO.json"] = sha256_file(build_info_path)

    sums_lines = [f"{checksum_map[name]}  {name}\n" for name in sorted(checksum_map.keys())]
    sums_path = ensure_within_dir(out_dir, "SHA256SUMS.txt")
    sums_path.write_text("".join(sums_lines), encoding="utf-8")

    # Immediately re-read and verify every checksum and artifact on disk before succeeding.
    return verify_package_dir(out_dir)


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Package and verify Kokis Mobile release artifacts with SHA-256 checksums."
    )
    parser.add_argument(
        "--verify",
        type=Path,
        metavar="DIR",
        help="Re-verify an existing packaged release directory's SHA256SUMS.txt and BUILD_INFO.json.",
    )
    parser.add_argument(
        "--platform",
        choices=ALLOWED_PLATFORMS,
        help="Target mobile platform (android or ios).",
    )
    parser.add_argument(
        "--version",
        help="Semantic version (e.g. 0.1.0 or 0.1.0-rc.1).",
    )
    parser.add_argument(
        "--commit",
        help="Full 40-character lowercase hex git commit SHA.",
    )
    parser.add_argument(
        "--out",
        type=Path,
        metavar="DIR",
        help="Output directory for deterministic release bundle.",
    )
    signing_group = parser.add_mutually_exclusive_group()
    signing_group.add_argument(
        "--signed",
        action="store_true",
        help="Mark artifacts as signed release builds.",
    )
    signing_group.add_argument(
        "--allow-unsigned-preview",
        action="store_true",
        help="Explicitly allow packaging unsigned preview/debug/simulator builds.",
    )
    parser.add_argument(
        "artifacts",
        nargs="*",
        type=Path,
        help="One or more mobile artifact paths (.apk, .aab, .ipa, .zip).",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    try:
        if args.verify is not None:
            if any(
                [
                    args.platform is not None,
                    args.version is not None,
                    args.commit is not None,
                    args.out is not None,
                    args.signed,
                    args.allow_unsigned_preview,
                    bool(args.artifacts),
                ]
            ):
                raise PackagingError("--verify cannot be combined with packaging options")
            info = verify_package_dir(args.verify)
            print(
                f"VERIFIED {args.verify} "
                f"(platform={info['platform']} version={info['version']} "
                f"signed={info['signed']} files={len(info['files'])})"
            )
            return 0

        missing = [
            flag
            for flag, value in (
                ("--platform", args.platform),
                ("--version", args.version),
                ("--commit", args.commit),
                ("--out", args.out),
            )
            if value is None
        ]
        if missing:
            raise PackagingError(f"Missing required arguments: {', '.join(missing)}")

        info = package_release(
            platform=args.platform,
            version=args.version,
            commit=args.commit,
            out_dir=args.out,
            signed=args.signed,
            allow_unsigned_preview=args.allow_unsigned_preview,
            artifact_paths=args.artifacts,
        )
        print(
            f"PACKAGED AND VERIFIED {args.out} "
            f"(platform={info['platform']} version={info['version']} "
            f"signed={info['signed']} preview_unsigned={info['preview_unsigned']} "
            f"files={len(info['files'])})"
        )
        return 0
    except PackagingError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
