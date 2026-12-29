#!/usr/bin/env python3
"""Deterministically generate Android adaptive/monochrome icons and iOS AppIcon.appiconset.

Reads ``src-tauri/icons/icon.png`` (RGBA) and outputs:
  - Android resources under ``src-tauri/android-templates/res/``
    (mipmap-anydpi-v26 adaptive XMLs, Material 3 violet-night vector background,
    and mdpi..xxxhdpi legacy, round, adaptive foreground, and monochrome PNGs).
  - iOS Xcode Asset Catalog under
    ``src-tauri/ios-templates/Assets.xcassets/AppIcon.appiconset/``
    (opaque RGB PNGs with zero alpha channel + Xcode 15/16 Contents.json).
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys
from typing import Iterable

from PIL import Image, ImageDraw, ImageOps

REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_SOURCE = REPO_ROOT / "src-tauri" / "icons" / "icon.png"
DEFAULT_ANDROID_RES = REPO_ROOT / "src-tauri" / "android-templates" / "res"
DEFAULT_IOS_XCASSETS = REPO_ROOT / "src-tauri" / "ios-templates" / "Assets.xcassets"

# Material 3 violet-night palette shared across Android adaptive background and iOS AppIcon.
BG_BASE_HEX = "#1B1726"
BG_BASE_RGB = (0x1B, 0x17, 0x26)
BG_ACCENT_HEX = "#2E2547"
BG_ACCENT_RGB = (0x2E, 0x25, 0x47)

# Android density buckets: (qualifier, legacy_px, adaptive_layer_px)
ANDROID_DENSITIES: tuple[tuple[str, int, int], ...] = (
    ("mdpi", 48, 108),
    ("hdpi", 72, 162),
    ("xhdpi", 96, 216),
    ("xxhdpi", 144, 324),
    ("xxxhdpi", 192, 432),
)

# Android adaptive icons place artwork inside the inner 66dp safe zone of the 108dp canvas (~61.1%).
# Using 56% keeps every pixel (including outer headphone cups and ears) strictly within the 66dp circle.
ADAPTIVE_SAFE_SCALE = 0.56
LEGACY_ICON_SCALE = 0.76
ROUND_ICON_SCALE = 0.74
IOS_ICON_SCALE = 0.78

IOS_ICON_SLOTS: tuple[dict[str, object], ...] = (
    {"idiom": "iphone", "size": "20x20", "scale": "2x", "pixels": 40, "filename": "AppIcon-20@2x.png"},
    {"idiom": "iphone", "size": "20x20", "scale": "3x", "pixels": 60, "filename": "AppIcon-20@3x.png"},
    {"idiom": "iphone", "size": "29x29", "scale": "2x", "pixels": 58, "filename": "AppIcon-29@2x.png"},
    {"idiom": "iphone", "size": "29x29", "scale": "3x", "pixels": 87, "filename": "AppIcon-29@3x.png"},
    {"idiom": "iphone", "size": "40x40", "scale": "2x", "pixels": 80, "filename": "AppIcon-40@2x.png"},
    {"idiom": "iphone", "size": "40x40", "scale": "3x", "pixels": 120, "filename": "AppIcon-40@3x.png"},
    {"idiom": "iphone", "size": "60x60", "scale": "2x", "pixels": 120, "filename": "AppIcon-60@2x.png"},
    {"idiom": "iphone", "size": "60x60", "scale": "3x", "pixels": 180, "filename": "AppIcon-60@3x.png"},
    {"idiom": "ipad", "size": "20x20", "scale": "2x", "pixels": 40, "filename": "AppIcon-20@2x~ipad.png"},
    {"idiom": "ipad", "size": "29x29", "scale": "2x", "pixels": 58, "filename": "AppIcon-29@2x~ipad.png"},
    {"idiom": "ipad", "size": "40x40", "scale": "2x", "pixels": 80, "filename": "AppIcon-40@2x~ipad.png"},
    {"idiom": "ipad", "size": "76x76", "scale": "1x", "pixels": 76, "filename": "AppIcon-76~ipad.png"},
    {"idiom": "ipad", "size": "76x76", "scale": "2x", "pixels": 152, "filename": "AppIcon-76@2x~ipad.png"},
    {"idiom": "ipad", "size": "83.5x83.5", "scale": "2x", "pixels": 167, "filename": "AppIcon-83.5@2x~ipad.png"},
    {"idiom": "ios-marketing", "size": "1024x1024", "scale": "1x", "pixels": 1024, "filename": "AppIcon-1024.png"},
)

ADAPTIVE_LAUNCHER_XML = """<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@drawable/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
    <monochrome android:drawable="@mipmap/ic_launcher_monochrome" />
