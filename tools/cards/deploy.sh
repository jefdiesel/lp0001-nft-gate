#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Deploy stub for the Logos Pioneers static cards folder.
# Prints every file that would be uploaded from CARDS_OUT_DIR (default: out/pioneers),
# excluding internal dot-files (.cards-state.json, .cards-work, .cards.lock, .pioneers-art.png).
# Nothing is uploaded or sent to any remote server.
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
REPO_ROOT=$(cd "$SCRIPT_DIR/../.." && pwd)
OUT_DIR=${CARDS_OUT_DIR:-"$REPO_ROOT/out/pioneers"}
TARGET=${CARDS_DEPLOY_TARGET:-"<configure-static-host>/pioneers/"}

if [ ! -d "$OUT_DIR" ]; then
  echo "deploy.sh (stub): nothing to upload — output directory does not exist: $OUT_DIR" >&2
  exit 1
fi

echo "deploy.sh (stub): dry-run only — would upload static files from:"
echo "  source: $OUT_DIR"
echo "  target: $TARGET"
echo ""

COUNT=0
TOTAL_BYTES=0
while IFS= read -r -d '' file; do
  rel="${file#"$OUT_DIR/"}"
  size=$(wc -c < "$file" | tr -d ' ')
  printf '  would upload  %8s B  %s\n' "$size" "$rel"
  COUNT=$((COUNT + 1))
  TOTAL_BYTES=$((TOTAL_BYTES + size))
done < <(find "$OUT_DIR" -mindepth 1 \( -name '.*' -prune \) -o -type f -print0 | LC_ALL=C sort -z)

echo ""
echo "deploy.sh (stub): $COUNT file(s), $TOTAL_BYTES bytes total (no upload performed)."
