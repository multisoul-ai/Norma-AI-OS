#!/usr/bin/env python3
"""Guard live video and Ego preview surfaces against CPU-frame regressions."""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path


def repo_root() -> Path:
    return Path(
        subprocess.check_output(
            ["git", "rev-parse", "--show-toplevel"],
            text=True,
        ).strip()
    )


def strip_rust_comments(source: str) -> str:
    output: list[str] = []
    i = 0
    in_block = 0
    in_string = False
    in_char = False
    escaped = False
    while i < len(source):
        ch = source[i]
        nxt = source[i + 1] if i + 1 < len(source) else ""

        if in_block:
            if ch == "/" and nxt == "*":
                in_block += 1
                output.extend("  ")
                i += 2
            elif ch == "*" and nxt == "/":
                in_block -= 1
                output.extend("  ")
                i += 2
            else:
                output.append("\n" if ch == "\n" else " ")
                i += 1
            continue

        if in_string:
            output.append(ch)
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
            i += 1
            continue

        if in_char:
            output.append(ch)
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == "'":
                in_char = False
            i += 1
            continue

        if ch == "/" and nxt == "/":
            while i < len(source) and source[i] != "\n":
                output.append(" ")
                i += 1
            continue
        if ch == "/" and nxt == "*":
            in_block = 1
            output.extend("  ")
            i += 2
            continue
        if ch == '"':
            in_string = True
        elif ch == "'":
            in_char = True
        output.append(ch)
        i += 1

    return "".join(output)


def add_failure(failures: list[str], path: Path, message: str, hint: str) -> None:
    failures.append(f"{path}: {message}\n  fix: {hint}")


