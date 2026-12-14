#!/usr/bin/env bash
# Launcher mandiri untuk Linux / macOS (terminal).
set -e
cd "$(dirname "$0")"

if [ ! -x target/release/minecraft-standalone ]; then
  echo "Build pertama kali (butuh Rust/cargo)…"
  cargo build --release
fi

exec ./target/release/minecraft-standalone "$@"
