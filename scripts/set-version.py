"""set-version.py <version, e.g. 0.8.0-rc1>, run in the checkout: writes it into every file scripts/build-release.ps1 compares.
The release action does this in its own checkout; nothing of it is committed. The newest section of CHANGELOG.md is taken for the version's."""
import json
import pathlib
import re
import sys

if len(sys.argv) != 2:
    sys.exit("usage: set-version.py <version>")
NEW = sys.argv[1].removeprefix("v")
if not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9a-z]+(\.[0-9a-z]+)*)?", NEW):
    sys.exit(f"not a version: {NEW}")


changes = {}


def stage(name, pattern, most=None):
    path = pathlib.Path(name)
    original, previous_count = changes[path] if path in changes else (path.read_bytes(), 0)
    text = original.decode()
    text, count = re.subn(pattern, lambda m: m[1] + NEW + m[2], text, flags=re.M)
    if not count or (most and count > most):
        sys.exit(f"{name}: the version stands there {count} times")
    changes[path] = (text.encode(), previous_count + count)


OLD = re.search(r'^version = "(.+?)"', pathlib.Path("Cargo.toml").read_text("utf-8"), re.M)[1]
old = re.escape(OLD)
for name in ("Cargo.toml", "launcher/src-tauri/Cargo.toml", "native/crates/tequila-overlay/Cargo.toml"):
    stage(name, rf'^(version = "){old}(")', 1)
for name in ("launcher/package.json", "launcher/src-tauri/tauri.conf.json"):
    stage(name, rf'^(\s*"version": "){old}(")', 1)
# The npm lockfile repeats the root version without changing dependency versions.
npm_lock = pathlib.Path("launcher/package-lock.json")
npm_old = re.escape(json.loads(npm_lock.read_bytes())["version"])
stage(npm_lock, rf'^(  "version": "){npm_old}(")', 1)
stage(npm_lock, rf'(^    "": \{{\r?\n      "name": "[^"]+",\r?\n      "version": "){npm_old}(")', 1)
# Our own packages alone: one from a registry has a source, and may well have the same number.
for name in ("Cargo.lock", "launcher/src-tauri/Cargo.lock", "native/Cargo.lock"):
    stage(name, rf'^(name = "[^"]+"\r?\nversion = "){old}("\r?\n(?!source))')
stage("CHANGELOG.md", rf"\A([\s\S]*?^## v?){old}((?=\s))", 1)

for path, (text, count) in changes.items():
    path.write_bytes(text)
    print(f"{path}: {NEW} ({count})")
