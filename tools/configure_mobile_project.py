#!/usr/bin/env python3
"""Idempotently configure generated Tauri Android and iOS mobile projects.

Applies checked-in native templates after ``cargo tauri android init`` or
``cargo tauri ios init``:

Android (``--android [DIR]``, default ``src-tauri/gen/android``):
  1. Syncs ``src-tauri/android-templates/network_security_config.xml`` to
     ``<android>/app/src/main/res/xml/network_security_config.xml`` and syncs
     adaptive/monochrome icon resources from ``src-tauri/android-templates/res/``
     into ``<android>/app/src/main/res/``.
  2. Patches ``<android>/app/src/main/AndroidManifest.xml`` so ``<application>``
     sets ``android:networkSecurityConfig="@xml/network_security_config"``,
     ``android:usesCleartextTraffic="false"``, and
     ``android:enableOnBackInvokedCallback="true"``.

iOS (``--ios [DIR]``, default ``src-tauri/gen/apple``):
  1. Locates ``<ios>/kokis-mobile_iOS/Info.plist`` (or first ``*iOS/Info.plist``
     or ``<ios>/Info.plist``) and deep-merges ``Info.plist.overlay.xml`` (plus
     ``Info.plist.carplay.overlay.xml`` when ``--enable-carplay`` is passed),
     preserving existing keys and deduplicating ``UIBackgroundModes``.
  2. Copies ``PrivacyInfo.xcprivacy``, ``Assets.xcassets/AppIcon.appiconset/``,
     and the appropriate ``KokisMobile.entitlements`` template into the iOS app
     bundle directory (and syncs ``<ios>/Assets.xcassets/AppIcon.appiconset/``
     if Tauri created a top-level asset catalog).
"""

from __future__ import annotations

import argparse
import copy
from pathlib import Path
import plistlib
import sys
from typing import Any, Iterable
import xml.etree.ElementTree as ET
from xml.parsers.expat import ExpatError

REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_ANDROID_DIR = REPO_ROOT / "src-tauri" / "gen" / "android"
DEFAULT_IOS_DIR = REPO_ROOT / "src-tauri" / "gen" / "apple"
ANDROID_TEMPLATES_DIR = REPO_ROOT / "src-tauri" / "android-templates"
IOS_TEMPLATES_DIR = REPO_ROOT / "src-tauri" / "ios-templates"

ANDROID_NS = "http://schemas.android.com/apk/res/android"
REQUIRED_ANDROID_APP_ATTRS: tuple[tuple[str, str], ...] = (
    (f"{{{ANDROID_NS}}}networkSecurityConfig", "@xml/network_security_config"),
    (f"{{{ANDROID_NS}}}usesCleartextTraffic", "false"),
    (f"{{{ANDROID_NS}}}enableOnBackInvokedCallback", "true"),
)

_DEFAULT_SENTINEL = "__DEFAULT__"


class ConfigurationError(Exception):
    """Raised when a target mobile project or template is missing or malformed."""


def sync_file(src: Path, dest: Path, check: bool, changes: list[str], drift: list[str]) -> None:
    """Copy bytes from ``src`` to ``dest`` only if missing or different."""
    if not src.is_file():
        raise ConfigurationError(f"Template file missing: {src}")
    desired = src.read_bytes()
    if dest.is_file() and dest.read_bytes() == desired:
        return
    if check:
        state = "outdated" if dest.exists() else "missing"
        drift.append(f"{dest} ({state})")
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(desired)
    changes.append(str(dest))


def sync_directory_files(
    src_root: Path,
    dest_root: Path,
    check: bool,
    changes: list[str],
    drift: list[str],
    prune_extra: bool = False,
) -> None:
    """Recursively sync files from ``src_root`` into ``dest_root`` idempotently."""
    if not src_root.is_dir():
        raise ConfigurationError(f"Template directory missing: {src_root}")

    expected_relpaths: set[Path] = set()
    for src_file in sorted(p for p in src_root.rglob("*") if p.is_file()):
        rel = src_file.relative_to(src_root)
        expected_relpaths.add(rel)
        sync_file(src_file, dest_root / rel, check=check, changes=changes, drift=drift)

    if prune_extra and dest_root.is_dir():
        for existing in sorted(p for p in dest_root.rglob("*") if p.is_file()):
            rel = existing.relative_to(dest_root)
            if rel not in expected_relpaths:
                if check:
                    drift.append(f"{existing} (unexpected extra file)")
                else:
                    existing.unlink()
                    changes.append(f"removed {existing}")


