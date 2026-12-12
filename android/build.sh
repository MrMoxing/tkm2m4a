#!/usr/bin/env bash
# 在 PC 上交叉编译 Android 使用的 libtkm2m4a.so 与 tkmcli
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
WIN_ROOT="$(cygpath -m "$ROOT")"
NDK="${NDK:-/d/Android/SDK/ndk/27.0.12077973}"
TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/windows-x86_64/bin"
export CARGO_TARGET_DIR="$ROOT/target"

mkdir -p "$ROOT/bin/arm64-v8a" "$ROOT/bin/armeabi-v7a"

build_abi() {
  local abi="$1"
  local target="$2"
  local cc="$3"
  local ar="$4"

  echo "=== building $abi ($target) ==="
  local envkey
  envkey="$(printf '%s' "$target" | tr '[:lower:]-' '[:upper:]_')"
  export "CARGO_TARGET_${envkey}_LINKER=$TOOLCHAIN/$cc"
  export "CC_${target//-/_}=$TOOLCHAIN/$cc"
  export "AR_${target//-/_}=$TOOLCHAIN/$ar"

  cargo build --manifest-path "$ROOT/core/Cargo.toml" --release --target "$target"
  cp "$CARGO_TARGET_DIR/$target/release/libtkm2m4a.so" "$ROOT/bin/$abi/libtkm2m4a.so"

  RUSTFLAGS="-L native=$WIN_ROOT/bin/$abi" \
    cargo build --manifest-path "$ROOT/cli/Cargo.toml" --release --target "$target"
  cp "$CARGO_TARGET_DIR/$target/release/tkmcli" "$ROOT/bin/$abi/tkmcli"
}

build_abi arm64-v8a aarch64-linux-android \
  aarch64-linux-android21-clang.cmd llvm-ar.exe
build_abi armeabi-v7a armv7-linux-androideabi \
  armv7a-linux-androideabi21-clang.cmd llvm-ar.exe

echo "done:"
ls -lh "$ROOT/bin/arm64-v8a" "$ROOT/bin/armeabi-v7a"
