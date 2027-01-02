#!/bin/bash
# build-clean.sh SOURCE COMMIT TARGET VERSION TEQUILA: a build without leftovers, for everything that is compared or handed out.
# versions.py calls it. SOURCE: git clone of Tequila. TARGET: new folder. TEQUILA: an ordinary Tequila folder, lends D3D12 and SDL3.dll.
# Fresh copy of the source (only what is committed), empty build folder, new target folder.
# Never build while a measurement is running. Needs about 10 GB for the time of the build.
set -eo pipefail
[ $# -eq 5 ] || { sed -n 2,5p "$0"; exit 1; }
src=$(cygpath -u "$1"); out=$(cygpath -u "$3"); lend=$(cygpath -u "$5"); T=x86_64-pc-windows-msvc
stop() { echo "Stopped: $*"; exit 1; }
export PATH="$HOME/.cargo/bin:$PATH" SEP=$(printf '\037')
command -v cargo >/dev/null || stop "Rust is missing (https://rustup.rs)"
sha=$(git -C "$src" rev-parse --verify --short=9 "$2^{commit}")
[ ! -e "$out" ] || stop "$out exists, a clean build needs a new folder"
[ -f "$lend/D3D12/D3D12Core.dll" ] && [ -f "$lend/SDL3.dll" ] || stop "D3D12/D3D12Core.dll or SDL3.dll is missing in $lend"
b="$(dirname "$out")/building-$sha"; [ ! -e "$b" ] || stop "$b exists (left by a build that was broken off, delete it)"
if [ -z "$DXC" ]; then
  DXC=$(ls -d '/c/Program Files (x86)/Windows Kits/10/bin/'10.*/x64/dxc.exe /c/VulkanSDK/*/Bin/dxc.exe 2>/dev/null | sort -V | tail -1 || true)
  [ -n "$DXC" ] || stop "dxc.exe is missing: install the Windows SDK, or set DXC to its path"
  DXC=$(cygpath -w "$DXC")
fi
export DXC
mkdir -p "$b"; B=$(cygpath -w "$b")
trap 'cd "$(dirname "$out")"; rm -rf "$b"' EXIT   # also after a failed build: it takes 10 GB, and would stand in the way of the next one
git clone -q --no-hardlinks "$src" "$b/tequila"
git -C "$b/tequila" checkout -q --detach "$sha"
[ ! -f "$b/tequila/.gitmodules" ] || git -C "$b/tequila" submodule update -q --init --recursive
export CARGO_ENCODED_RUSTFLAGS="-C${SEP}target-cpu=x86-64-v3${SEP}--remap-path-prefix=$B\\tequila=tequila${SEP}--remap-path-prefix=$(cygpath -w "$HOME")=~"
export TEQUILA_BUILD_ID=$4 CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CC_SHELL_ESCAPED_FLAGS=1
J=${JOBS:-8}
export CARGO_TARGET_DIR="$B\\inner"
cd "$b/tequila/native"
# One by one: both in one call fail to link (LNK2019).
cargo build -j $J --release --locked -p tequila-game --lib --target $T
cargo build -j $J --release --locked -p tequila-game --bin tequila-native --target $T
gzip -dc "$b/tequila/.github/native-pipelines.gz" > "$b/render.pipelines"   # as the official release does it
export TEQUILA_NATIVE_LIST="$B\\render.pipelines" TEQUILA_NATIVE_DIR="$B\\inner\\$T\\release" TEQUILA_NATIVE_D3D12="$(cygpath -w "$lend/D3D12/D3D12Core.dll")"
export CARGO_TARGET_DIR="$B\\outer"
cd "$b/tequila"
cargo build -j $J --release --locked -p larp --features native-pack --target $T
new="$b/new"   # put together here and moved as a whole: what is broken off never looks like a build
mkdir "$new"; cp -r "$lend/D3D12" "$lend/SDL3.dll" "$new/"; touch "$new/tequila-portable.txt"   # tequila.exe unpacks native\ itself at its first start
[ ! -d "$b/outer/$T/release/shader-replace" ] || cp -r "$b/outer/$T/release/shader-replace" "$new/"   # the replacement shaders belong to the version; from v2.0.0 on there are none
cp "$b/outer/$T/release/tequila.exe" "$new/"
printf 'commit %s\nversion %s\nbuilt %s\n' "$(git -C "$b/tequila" rev-parse HEAD)" "$TEQUILA_BUILD_ID" "$(date '+%F %T')" > "$new/origin.txt"
mv "$new" "$out"
cd "$(dirname "$out")"; rm -rf "$b"   # the build folder of this call only
cat "$out/origin.txt"; ls -la "$out/tequila.exe"
