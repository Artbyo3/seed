#!/usr/bin/env bash
# Run the full determinism report natively and as an aarch64 binary under QEMU user-mode, then
# diff them. Needs no root: QEMU is unpacked from its .deb into ~/qemu on first use.
# Usage (Linux or WSL): scripts/cross-arch-check.sh
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/seed-target}"
QEMU="$HOME/qemu/x/usr/bin/qemu-aarch64-static"
if [ ! -x "$QEMU" ]; then
  mkdir -p "$HOME/qemu" && (cd "$HOME/qemu" && apt download qemu-user-static && dpkg -x qemu-user-static*.deb x)
fi
rustup target add aarch64-unknown-linux-musl >/dev/null
cargo build -q --release -p seed-determinism --bin determinism-report
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld RUSTFLAGS="-C link-self-contained=yes" \
  cargo build -q --release -p seed-determinism --bin determinism-report --target aarch64-unknown-linux-musl
native=$("$CARGO_TARGET_DIR/release/determinism-report")
arm=$("$QEMU" "$CARGO_TARGET_DIR/aarch64-unknown-linux-musl/release/determinism-report")
if [ "$native" == "$arm" ]; then
  echo "MATCH $(uname -m) == aarch64 ($(echo "$native" | wc -l) lines)"
  echo "$native" | grep state_root
else
  diff <(echo "$native") <(echo "$arm") | head -40
  echo "DESYNC between $(uname -m) and aarch64" >&2
  exit 1
fi
