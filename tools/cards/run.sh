#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# One-command Logos Pioneers card pipeline (read -> render -> store -> publish).
# Safe to run every 5 minutes via cron/launchd:
#   - Uses an atomic lock directory so overlapping runs exit cleanly.
#   - Exits in < 1s when there are no new room entries.
#   - Stops and reports plainly if CARDS_WALLET balance < 20,000,000 LEZ.
#   - Isolates per-card errors so one failed entry never blocks others and retries next run.
#
# Required env:
#   CARDS_ROOM_PROGRAM   Base58 account ID of the deployed Logos Pioneers room program
#   CARDS_WALLET         Wallet directory (passed as LEE_WALLET_HOME_DIR to `names`)
#
# Optional env:
#   CARDS_RPC            Sequencer RPC URL (default: https://testnet.lez.logos.co)
#   CARDS_LNS_REGISTRY   LNS registry program ID (default: 7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U; "" disables)
#   CARDS_FROM           Public account inside CARDS_WALLET (default: wallet's default/first public account)
#   CARDS_NAMES_BIN      Path to `names` CLI binary (default: auto-detected in PATH)
#   CARDS_CHUNK_PROGRAM  ChunkTech program ID override (also honors LEZ_CHUNK_PROGRAM)
#   CARDS_NETWORK        Optional `--network` profile for `names` (e.g. lez-testnet, local)
#   CARDS_OUT_DIR        Output static folder (default: <repo>/out/pioneers)
#   CARDS_STATE_FILE     Persistent state file (default: <CARDS_OUT_DIR>/.cards-state.json)
#   CARDS_BASE_URL       Public base URL for Open Graph / Twitter image tags (e.g. https://pioneers.logos.co)
#   CARDS_FOOTER         Card/page footer (default: "Logos Pioneers · LEZ testnet")
#   CARDS_MIN_BALANCE    Minimum wallet balance in LEZ before stopping (default: 20000000)
#   QML_BIN              Path to Qt `qml` binary (auto-detected if unset)
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
REPO_ROOT=$(cd "$SCRIPT_DIR/../.." && pwd)

export CARDS_OUT_DIR=${CARDS_OUT_DIR:-"$REPO_ROOT/out/pioneers"}
export CARDS_STATE_FILE=${CARDS_STATE_FILE:-"$CARDS_OUT_DIR/.cards-state.json"}
export CARDS_WORK_DIR=${CARDS_WORK_DIR:-"$CARDS_OUT_DIR/.cards-work"}
export CARDS_ART_PNG=${CARDS_ART_PNG:-"$CARDS_OUT_DIR/.pioneers-art.png"}
export CARDS_RENDER_SCRIPT=${CARDS_RENDER_SCRIPT:-"$SCRIPT_DIR/render.sh"}

mkdir -p "$CARDS_OUT_DIR"

# Atomic lock directory (portable across macOS and Linux, stale-PID aware).
LOCK_DIR=${CARDS_LOCK_DIR:-"$CARDS_OUT_DIR/.cards.lock"}
acquire_lock() {
  if mkdir "$LOCK_DIR" 2>/dev/null; then
    printf '%s\n' "$$" > "$LOCK_DIR/pid"
    return 0
  fi
  if [ -f "$LOCK_DIR/pid" ]; then
    local old_pid
    old_pid=$(cat "$LOCK_DIR/pid" 2>/dev/null || true)
    if [ -n "$old_pid" ] && ! kill -0 "$old_pid" 2>/dev/null; then
      rm -rf "$LOCK_DIR"
      if mkdir "$LOCK_DIR" 2>/dev/null; then
        printf '%s\n' "$$" > "$LOCK_DIR/pid"
        return 0
      fi
    fi
  fi
  echo "pioneers-cards: another run is already active ($LOCK_DIR); exiting."
  exit 0
}
release_lock() {
  rm -rf "$LOCK_DIR" 2>/dev/null || true
}
acquire_lock
trap release_lock EXIT

# Ensure the Logos Pioneers art PNG is decoded once from committed fixtures.
if [ ! -f "$CARDS_ART_PNG" ]; then
  node "$SCRIPT_DIR/decode-art.mjs" "$CARDS_ART_PNG"
fi

# Locate `names` CLI if not explicitly provided.
if [ -z "${CARDS_NAMES_BIN:-}" ]; then
  if command -v names >/dev/null 2>&1; then
    export CARDS_NAMES_BIN
    CARDS_NAMES_BIN=$(command -v names)
  elif [ -x "$HOME/logos-build/names/target/release/names" ]; then
    export CARDS_NAMES_BIN="$HOME/logos-build/names/target/release/names"
  elif [ -x "$HOME/logos-build/collections-app/target/debug/names" ]; then
    export CARDS_NAMES_BIN="$HOME/logos-build/collections-app/target/debug/names"
  fi
fi

# Build `pioneers-cards` binary if missing (or if sources are newer than the binary).
BIN=${CARDS_BIN:-"$SCRIPT_DIR/target/release/pioneers-cards"}
if [ ! -x "$BIN" ]; then
  DEBUG_BIN="$SCRIPT_DIR/target/debug/pioneers-cards"
  if [ -x "$DEBUG_BIN" ]; then
    BIN="$DEBUG_BIN"
  else
    echo "pioneers-cards: building tools/cards binary..."
    nice -n 10 cargo build --manifest-path "$SCRIPT_DIR/Cargo.toml" -j 4
    BIN="$DEBUG_BIN"
  fi
fi

# Do not use `exec`: bash must stay alive so `trap release_lock EXIT` cleans up LOCK_DIR.
RC=0
"$BIN" run || RC=$?
exit "$RC"