</adaptive-icon>
"""

ADAPTIVE_BACKGROUND_XML = f"""<?xml version="1.0" encoding="utf-8"?>
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    xmlns:aapt="http://schemas.android.com/aapt"
    android:width="108dp"
    android:height="108dp"
    android:viewportWidth="108"
    android:viewportHeight="108">
    <path
        android:fillColor="{BG_BASE_HEX}"
        android:pathData="M0,0h108v108h-108z" />
    <path android:pathData="M0,0h108v108h-108z">
        <aapt:attr name="android:fillColor">
            <gradient
                android:centerX="54"
                android:centerY="48"
                android:gradientRadius="56"
                android:type="radial">
                <item
                    android:color="#FF2E2547"
                    android:offset="0.0" />
                <item
                    android:color="#001B1726"
                    android:offset="1.0" />
            </gradient>
        </aapt:attr>
    </path>
</vector>
"""


def load_trimmed_square_artwork(source_path: Path) -> Image.Image:
    """Load the RGBA source icon, crop transparent margins, and center in a square canvas."""
    with Image.open(source_path) as raw:
        rgba = raw.convert("RGBA")
    bbox = rgba.getbbox()
    if bbox is None:
        raise ValueError(f"Source icon has no non-transparent pixels: {source_path}")
    cropped = rgba.crop(bbox)
    side = max(cropped.width, cropped.height)
    square = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    offset_x = (side - cropped.width) // 2
    offset_y = (side - cropped.height) // 2
    square.alpha_composite(cropped, (offset_x, offset_y))
    return square


def render_radial_background(size: int) -> Image.Image:
    """Render an opaque Material 3 violet-night background (#1B1726 -> #2E2547 center)."""
    base = Image.new("RGB", (size, size), BG_BASE_RGB)
    accent = Image.new("RGB", (size, size), BG_ACCENT_RGB)
    # Build a smooth radial falloff mask: bright at center (50%, 44%), zero well before corners.
    raw_grad = Image.radial_gradient("L")
    inv_grad = ImageOps.invert(raw_grad)
    # Smoothly roll off outside ~72% radius so all 4 corners remain pure #1B1726.
    lut = [
        int(round(255.0 * (max(0.0, (v - 72) / 183.0) ** 1.6)))
        for v in range(256)
    ]
    falloff = inv_grad.point(lut).resize((size, size), Image.Resampling.BICUBIC)
    # Shift highlight gently upward (centerY ~ 44%) to match vector drawable.
    shifted = Image.new("L", (size, size), 0)
    shifted.paste(falloff, (0, -int(round(size * 0.055))))
    return Image.composite(accent, base, shifted)


def render_centered_foreground(artwork: Image.Image, canvas_size: int, scale: float) -> Image.Image:
    """Place artwork centered onto a transparent RGBA square canvas at the given ratio."""
    icon_dim = max(1, int(round(canvas_size * scale)))
    resized = ImageOps.contain(artwork, (icon_dim, icon_dim), method=Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
    pos_x = (canvas_size - resized.width) // 2
    pos_y = (canvas_size - resized.height) // 2
    canvas.alpha_composite(resized, (pos_x, pos_y))
    return canvas


def render_monochrome_foreground(foreground: Image.Image) -> Image.Image:
    """Convert an RGBA foreground layer into a pure white silhouette preserving alpha."""
    alpha = foreground.getchannel("A")
    white = Image.new("L", foreground.size, 255)
    return Image.merge("RGBA", (white, white, white, alpha))


def render_masked_launcher(
    artwork: Image.Image,
    size: int,
    scale: float,
    round_circle: bool,
) -> Image.Image:
    """Render an Android legacy launcher icon (rounded-square or circular) over violet-night."""
    bg = render_radial_background(size).convert("RGBA")
    fg = render_centered_foreground(artwork, size, scale)
    composed = Image.alpha_composite(bg, fg)

    # 4x supersampled anti-aliased mask for crisp edges at every density.
    ss = 4
    ss_size = size * ss
    mask = Image.new("L", (ss_size, ss_size), 0)
    draw = ImageDraw.Draw(mask)
    if round_circle:
        draw.ellipse((0, 0, ss_size - 1, ss_size - 1), fill=255)
    else:
        radius = int(round(ss_size * 0.22))
        draw.rounded_rectangle((0, 0, ss_size - 1, ss_size - 1), radius=radius, fill=255)
    alpha_mask = mask.resize((size, size), Image.Resampling.LANCZOS)
    composed.putalpha(alpha_mask)
    return composed


def render_ios_opaque_icon(artwork: Image.Image, size: int) -> Image.Image:
    """Render an opaque RGB iOS AppIcon (zero alpha channel — App Store compliant)."""
    bg = render_radial_background(size).convert("RGBA")
    fg = render_centered_foreground(artwork, size, IOS_ICON_SCALE)
    composed = Image.alpha_composite(bg, fg)
    return composed.convert("RGB")


def save_deterministic_png(image: Image.Image, dest: Path) -> None:
    """Write a PNG cleanly and deterministically (no ancillary timestamps)."""
    dest.parent.mkdir(parents=True, exist_ok=True)
    image.save(dest, format="PNG", optimize=True)


def write_text_utf8(dest: Path, content: str) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(content, encoding="utf-8", newline="\n")


def generate_android_icons(artwork: Image.Image, android_res_dir: Path) -> list[Path]:
    """Generate Android adaptive XMLs, vector background, and density PNGs."""
    written: list[Path] = []

    bg_xml = android_res_dir / "drawable" / "ic_launcher_background.xml"
    write_text_utf8(bg_xml, ADAPTIVE_BACKGROUND_XML)
    written.append(bg_xml)

    for xml_name in ("ic_launcher.xml", "ic_launcher_round.xml"):
        xml_path = android_res_dir / "mipmap-anydpi-v26" / xml_name
        write_text_utf8(xml_path, ADAPTIVE_LAUNCHER_XML)
        written.append(xml_path)

    for qualifier, legacy_px, adaptive_px in ANDROID_DENSITIES:
        mipmap_dir = android_res_dir / f"mipmap-{qualifier}"

        legacy_icon = render_masked_launcher(artwork, legacy_px, LEGACY_ICON_SCALE, round_circle=False)
        legacy_path = mipmap_dir / "ic_launcher.png"
        save_deterministic_png(legacy_icon, legacy_path)
        written.append(legacy_path)

        round_icon = render_masked_launcher(artwork, legacy_px, ROUND_ICON_SCALE, round_circle=True)
        round_path = mipmap_dir / "ic_launcher_round.png"
        save_deterministic_png(round_icon, round_path)
        written.append(round_path)

        foreground_icon = render_centered_foreground(artwork, adaptive_px, ADAPTIVE_SAFE_SCALE)
        foreground_path = mipmap_dir / "ic_launcher_foreground.png"
        save_deterministic_png(foreground_icon, foreground_path)
        written.append(foreground_path)

        monochrome_icon = render_monochrome_foreground(foreground_icon)
        monochrome_path = mipmap_dir / "ic_launcher_monochrome.png"
        save_deterministic_png(monochrome_icon, monochrome_path)
        written.append(monochrome_path)

    return written


def generate_ios_icons(artwork: Image.Image, ios_xcassets_dir: Path) -> list[Path]:
    """Generate iOS Assets.xcassets/AppIcon.appiconset opaque RGB PNGs and Contents.json."""
    written: list[Path] = []
    appiconset_dir = ios_xcassets_dir / "AppIcon.appiconset"
    appiconset_dir.mkdir(parents=True, exist_ok=True)

    root_contents = {
        "info": {
            "author": "xcode",
            "version": 1,
        }
    }
    root_contents_path = ios_xcassets_dir / "Contents.json"
    write_text_utf8(root_contents_path, json.dumps(root_contents, indent=2) + "\n")
    written.append(root_contents_path)

    # Render each unique pixel size once for speed and identical pixel output.
    rendered_by_size: dict[int, Image.Image] = {}
    images_manifest: list[dict[str, str]] = []

    for slot in IOS_ICON_SLOTS:
        pixels = int(slot["pixels"])
        filename = str(slot["filename"])
        if pixels not in rendered_by_size:
            rendered_by_size[pixels] = render_ios_opaque_icon(artwork, pixels)
        dest = appiconset_dir / filename
        save_deterministic_png(rendered_by_size[pixels], dest)
        written.append(dest)
        images_manifest.append(
            {
                "filename": filename,
                "idiom": str(slot["idiom"]),
                "scale": str(slot["scale"]),
                "size": str(slot["size"]),
            }
        )

    appicon_contents = {
        "images": images_manifest,
        "info": {
            "author": "xcode",
            "version": 1,
        },
    }
    contents_path = appiconset_dir / "Contents.json"
    write_text_utf8(contents_path, json.dumps(appicon_contents, indent=2) + "\n")
    written.append(contents_path)

    return written


def parse_args(argv: Iterable[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Generate Android adaptive/monochrome icons and iOS AppIcon.appiconset."
    )
    parser.add_argument(
        "--source",
        type=Path,
        default=DEFAULT_SOURCE,
        help="Path to source RGBA PNG icon (default: src-tauri/icons/icon.png).",
    )
    parser.add_argument(
        "--android-res",
        type=Path,
        default=DEFAULT_ANDROID_RES,
        help="Output Android res/ directory (default: src-tauri/android-templates/res).",
    )
    parser.add_argument(
        "--ios-xcassets",
        type=Path,
        default=DEFAULT_IOS_XCASSETS,
        help="Output iOS Assets.xcassets directory (default: src-tauri/ios-templates/Assets.xcassets).",
    )
    return parser.parse_args(list(argv) if argv is not None else None)


def main(argv: Iterable[str] | None = None) -> int:
    args = parse_args(argv)
    if not args.source.is_file():
        print(f"error: source icon not found: {args.source}", file=sys.stderr)
        return 1

    artwork = load_trimmed_square_artwork(args.source)
    android_files = generate_android_icons(artwork, args.android_res)
    ios_files = generate_ios_icons(artwork, args.ios_xcassets)

    print(
        f"Generated {len(android_files)} Android icon assets under {args.android_res} "
        f"and {len(ios_files)} iOS AppIcon assets under {args.ios_xcassets}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
