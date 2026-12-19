#!/usr/bin/env python3
"""Verify DisplayLink lifecycle guard after upgrading to gpui 0.3.0.

In gpui 0.3.0, macOS 14+ frame pacing uses `CADisplayLink` in
`gpui_platform_apple` (invalidated in `Drop`), and macOS 12–13 uses the
upstream shared `CVDisplayLink` registry in `gpui_platform_macos` (no longer
a Norma-maintained vendor patch under `vendor/gpui-0.2.2`).

This guard fails loudly instead of silently skipping:
1. Confirms `Cargo.lock` resolves `gpui_platform_macos` >= 0.3.0 and
   `gpui_platform_apple` >= 0.3.0.
2. Confirms `vendor/gpui_platform_apple-0.3.0/src/display_link.rs` exists,
   invalidates in `Drop`, and does not call `forget(` / `leak(`.
3. Confirms no custom `CVDisplayLink` implementation was re-introduced under
   `vendor/gpui*` without its own lifecycle probe.
"""
import importlib.util
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LOCKFILE = ROOT / "Cargo.lock"
APPLE_DISPLAY_LINK = ROOT / "vendor/gpui_platform_apple-0.3.0/src/display_link.rs"
MIN_VERSION = (0, 3, 0)


def load_rust_tokenizer():
    spec = importlib.util.spec_from_file_location(
        "check_resource_lifecycle", ROOT / "scripts/check-resource-lifecycle.py"
    )
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod.tokens


def drop_impl_contains_invalidate(code) -> bool:
    header = ["impl", "Drop", "for", "DisplayLink", "{"]
    for i in range(len(code) - len(header) + 1):
        if code[i : i + len(header)] != header:
            continue
        depth = 0
        body_start = i + len(header)
        for j in range(i + len(header) - 1, len(code)):
            if code[j] == "{":
                depth += 1
            elif code[j] == "}":
                depth -= 1
                if depth == 0:
                    body = code[body_start:j]
                    return "self . invalidate ( )" in " ".join(body)
    return False


def parse_lock_packages(text: str):
    packages = {}
    for block in re.split(r"(?m)^\[\[package\]\]\s*$", text)[1:]:
        name_m = re.search(r'(?m)^name\s*=\s*"([^"]+)"', block)
        ver_m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', block)
        if name_m and ver_m:
            packages.setdefault(name_m.group(1), []).append(ver_m.group(1))
    return packages


def parse_semver(raw: str):
    parts = raw.split("-")[0].split(".")
    return tuple(int(p) for p in parts[:3])


def main() -> int:
    packages = parse_lock_packages(LOCKFILE.read_text(encoding="utf-8"))

    for name in ("gpui_platform_macos", "gpui_platform_apple"):
        versions = packages.get(name, [])
        if not versions:
            raise AssertionError(f"Cargo.lock is missing required crate {name}")
        for version in versions:
            if parse_semver(version) < MIN_VERSION:
                raise AssertionError(
                    f"{name} {version} is below {MIN_VERSION}; upstream shared DisplayLink is not guaranteed"
                )

    if not APPLE_DISPLAY_LINK.is_file():
        raise AssertionError(f"missing expected file: {APPLE_DISPLAY_LINK.relative_to(ROOT)}")

    source = APPLE_DISPLAY_LINK.read_text(encoding="utf-8")
    code = load_rust_tokenizer()(source)
    if not drop_impl_contains_invalidate(code):
        raise AssertionError("impl Drop for DisplayLink must call self.invalidate() inside its body")
    joined = " ".join(code)
    if re.search(r"\b(?:forget|leak|into_raw) \(", joined) or "ManuallyDrop" in code:
        raise AssertionError("CADisplayLink must not use forget/leak/into_raw/ManuallyDrop")

    vendor_root = ROOT / "vendor"
    for path in sorted(vendor_root.glob("gpui*/**/*.rs")):
        text = path.read_text(encoding="utf-8")
        if "CVDisplayLinkCreate" in text:
            raise AssertionError(
                f"found vendored CVDisplayLinkCreate in {path.relative_to(ROOT)}; "
                "restore native heap lifecycle probe instead of relying on upstream guard"
            )

    print(
        "display-link guard passed: "
        f"gpui_platform_macos={packages['gpui_platform_macos']}, "
        f"gpui_platform_apple={packages['gpui_platform_apple']}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
