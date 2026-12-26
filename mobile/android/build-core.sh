#!/usr/bin/env bash
# Build crates/enoxian-mobile for Android and generate its Kotlin side.
#
# Usage: build-core.sh <output folder>
#
# Needs the NDK (ANDROID_NDK_HOME, or the newest one under the Android SDK) and
# the Rust targets of the ABIs in ENOXIAN_ABIS. Writes:
#   jniLibs/<abi>/libenoxian_mobile.so   the core, for the app
#   kotlin/                              UniFFI's Kotlin
#   host/libenoxian_mobile.{so,dylib}    the core for this computer, for the tests
set -euo pipefail

OUT="$(mkdir -p "$1" && cd "$1" && pwd)"
cd "$(dirname "$0")/../.."
# Android 8, as `minSdk` in app/build.gradle.kts.
API=26

case "$(uname -s)" in
    Darwin) HOST=darwin-x86_64; EXT=dylib ;;
    *) HOST=linux-x86_64; EXT=so ;;
esac
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK_LATEST_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)}}"
BIN="$NDK/toolchains/llvm/prebuilt/$HOST/bin"
[[ -d "$BIN" ]] || { echo "no Android NDK found; set ANDROID_NDK_HOME" >&2; exit 1; }

cargo build -q --locked -p enoxian-mobile --lib
mkdir -p "$OUT/host"
cp "target/debug/libenoxian_mobile.$EXT" "$OUT/host/"
rm -rf "$OUT/kotlin"
cargo run -q --locked -p enoxian-mobile --features bindgen --bin uniffi-bindgen -- \
    generate "target/debug/libenoxian_mobile.$EXT" --language kotlin --no-format --out-dir "$OUT/kotlin"

rm -rf "$OUT/jniLibs"
for abi in ${ENOXIAN_ABIS:-arm64-v8a}; do
    case "$abi" in
        arm64-v8a) target=aarch64-linux-android ;;
        x86_64) target=x86_64-linux-android ;;
        *) echo "unsupported ABI $abi" >&2; exit 1 ;;
    esac
    clang="$BIN/$target$API-clang"
    env_target="${target//-/_}"
    env "CC_$env_target=$clang" "CXX_$env_target=$clang++" "AR_$env_target=$BIN/llvm-ar" \
        "CARGO_TARGET_$(tr '[:lower:]' '[:upper:]' <<< "$env_target")_LINKER=$clang" \
        "CARGO_TARGET_$(tr '[:lower:]' '[:upper:]' <<< "$env_target")_RUSTFLAGS=-Clink-arg=-Wl,-z,max-page-size=16384" \
        cargo build --locked --profile mobile -p enoxian-mobile --lib --target "$target"
    mkdir -p "$OUT/jniLibs/$abi"
    cp "target/$target/mobile/libenoxian_mobile.so" "$OUT/jniLibs/$abi/"
done
