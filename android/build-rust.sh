#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
out=android/app/build/generated
cargo ndk -t arm64-v8a -o "$out/jniLibs" build --locked -p epistle-android --lib
cargo run --locked -p epistle-android --features bindgen --bin bindgen -- generate --library "$out/jniLibs/arm64-v8a/libepistle_android.so" --language kotlin --out-dir "$out/kotlin" --no-format
