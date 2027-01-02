"""set-version.py <version, e.g. 0.8.0-rc1>, run in the checkout: writes it into every file scripts/build-release.ps1 compares.
The release action does this in its own checkout; nothing of it is committed. The newest section of CHANGELOG.md is taken for the version's."""
import pathlib
import re
import sys

NEW = sys.argv[1].removeprefix("v")
if not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9a-z]+(\.[0-9a-z]+)*)?", NEW):
    sys.exit(f"not a version: {NEW}")


def change(name, pattern, most=None):
    path = pathlib.Path(name)
    text = path.read_bytes().decode()
    text, count = re.subn(pattern, lambda m: m[1] + NEW + m[2], text, flags=re.M)
    if not count or (most and count > most):
        sys.exit(f"{name}: the version stands there {count} times")
    path.write_bytes(text.encode())
    print(f"{name}: {NEW} ({count})")


OLD = re.search(r'^version = "(.+?)"', pathlib.Path("Cargo.toml").read_text("utf-8"), re.M)[1]
old = re.escape(OLD)
for name in ("Cargo.toml", "launcher/src-tauri/Cargo.toml", "native/crates/tequila-overlay/Cargo.toml", "native/crates/tequila-modtool/Cargo.toml"):
    change(name, rf'^(version = "){old}(")', 1)
for name in ("launcher/package.json", "launcher/src-tauri/tauri.conf.json"):
    change(name, rf'^(\s*"version": "){old}(")', 1)
# Our own packages alone: one from a registry has a source, and may well have the same number.
for name in ("Cargo.lock", "launcher/src-tauri/Cargo.lock", "native/Cargo.lock"):
    change(name, rf'^(name = "[^"]+"\r?\nversion = "){old}("\r?\n(?!source))')
change("CHANGELOG.md", rf"\A([\s\S]*?^## v?){old}((?=\s))", 1)
