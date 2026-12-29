#!/usr/bin/env bash
set -euo pipefail

# Distro-agnostic build script for the native Linux TEQUILA launcher (Tauri v2).
# Usage:
#   bash linux/build-launcher.sh [--check-deps] [--debug]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
LAUNCHER_DIR="$REPO_ROOT/launcher"
TAURI_DIR="$LAUNCHER_DIR/src-tauri"

CHECK_ONLY=0
PROFILE="release"

for arg in "$@"; do
  case "$arg" in
    --check-deps) CHECK_ONLY=1 ;;
    --debug) PROFILE="debug" ;;
    --release) PROFILE="release" ;;
    -h|--help)
      cat <<'EOF'
Usage: bash linux/build-launcher.sh [options]

Builds the native Linux TEQUILA launcher (Tauri v2 + WebKitGTK 4.1).

Options:
  --check-deps   Verify required build tools and system libraries, then exit.
  --debug        Build a debug binary instead of a release binary.
  --release      Build an optimized release binary (default).
  -h, --help     Show this help message.
EOF
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 2
      ;;
  esac
done

missing=()

need_cmd() {
  local cmd="$1"
  local hint="$2"
  if ! command -v "$cmd" >/dev/null 2>&1; then
    missing+=("$cmd ($hint)")
  fi
}

need_pkg() {
  local pkg="$1"
  if command -v pkg-config >/dev/null 2>&1; then
    if ! pkg-config --exists "$pkg"; then
      missing+=("pkg-config:$pkg")
    fi
  fi
}

need_cmd cargo "Rust toolchain via rustup or distro package"
need_cmd rustc "Rust toolchain via rustup or distro package"
need_cmd node "Node.js 20+ (22 LTS recommended)"
need_cmd pnpm "pnpm package manager (corepack enable or npm i -g pnpm)"
need_cmd pkg-config "pkg-config / pkgconf"

need_pkg webkit2gtk-4.1
need_pkg gtk+-3.0
need_pkg openssl

if ((${#missing[@]} > 0)); then
  echo "Missing build dependencies for the native Linux launcher:" >&2
  for item in "${missing[@]}"; do
    echo "  - $item" >&2
  done
  cat >&2 <<'EOF'

Install the system packages for your distribution:
  Arch / CachyOS:  sudo pacman -S --needed webkit2gtk-4.1 gtk3 librsvg openssl pkgconf nodejs pnpm rustup
  Fedora:          sudo dnf install webkit2gtk4.1-devel gtk3-devel librsvg2-devel openssl-devel pkgconf nodejs pnpm
  Debian / Ubuntu: sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libssl-dev pkg-config nodejs npm
  openSUSE:        sudo zypper install webkit2gtk3-devel gtk3-devel librsvg-devel libopenssl-devel pkg-config nodejs22
EOF
  exit 1
fi

echo "All build dependencies found:"
echo "  rustc:      $(rustc --version)"
echo "  node:       $(node --version)"
echo "  pnpm:       $(pnpm --version)"
echo "  webkit2gtk: $(pkg-config --modversion webkit2gtk-4.1)"
echo "  gtk+-3.0:   $(pkg-config --modversion gtk+-3.0)"

if ((CHECK_ONLY)); then
  exit 0
fi

echo "==> Building launcher frontend..."
(
  cd "$LAUNCHER_DIR"
  COREPACK_ENABLE_AUTO_PIN=0 pnpm install --frozen-lockfile --config.strict-dep-builds=false
  pnpm run build
)

echo "==> Building native Linux launcher ($PROFILE)..."
cargo_args=(build --locked)
if [[ "$PROFILE" == "release" ]]; then
  cargo_args+=(--release)
fi

(
  cd "$TAURI_DIR"
  cargo "${cargo_args[@]}"
)

OUT_BIN="$TAURI_DIR/target/$PROFILE/tequila-launcher"
echo "==> Built: $OUT_BIN"
echo "Copy it beside tequila.exe (from tequila-win64.zip) and run ./tequila-launcher"
