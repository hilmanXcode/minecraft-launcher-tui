#!/bin/zsh
# Klik dua kali untuk membuka launcher mandiri (Rust + Ratatui).
cd "$(dirname "$0")" || exit 1

if [ ! -x target/release/minecraft-standalone ]; then
  echo "Build pertama kali (butuh Rust/cargo)…"
  cargo build --release || { echo; read -r "?Build gagal. Enter untuk menutup…"; exit 1; }
fi

exec ./target/release/minecraft-standalone "$@"
