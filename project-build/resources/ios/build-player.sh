#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
unzip -q source.zip -d "$work"
rustup target add aarch64-apple-ios
export IPHONEOS_DEPLOYMENT_TARGET=27.0
export RUSTFLAGS="-C prefer-dynamic=no"
export CARGO_TARGET_DIR="$work/target"
cargo run --manifest-path "$work/Cargo.toml" --release -p whatever-script-vm --example compile-ios-vm --features ios-kit
cargo rustc --locked --manifest-path "$work/Cargo.toml" --release -p whatever-mobile --target aarch64-apple-ios --lib --crate-type staticlib
cp "$work/target/aarch64-apple-ios/release/libwhatever_mobile.a" .
echo "Open Game.xcodeproj, choose your signing team and run on your iPhone."
