#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
out=android/app/build/generated
set -- -t arm64-v8a
if [ "${EMULATOR:-0}" = 1 ]; then set -- "$@" -t x86_64; fi
cargo ndk "$@" -o "$out/jniLibs" build --locked -p epistle-android --lib
cargo run --locked -p epistle-android --features bindgen --bin bindgen -- generate --library "$out/jniLibs/arm64-v8a/libepistle_android.so" --language kotlin --out-dir "$out/kotlin" --no-format