def _register_xml_namespaces(xml_path: Path) -> None:
    """Preserve every XML namespace prefix already declared in ``xml_path``."""
    ET.register_namespace("android", ANDROID_NS)
    try:
        for _event, (prefix, uri) in ET.iterparse(str(xml_path), events=("start-ns",)):
            ET.register_namespace(prefix, uri)
    except ET.ParseError as exc:
        raise ConfigurationError(f"Invalid XML in {xml_path}: {exc}") from exc


def patch_android_manifest(
    manifest_path: Path,
    check: bool,
    changes: list[str],
    drift: list[str],
) -> None:
    """Idempotently enforce required <application> attributes in AndroidManifest.xml."""
    if not manifest_path.is_file():
        raise ConfigurationError(f"AndroidManifest.xml not found: {manifest_path}")

    _register_xml_namespaces(manifest_path)
    try:
        tree = ET.parse(manifest_path)
    except ET.ParseError as exc:
        raise ConfigurationError(f"Invalid AndroidManifest.xml ({manifest_path}): {exc}") from exc

    root = tree.getroot()
    application = root.find("application")
    if application is None:
        raise ConfigurationError(f"Missing <application> element in {manifest_path}")

    missing_or_wrong: list[tuple[str, str]] = []
    for attr_name, desired_val in REQUIRED_ANDROID_APP_ATTRS:
        if application.get(attr_name) != desired_val:
            missing_or_wrong.append((attr_name, desired_val))

    if not missing_or_wrong:
        return

    if check:
        short_names = ", ".join(
            f"{k.split('}', 1)[-1]}={v!r}" for k, v in missing_or_wrong
        )
        drift.append(f"{manifest_path} (missing/mismatched <application> attrs: {short_names})")
        return

    for attr_name, desired_val in missing_or_wrong:
        application.set(attr_name, desired_val)

    ET.indent(tree, space="    ")
    xml_bytes = ET.tostring(root, encoding="utf-8", xml_declaration=True)
    if not xml_bytes.endswith(b"\n"):
        xml_bytes += b"\n"
    manifest_path.write_bytes(xml_bytes)
    changes.append(str(manifest_path))


def configure_android(
    android_dir: Path,
    check: bool = False,
    templates_dir: Path = ANDROID_TEMPLATES_DIR,
) -> tuple[list[str], list[str]]:
    """Configure an Android project directory generated by ``cargo tauri android init``."""
    if not android_dir.is_dir():
        raise ConfigurationError(
            f"Android project directory not found: {android_dir} "
            "(run `cargo tauri android init` first)"
        )

    main_dir = android_dir / "app" / "src" / "main"
    manifest_path = main_dir / "AndroidManifest.xml"
    res_dir = main_dir / "res"

    changes: list[str] = []
    drift: list[str] = []

    patch_android_manifest(manifest_path, check=check, changes=changes, drift=drift)
    sync_file(
        templates_dir / "network_security_config.xml",
        res_dir / "xml" / "network_security_config.xml",
        check=check,
        changes=changes,
        drift=drift,
    )
    sync_directory_files(
        templates_dir / "res",
        res_dir,
        check=check,
        changes=changes,
        drift=drift,
        prune_extra=False,
    )
    return changes, drift


def locate_ios_info_plist(ios_dir: Path) -> Path:
    """Locate the target iOS Info.plist inside ``ios_dir``."""
    preferred = ios_dir / "kokis-mobile_iOS" / "Info.plist"
    if preferred.is_file():
        return preferred

    ios_subdirs = sorted(ios_dir.glob("*iOS/Info.plist"))
    for candidate in ios_subdirs:
        if candidate.is_file():
            return candidate

    direct = ios_dir / "Info.plist"
    if direct.is_file():
        return direct

    raise ConfigurationError(
        f"Could not find Info.plist in {ios_dir} "
        "(expected kokis-mobile_iOS/Info.plist, *iOS/Info.plist, or Info.plist)"
    )