def require_contains(
    failures: list[str],
    path: Path,
    source: str,
    needle: str,
    message: str,
    hint: str,
) -> None:
    if needle not in source:
        add_failure(failures, path, message, hint)


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Check live video wallpaper low-copy performance invariants."
    )
    parser.add_argument(
        "--staged",
        action="store_true",
        help="Accepted for pre-commit compatibility; this fixed-path rule still checks the relevant files.",
    )
    parser.add_argument(
        "--base",
        help="Accepted for CI compatibility; this fixed-path rule still checks the relevant files.",
    )
    parser.parse_args()

    root = repo_root()
    video_wallpaper = root / "crates/app/src/app/video_wallpaper.rs"
    video_decoder = root / "crates/app/src/app/video_decoder.rs"
    chrome = root / "crates/app/src/app/chrome.rs"
    license_gate = root / "crates/app/src/license_gate/gate_root.rs"
    ego_live = root / "crates/app/src/app/ego_preview/live.rs"
    ego_pacer = root / "crates/app/src/app/ego_preview/pacer.rs"
    ego_screencast = root / "crates/app/src/app/ego_preview/screencast.rs"
    ego_worker = root / "crates/app/src/app/ego_preview/worker.rs"
    ego_card = root / "crates/app/src/cards/browser/card.rs"

    failures: list[str] = []
    wall_raw = video_wallpaper.read_text()
    decoder_raw = video_decoder.read_text()
    chrome_raw = chrome.read_text()
    license_gate_raw = license_gate.read_text()
    ego_live_raw = ego_live.read_text()
    ego_pacer_raw = ego_pacer.read_text()
    ego_screencast_raw = ego_screencast.read_text()
    ego_worker_raw = ego_worker.read_text()
    ego_card_raw = ego_card.read_text()
    wall_code = strip_rust_comments(wall_raw)
    decoder_code = strip_rust_comments(decoder_raw)
    chrome_code = strip_rust_comments(chrome_raw)
    license_gate_code = strip_rust_comments(license_gate_raw)
    ego_live_code = strip_rust_comments(ego_live_raw)
    ego_pacer_code = strip_rust_comments(ego_pacer_raw)
    ego_screencast_code = strip_rust_comments(ego_screencast_raw)
    ego_worker_code = strip_rust_comments(ego_worker_raw)
    ego_card_code = strip_rust_comments(ego_card_raw)

    for token in (
        "RenderImage",
        "render_image_from_rgba",
        "next_frame_rgba",
        "render_video_wallpaper_image",
    ):
        if token in wall_code:
            add_failure(
                failures,
                video_wallpaper,
                f"live video wallpaper must not contain `{token}`",
                "keep live frames on the CVPixelBuffer/gpui::surface path; reserve CPU images for thumbnails.",
            )

    require_contains(
        failures,
        video_wallpaper,
        wall_code,
        "std::thread::Builder::new",
        "decoder must run on a dedicated OS thread",
        "spawn `decode_video_wallpaper_frames` with std::thread::Builder, not GPUI background_executor.",
    )
    require_contains(
        failures,
        video_wallpaper,
        wall_raw,
        '"multisoul-video-wallpaper-decoder"',
        "decoder thread must have a stable diagnostic name",
        'name the thread "multisoul-video-wallpaper-decoder".',
    )
    if re.search(
        r"background_executor\s*\(\)\s*\.\s*spawn\s*\(\s*async\s+move\s*\{[^}]*decode_video_wallpaper_frames",
        wall_code,
        re.DOTALL,
    ):
        add_failure(
            failures,
            video_wallpaper,
            "decoder loop must not run inside GPUI background_executor().spawn",
            "move the synchronous AVAssetReader loop to the dedicated decoder thread.",
        )

    for needle, message, hint in (
        (
            "setAlwaysCopiesSampleData(false)",
            "AVAssetReaderTrackOutput must disable sample data copies",
            "call setAlwaysCopiesSampleData(false) before startReading.",
        ),
        (
            "kCVPixelBufferMetalCompatibilityKey",
            "output settings must request Metal-compatible pixel buffers",
            "include kCVPixelBufferMetalCompatibilityKey = true in output settings.",
        ),
        (
            "kCVPixelBufferIOSurfacePropertiesKey",
            "output settings must request IOSurface-backed pixel buffers",
            "include kCVPixelBufferIOSurfacePropertiesKey = empty dictionary in output settings.",
        ),
        (
            "CVPixelBufferGetIOSurface",
            "DecodedVideoFrame must validate IOSurface backing without retaining it",
            "call CVPixelBufferGetIOSurface as a null check; do not wrap its borrowed pointer in CFRetained::from_raw.",
        ),
        (
            "CVPixelBufferGetPlaneCount(",
            "DecodedVideoFrame must validate the expected 420f plane layout",
            "reject live frames that are not bi-planar.",
        ),
    ):
        require_contains(failures, video_decoder, decoder_code, needle, message, hint)

    if "get_io_surface()" in decoder_code or "CFRetained::from_raw" in decoder_code and "CVPixelBufferGetIOSurface" in decoder_code and re.search(r"CFRetained::from_raw\s*\([^;]*CVPixelBufferGetIOSurface", decoder_code):
        add_failure(
            failures,
            video_decoder,
            "live frame validation must not take ownership of CVPixelBufferGetIOSurface",
            "use a non-retaining CVPixelBufferGetIOSurface null check to avoid over-releasing CoreVideo-owned surfaces.",
        )

    require_contains(
        failures,
        chrome,
        chrome_code,
        "render_video_wallpaper_surface",
        "chrome must mount the low-copy video wallpaper surface",
        "call render_video_wallpaper_surface() for live video wallpaper.",
    )
    if "render_video_wallpaper_image" in chrome_code:
        add_failure(
            failures,
            chrome,
            "chrome must not call the old CPU image video wallpaper path",
            "remove render_video_wallpaper_image() from live wallpaper rendering.",
        )

    require_contains(
        failures,
        license_gate,
        license_gate_code,
        "video_wallpaper_surface",
        "license gate must mount the shared low-copy video wallpaper surface",
        "reuse video_wallpaper_surface() instead of introducing a CPU image frame path.",
    )
    require_contains(
        failures,
        license_gate,
        license_gate_code,
        "sync_license_video_background",
        "license gate must start its video background outside the GPUI foreground decoder path",
        "sync the shared video wallpaper worker before rendering the activation shell.",
    )
    for token in ("RenderImage", "render_image_from_rgba", "next_frame_rgba"):
        if token in license_gate_code:
            add_failure(
                failures,
                license_gate,
                f"license gate video background must not contain `{token}`",
                "keep license live frames on the shared CVPixelBuffer/gpui::surface path.",
            )

    for token in ("RenderImage", "RgbaImage", "ImageReader", "captureScreenshot"):
        if token in ego_live_code:
            add_failure(
                failures,
                ego_live,
                f"Ego live capture must not contain `{token}`",
                "keep continuous Ego frames on the ScreenCaptureKit CVPixelBuffer/gpui::surface path; use snapshot.rs only as fallback.",
            )

    for needle, message, hint in (
        (
            "PixelFormat::YCbCr420f",
            "Ego live capture must request 420f frames",
            "configure SCStreamConfiguration with PixelFormat::YCbCr420f.",
        ),
        (
            "LatestSequenceMailbox",
            "Ego live capture must use a latest-frame mailbox",
            "replace pending frames instead of queueing stale frames.",
        ),
        (
            '"norma-ego-live-capture"',
            "Ego capture worker must have a stable diagnostic name",
            'name the dedicated worker thread "norma-ego-live-capture".',
        ),
        (
            "CVPixelBufferGetIOSurface",
            "Ego live frames must validate IOSurface backing",
            "reject non-IOSurface buffers before handing them to GPUI.",
        ),
    ):
        require_contains(failures, ego_live, ego_live_code, needle, message, hint)

    require_contains(
        failures,
        ego_card,
        ego_card_code,
        "surface(preview)",
        "Ego card must mount the low-copy GPUI surface",
        "render the current 420f CVPixelBuffer with gpui::surface().",
    )
    require_contains(
        failures,
        ego_pacer,
        ego_pacer_code,
        "previous + self.interval",
        "Ego primary preview must preserve a stable application-side frame cadence",
        "advance the presentation deadline from the previous deadline instead of the latest poll.",
    )
    require_contains(
        failures,
        ego_worker,
        ego_worker_code,
        "handle.join()",
        "Ego capture worker must be joined by its background reaper",
        "cancel the worker and hand its JoinHandle to a reaper so GPUI does not block.",
    )
    require_contains(
        failures,
        ego_worker,
        ego_worker_raw,
        '"norma-ego-worker-reaper"',
        "Ego capture worker reaper must have a stable diagnostic name",
        'name the background join thread "norma-ego-worker-reaper".',
    )

    for token in ("captureScreenshot", ".png"):
        if token in ego_screencast_code:
            add_failure(
                failures,
                ego_screencast,
                f"Ego CDP screencast must not contain `{token}`",
                "keep the primary preview on the persistent Page.startScreencast + Unix socket path.",
            )

    for needle, message, hint in (
        (
            "Page.startScreencast",
            "Ego primary preview must start a persistent CDP screencast",
            "use Page.startScreencast instead of polling captureScreenshot.",
        ),
        (
            "Page.screencastFrameAck",
            "Ego primary preview must acknowledge every CDP frame",
            "ack screencastFrame events so Chromium continues producing frames.",
        ),
        (
            "UnixListener",
            "Ego primary preview must stream through a local Unix socket",
            "do not rely on helper stdout, which is buffered until process exit.",
        ),
        (
            "LatestSequenceMailbox",
            "Ego CDP preview must use a latest-frame mailbox",
            "replace pending frames instead of queueing stale JPEGs.",
        ),
    ):
        require_contains(
            failures,
            ego_screencast,
            ego_screencast_code,
            needle,
            message,
            hint,
        )

    if failures:
        print("ERROR: video wallpaper performance guardrail violations found.", file=sys.stderr)
        print("\n".join(failures), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
