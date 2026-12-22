#!/usr/bin/env bash
# Builds the Rust core for iPhone and the Swift bindings for it, into Generated/. Needs macOS.
set -euo pipefail
cd "$(dirname "$0")/../probe-core"

out=../Generated
lib=target/aarch64-apple-ios/release/libprobe_core.a
rm -rf "$out"
mkdir -p "$out/Sources" "$out/Headers"

IPHONEOS_DEPLOYMENT_TARGET=26.0 cargo rustc --locked --release --lib \
  --target aarch64-apple-ios --crate-type staticlib

bindgen() {
  cargo run --locked --quiet --features bindgen --bin uniffi-bindgen-swift -- "$lib" "$@"
}
bindgen "$out/Sources" --swift-sources
# Not --xcframework: that writes a "framework module", which a plain library can't use.
bindgen "$out/Headers" --headers --modulemap \
  --module-name probe_coreFFI --modulemap-filename module.modulemap

xcodebuild -create-xcframework -library "$lib" -headers "$out/Headers" \
  -output "$out/ProbeCore.xcframework"