def load_plist_dict(plist_path: Path) -> dict[str, Any]:
    """Load an XML/binary plist and validate that its root object is a dictionary."""
    if not plist_path.is_file():
        raise ConfigurationError(f"Plist file not found: {plist_path}")
    try:
        data = plistlib.loads(plist_path.read_bytes())
    except (plistlib.InvalidFileException, ExpatError, ValueError, OSError) as exc:
        raise ConfigurationError(f"Invalid plist file ({plist_path}): {exc}") from exc
    if not isinstance(data, dict):
        raise ConfigurationError(f"Expected top-level <dict> in plist: {plist_path}")
    return data


def _merge_plist_lists(existing: list[Any], overlay: list[Any]) -> list[Any]:
    """Merge two plist arrays idempotently, preserving order and deduplicating entries."""
    result: list[Any] = []
    for item in existing:
        if isinstance(item, dict) and "UISceneConfigurationName" in item:
            name = item["UISceneConfigurationName"]
            if not any(
                isinstance(cur, dict) and cur.get("UISceneConfigurationName") == name
                for cur in result
            ):
                result.append(copy.deepcopy(item))
        elif item not in result:
            result.append(copy.deepcopy(item))

    for item in overlay:
        if isinstance(item, dict) and "UISceneConfigurationName" in item:
            name = item["UISceneConfigurationName"]
            matched_idx = next(
                (
                    idx
                    for idx, cur in enumerate(result)
                    if isinstance(cur, dict) and cur.get("UISceneConfigurationName") == name
                ),
                None,
            )
            if matched_idx is not None:
                result[matched_idx] = merge_plist_dict(result[matched_idx], item)
            else:
                result.append(copy.deepcopy(item))
        elif item not in result:
            result.append(copy.deepcopy(item))

    return result


def merge_plist_dict(target: dict[str, Any], overlay: dict[str, Any]) -> dict[str, Any]:
    """Recursively merge ``overlay`` into a copy of ``target`` without losing existing keys."""
    merged = copy.deepcopy(target)
    for key, value in overlay.items():
        if key in merged and isinstance(merged[key], dict) and isinstance(value, dict):
            merged[key] = merge_plist_dict(merged[key], value)
        elif key in merged and isinstance(merged[key], list) and isinstance(value, list):
            merged[key] = _merge_plist_lists(merged[key], value)
        else:
            merged[key] = copy.deepcopy(value)
    return merged


def patch_ios_info_plist(
    info_plist_path: Path,
    overlay_paths: list[Path],
    check: bool,
    changes: list[str],
    drift: list[str],
) -> None:
    """Idempotently merge one or more overlay plists into ``info_plist_path``."""
    original = load_plist_dict(info_plist_path)
    merged = copy.deepcopy(original)
    for overlay_path in overlay_paths:
        overlay = load_plist_dict(overlay_path)
        merged = merge_plist_dict(merged, overlay)

    short_ver = merged.get("CFBundleShortVersionString")
    if isinstance(short_ver, str) and "-" in short_ver:
        base_ver = short_ver.split("-", 1)[0]
        parts = base_ver.split(".")
        if len(parts) == 3 and all(part.isdigit() for part in parts):
            merged["CFBundleShortVersionString"] = base_ver

    if merged == original:
        return

    if check:
        drift.append(f"{info_plist_path} (missing/mismatched overlay keys)")
        return

    plist_bytes = plistlib.dumps(merged, fmt=plistlib.FMT_XML, sort_keys=True)
    if not plist_bytes.endswith(b"\n"):
        plist_bytes += b"\n"
    info_plist_path.write_bytes(plist_bytes)
    changes.append(str(info_plist_path))


def configure_ios(
    ios_dir: Path,
    enable_carplay: bool = False,
    check: bool = False,
    templates_dir: Path = IOS_TEMPLATES_DIR,
) -> tuple[list[str], list[str]]:
    """Configure an iOS project directory generated by ``cargo tauri ios init``."""
    if not ios_dir.is_dir():
        raise ConfigurationError(
            f"iOS project directory not found: {ios_dir} "
            "(run `cargo tauri ios init` first)"
        )

    info_plist_path = locate_ios_info_plist(ios_dir)
    app_bundle_dir = info_plist_path.parent

    changes: list[str] = []
    drift: list[str] = []

    overlays = [templates_dir / "Info.plist.overlay.xml"]
    if enable_carplay:
        overlays.append(templates_dir / "Info.plist.carplay.overlay.xml")
    patch_ios_info_plist(info_plist_path, overlays, check=check, changes=changes, drift=drift)

    sync_file(
        templates_dir / "PrivacyInfo.xcprivacy",
        app_bundle_dir / "PrivacyInfo.xcprivacy",
        check=check,
        changes=changes,
        drift=drift,
    )

    entitlements_src = (
        templates_dir / "KokisMobile.carplay.entitlements"
        if enable_carplay
        else templates_dir / "KokisMobile.entitlements"
    )
    sync_file(
        entitlements_src,
        app_bundle_dir / "KokisMobile.entitlements",
        check=check,
        changes=changes,
        drift=drift,
    )

    template_xcassets = templates_dir / "Assets.xcassets"
    template_appiconset = template_xcassets / "AppIcon.appiconset"

    bundle_xcassets = app_bundle_dir / "Assets.xcassets"
    sync_file(
        template_xcassets / "Contents.json",
        bundle_xcassets / "Contents.json",
        check=check,
        changes=changes,
        drift=drift,
    )
    sync_directory_files(
        template_appiconset,
        bundle_xcassets / "AppIcon.appiconset",
        check=check,
        changes=changes,
        drift=drift,
        prune_extra=True,
    )

    # If `tauri ios init` created a sibling Assets.xcassets at the root of gen/apple,
    # keep its AppIcon.appiconset synced as well so Xcode picks up the opaque icons.
    root_xcassets = ios_dir / "Assets.xcassets"
    if root_xcassets != bundle_xcassets and root_xcassets.is_dir():
        sync_directory_files(
            template_appiconset,
            root_xcassets / "AppIcon.appiconset",
            check=check,
            changes=changes,
            drift=drift,
            prune_extra=True,
        )

    return changes, drift


def parse_args(argv: Iterable[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Idempotently configure generated Tauri Android and iOS projects."
    )
    parser.add_argument(
        "--android",
        nargs="?",
        const=_DEFAULT_SENTINEL,
        default=None,
        metavar="DIR",
        help="Configure generated Android project (default: src-tauri/gen/android).",
    )
    parser.add_argument(
        "--ios",
        nargs="?",
        const=_DEFAULT_SENTINEL,
        default=None,
        metavar="DIR",
        help="Configure generated iOS project (default: src-tauri/gen/apple).",
    )
    parser.add_argument(
        "--enable-carplay",
        action="store_true",
        help="Opt into CarPlay scene manifest and com.apple.developer.carplay-audio entitlement (iOS only).",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify project configuration without modifying files; exit non-zero on drift.",
    )
    return parser.parse_args(list(argv) if argv is not None else None)


def main(argv: Iterable[str] | None = None) -> int:
    args = parse_args(argv)
    if args.android is None and args.ios is None:
        print(
            "error: specify at least one target platform: --android [DIR] and/or --ios [DIR]",
            file=sys.stderr,
        )
        return 2
    if args.enable_carplay and args.ios is None:
        print("error: --enable-carplay requires --ios", file=sys.stderr)
        return 2

    all_drift: list[str] = []
    try:
        if args.android is not None:
            android_dir = (
                DEFAULT_ANDROID_DIR
                if args.android == _DEFAULT_SENTINEL
                else Path(args.android)
            )
            changes, drift = configure_android(android_dir, check=args.check)
            all_drift.extend(drift)
            if not args.check:
                print(
                    f"Android configured ({android_dir}): "
                    f"{len(changes)} file(s) updated"
                )

        if args.ios is not None:
            ios_dir = (
                DEFAULT_IOS_DIR
                if args.ios == _DEFAULT_SENTINEL
                else Path(args.ios)
            )
            changes, drift = configure_ios(
                ios_dir,
                enable_carplay=args.enable_carplay,
                check=args.check,
            )
            all_drift.extend(drift)
            if not args.check:
                mode = "with CarPlay" if args.enable_carplay else "baseline"
                print(
                    f"iOS configured ({ios_dir}, {mode}): "
                    f"{len(changes)} file(s) updated"
                )
    except ConfigurationError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    if args.check:
        if all_drift:
            print("Configuration drift detected:", file=sys.stderr)
            for item in all_drift:
                print(f"  - {item}", file=sys.stderr)
            return 1
        print("Mobile project configuration check PASSED.")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
