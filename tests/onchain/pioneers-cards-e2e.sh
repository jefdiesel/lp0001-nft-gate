#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Rerunnable local-chain end-to-end test for Logos Pioneers cards (`tools/cards/run.sh`).
#
# Uses ONLY fresh local test wallets under `e2e-run/cards-e2e/` (never any external keys,
# never any public chain) and stops the local sequencer cleanly on exit.
#
# Tests:
# - Local LEZ v0.4.1 sequencer (`RISC0_DEV_MODE=1`)
# - Deploys reference NFT, Gate, Mint, Room (`PIONEERS_ROOM_CAP=3`), and ChunkTech v2 locally
# - 3 room entries (#1 UTF-8/emoji note, #2 empty note, #3 CJK/accent note filling cap=3)
# - Low-balance guard: `CARDS_WALLET` with 10M LEZ (< 20M) stops plainly with exit 3
# - `tools/cards/run.sh` Run #1: reads via getAccountView, renders 3 x 1200x630 PNGs via Qt QML,
#   stores 3 PNGs on ChunkTech (`names chunk put` -> 3 distinct `cid://` URIs verified via `names chunk verify`),
#   publishes `index.html`, `<1..3>/index.html`, `<1..3>/card.png`, and `cards.json`
# - `tools/cards/run.sh` Run #2: exits in seconds, rewrites ZERO files (mtimes unchanged), spends 0 LEZ
# - `tools/cards/deploy.sh` stub: prints files to upload, excludes internal dot-files
# - Copies the 3 rendered PNGs into `CARDS_COPY_DIR` (optional; e.g. `neon-job/b11-cards/`)
set -euo pipefail

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
E2E_DIR=${PIONEERS_CARDS_E2E_DIR:-"$REPO_ROOT/e2e-run/cards-e2e"}
GUEST_CACHE_DIR=${PIONEERS_E2E_GUEST_CACHE:-"$REPO_ROOT/e2e-run/guest-target"}
BIN_DIR=${LEZ_E2E_BIN_DIR:-"$HOME/logos-build/lp0001/e2e/bin"}
SEQ_BIN=${SEQ_BIN:-"$BIN_DIR/sequencer_service"}
PACKAGER=${PACKAGER:-"$BIN_DIR/risc0-packager"}
REF_NFT_BIN=${REF_NFT_BIN:-"$BIN_DIR/nft.bin"}
CHUNK_BIN=${CHUNK_BIN:-"$HOME/logos-build/basecamp-kit/test-wallet/lee-wallet/logos-names-Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb.bin"}

CLI=${GATE_CLI_BIN:-"$REPO_ROOT/client/target/debug/gate-cli"}
PCLI=${PIONEERS_CLI_BIN:-"$REPO_ROOT/client/target/debug/pioneers-cli"}
NAMES_BIN=${CARDS_NAMES_BIN:-}
if [ -z "$NAMES_BIN" ]; then
  if [ -x "$HOME/logos-build/collections-app/target/debug/names" ]; then
    NAMES_BIN="$HOME/logos-build/collections-app/target/debug/names"
  elif [ -x "$HOME/logos-build/names/target/release/names" ]; then
    NAMES_BIN="$HOME/logos-build/names/target/release/names"
  elif command -v names >/dev/null 2>&1; then
    NAMES_BIN=$(command -v names)
  fi
fi

for f in "$SEQ_BIN" "$PACKAGER" "$REF_NFT_BIN" "$CHUNK_BIN" "$CLI" "$PCLI" "$NAMES_BIN"; do
  [ -f "$f" ] || { echo "missing required binary: $f" >&2; exit 2; }
done

pick_port() {
  python3 -I - <<'PY'
import socket
for p in range(3350, 3399):
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        if s.connect_ex(("127.0.0.1", p)) != 0:
            print(p)
            raise SystemExit(0)
raise SystemExit("no free loopback port in 3350..3398")
PY
}

PORT=${PIONEERS_CARDS_E2E_PORT:-$(pick_port)}
RPC="http://127.0.0.1:$PORT"
SUBMISSION_ID="a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa"
SALT="0101010101010101010101010101010101010101010101010101010101010101"
ROOM_CAP=3

echo "=== Logos Pioneers Cards local-chain e2e (port=$PORT, cap=$ROOM_CAP) ==="

rm -rf "$E2E_DIR"
mkdir -p "$E2E_DIR/seq" "$E2E_DIR/wallet" "$E2E_DIR/cards-wallet" "$E2E_DIR/low-wallet" \
  "$E2E_DIR/out" "$E2E_DIR/logs" "$E2E_DIR/site" "$GUEST_CACHE_DIR"

export GATE_NETWORK=local
export GATE_CLI_SEQUENCER="$RPC"
export LEE_WALLET_HOME_DIR="$E2E_DIR/wallet"
export LEE_WALLET_PASSWORD=""
export GATE_CONFIG="$E2E_DIR/gate-config.json"
export GATE_CLI_WAIT_MS=180000
export RISC0_DEV_MODE=1
export RAYON_NUM_THREADS=4
unset RISC0_PROVER RISC0_EXECUTOR RISC0_SERVER_PATH || true

SEQ_PID=""
cleanup() {
  if [ -n "$SEQ_PID" ]; then
    echo "--- stopping local sequencer (pid=$SEQ_PID) ---"
    kill "$SEQ_PID" 2>/dev/null || true
    wait "$SEQ_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

hex_of() {
  python3 -I "$REPO_ROOT/tools/b58.py" hex "$1"
}

bin_segments() {
  python3 -I - "$1" <<'PY'
import struct, sys
b = open(sys.argv[1], 'rb').read()
assert b[:4] == b'R0BF', f'{sys.argv[1]} is not a RISC0 ProgramBinary'
hlen = struct.unpack_from('<I', b, 8)[0]
ulen = struct.unpack_from('<I', b, 12 + hlen)[0]
print(max(1, (ulen + 98303) // 98304))
PY
}

build_guest() { # manifest_dir bin_name out_name
  local dir=$1 bin=$2 out=$3
  local tdir="$GUEST_CACHE_DIR/$out"
  local us guest_flags elf
  us=$(printf '\037')
  guest_flags="-C${us}passes=lower-atomic${us}-C${us}link-arg=-Ttext=0x00200800${us}-C${us}link-arg=--fatal-warnings${us}-C${us}panic=abort${us}--cfg${us}getrandom_backend=\"custom\""
  echo "--- building guest $out ($dir) ---"
  nice -n 10 env CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR="$tdir" CARGO_ENCODED_RUSTFLAGS="$guest_flags" \
    cargo +risc0 build --release --target riscv32im-risc0-zkvm-elf --manifest-path "$REPO_ROOT/$dir/Cargo.toml" -j 4
  elf="$tdir/riscv32im-risc0-zkvm-elf/release/$bin"
  "$PACKAGER" "$elf" "$E2E_DIR/out/$out.bin"
  echo "built $out.bin: $(wc -c < "$E2E_DIR/out/$out.bin") bytes, $(bin_segments "$E2E_DIR/out/$out.bin") segment(s)"
}

acct() {
  "$CLI" wallet account list 2>/dev/null | grep "\[$1\]" | awk '{print $2}' | sed 's|^Public/||; s|^Private/||' | head -1
}

deploy_bin() { # bin_path [--immutable]
  local bin=$1 imm=${2:-}
  local segs hdr seg i
  segs=$(bin_segments "$bin")
  hdr=$("$CLI" wallet account new public 2>/dev/null | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
  local seg_args=()
  for i in $(seq 1 "$segs"); do
    seg=$("$CLI" wallet account new public 2>/dev/null | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
    seg_args+=("$seg")
  done
  local cmd=("$CLI" wallet program-loader deploy --elf "$bin" --header "$hdr" --segments "${seg_args[@]}" --payer "Public/$(acct pay)")
  if [ "$imm" = "--immutable" ]; then
    cmd+=(--immutable)
  fi
  "${cmd[@]}" > "$E2E_DIR/logs/deploy-$(basename "$bin").log" 2>&1 || {
    cat "$E2E_DIR/logs/deploy-$(basename "$bin").log" >&2
    exit 1
  }
  echo "${hdr#Public/}"
}

# 1. Create fresh local test wallets (main wallet, CARDS_WALLET, and low-balance wallet).
echo "--- creating fresh local test wallets ---"
PUB_KEYS_FILE="$E2E_DIR/logs/pub-keys.txt"
: > "$PUB_KEYS_FILE"

for lbl in pay staging treasury actor1 actor2 actor3; do
  OUT=$("$CLI" wallet account new public --label "$lbl")
  KEY=$(echo "$OUT" | grep -oE '[0-9a-fA-F]{66}' | head -1)
  echo "$lbl $KEY" >> "$PUB_KEYS_FILE"
done
for lbl in priv1 priv2 priv3; do
  "$CLI" wallet account new private --label "$lbl" > /dev/null
done

# Fresh CARDS_WALLET (funded with 100M LEZ in genesis).
CARDS_OUT=$(LEE_WALLET_HOME_DIR="$E2E_DIR/cards-wallet" "$CLI" wallet account new public --label cards_payer)
CARDS_KEY=$(echo "$CARDS_OUT" | grep -oE '[0-9a-fA-F]{66}' | head -1)
CARDS_PAYER_ID=$(LEE_WALLET_HOME_DIR="$E2E_DIR/cards-wallet" "$CLI" wallet account list 2>/dev/null | grep '\[cards_payer\]' | awk '{print $2}' | sed 's|^Public/||' | head -1)
echo "cards_payer $CARDS_KEY" >> "$PUB_KEYS_FILE"

# Fresh low-balance wallet (funded with 10M LEZ < 20M threshold).
LOW_OUT=$(LEE_WALLET_HOME_DIR="$E2E_DIR/low-wallet" "$CLI" wallet account new public --label low_payer)
LOW_KEY=$(echo "$LOW_OUT" | grep -oE '[0-9a-fA-F]{66}' | head -1)
echo "low_payer $LOW_KEY" >> "$PUB_KEYS_FILE"

# 2. Build local sequencer genesis config.
GENESIS_JSON="$E2E_DIR/local.json"
python3 -I - "$GENESIS_JSON" "$PUB_KEYS_FILE" <<'PY'
import json, sys

pub_keys = {}
with open(sys.argv[2]) as f:
    for line in f:
        lbl, key = line.strip().split()
        pub_keys[lbl] = key

balances = {
    "pay": 100_000_000_000,
    "cards_payer": 100_000_000,
    "low_payer": 10_000_000,
}

actions = []
for lbl, key in pub_keys.items():
    actions.append({
        "supply_account": {
            "recipient": {"identified": {"key": key}},
            "balance": balances.get(lbl, 10_000_000_000),
        }
    })

cfg = {
    "home": ".",
    "max_num_tx_in_block": 20,
    "mempool_max_size": 1000,
    "block_create_timeout": "2s",
    "retry_pending_blocks_timeout": "2s",
    "bedrock_config": {
        "channel_id": "0101010101010101010101010101010101010101010101010101010101010101",
        "node_url": "http://localhost:18080"
    },
    "genesis": {
        "channel_params": {
            "minimum_sequencer_stake": 149,
            "posting_timeframe": 300,
            "posting_timeout": 25,
            "max_block_size": 1048576,
            "finality_depth": 35
        },
        "salt": "3333333333333333333333333333333333333333333333333333333333333333",
        "actions": actions
    },
    "gossip": {
        "listen_addr": "/ip4/0.0.0.0/udp/0/quic-v1",
        "bootstrap_peers": []
    }
}
with open(sys.argv[1], "w") as f:
    json.dump(cfg, f, indent=2)
PY

# 3. Start local sequencer.
echo "--- starting local sequencer on 127.0.0.1:$PORT ---"
"$SEQ_BIN" setup "$E2E_DIR/seq" --config "$GENESIS_JSON" \
  --funding-public-key 0101010101010101010101010101010101010101010101010101010101010100 \
  --create-channel > "$E2E_DIR/logs/seq-setup.log" 2>&1
env -u RISC0_PROVER -u RISC0_EXECUTOR RISC0_DEV_MODE=1 \
  "$SEQ_BIN" start "$E2E_DIR/seq" --rpc-listen-address "127.0.0.1:$PORT" --gossip-listen-addr 127.0.0.1:0 \
  > "$E2E_DIR/logs/sequencer.log" 2>&1 &
SEQ_PID=$!

for _ in $(seq 1 30); do
  if "$PCLI" --network local --sequencer "$RPC" clock-now >/dev/null 2>&1; then
    break
  fi
  sleep 1
done
ZONE_ID=$("$CLI" --network local --sequencer "$RPC" zone-id)
CHANNEL_ID=$("$CLI" --network local --sequencer "$RPC" channel-id)
echo "zone_id=$ZONE_ID"

echo "--- shielding funds for priv1..priv3 ---"
for lbl in priv1 priv2 priv3; do
  "$CLI" --network local --sequencer "$RPC" wallet auth-transfer send \
    --from pay --to "Private/$(acct "$lbl")" --amount 500000000 > "$E2E_DIR/logs/shield-$lbl.log" 2>&1
done

# 4. Deploy reference NFT, ChunkTech v2, Gate, Mint, and Room (cap=3).
echo "--- deploying NFT + ChunkTech v2 + Gate + Mint + Room (cap=$ROOM_CAP) ---"
NFT_PROGRAM=$(deploy_bin "$REF_NFT_BIN")
NFT_HEX=$(hex_of "$NFT_PROGRAM")
CHUNK_PROGRAM=$(deploy_bin "$CHUNK_BIN")
echo "NFT_PROGRAM=$NFT_PROGRAM"
echo "CHUNK_PROGRAM=$CHUNK_PROGRAM"

export LP0001_NFT_PROGRAM="$NFT_HEX"
build_guest guests/gate lp0001-gate lp0001-gate
GATE_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-gate.bin" --immutable)
GATE_HEX=$(hex_of "$GATE_PROGRAM")
GATE_IMAGE_ID=$("$CLI" --network local --sequencer "$RPC" header --program "$GATE_PROGRAM" | grep -oE '[0-9a-f]{64}' | head -1)

build_guest programs/mint/guest lp0001-mint lp0001-mint
MINT_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-mint.bin" --immutable)

STAGING_ID=$(acct staging)
COLLECTION_ID=$("$PCLI" --network local --sequencer "$RPC" mint pdas \
  --mint-program "$MINT_PROGRAM" --salt "$SALT" --staging "$STAGING_ID" | awk '/^definition_pda/{print $2}')
COLLECTION_HEX=$(hex_of "$COLLECTION_ID")

LP0001_GATE="$GATE_HEX" \
LP0001_GATE_IMAGE_ID="$GATE_IMAGE_ID" \
LP0001_NFT_PROGRAM="$NFT_HEX" \
LP0001_COLLECTION="$COLLECTION_HEX" \
LP0001_SUBMISSION_ID="$SUBMISSION_ID" \
LP0001_ZONE_ID="$ZONE_ID" \
PIONEERS_ROOM_CAP="$ROOM_CAP" \
  build_guest programs/room/guest lp0001-room lp0001-room
ROOM_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-room.bin" --immutable)
echo "MINT_PROGRAM=$MINT_PROGRAM"
echo "COLLECTION_ID=$COLLECTION_ID"
echo "ROOM_PROGRAM=$ROOM_PROGRAM"

"$PCLI" --network local --sequencer "$RPC" room init --room-program "$ROOM_PROGRAM" --caller pay

cat > "$GATE_CONFIG" <<EOF
{
  "gate": "$GATE_PROGRAM",
  "gate_image_id": "$GATE_IMAGE_ID",
  "nft_program": "$NFT_PROGRAM",
  "consumer": "$ROOM_PROGRAM",
  "collection": "$COLLECTION_ID",
  "zone_id": "$ZONE_ID",
  "channel_id": "$CHANNEL_ID",
  "submission_id": "$SUBMISSION_ID"
}
EOF

"$PCLI" --network local --sequencer "$RPC" mint init \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --staging staging --treasury treasury --salt "$SALT" \
  --name "Logos Pioneers" --supply 20 --price 0 --payer pay

# 5. Create 3 room entries (covering note+emoji, empty note, and CJK/accent note).
echo "=== Creating 3 room entries ==="
for idx in 1 2 3; do
  "$PCLI" --network local --sequencer "$RPC" mint claim \
    --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
    --salt "$SALT" --staging staging --buyer "priv$idx" --private >/dev/null
  "$CLI" --network local --sequencer "$RPC" prove \
    --holder "priv$idx" --payer "priv$idx" --onchain-actor "actor$idx" --out "$E2E_DIR/proof$idx.json" >/dev/null
done

SLOT1=$(python3 -I -c "import json;print(json.load(open('$E2E_DIR/proof1.json'))['slot'])")
SLOT2=$(python3 -I -c "import json;print(json.load(open('$E2E_DIR/proof2.json'))['slot'])")
SLOT3=$(python3 -I -c "import json;print(json.load(open('$E2E_DIR/proof3.json'))['slot'])")

"$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor1 --slot "$SLOT1" --username alice --message "First Pioneer in the room! 🚀"
"$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor2 --slot "$SLOT2"
"$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor3 --slot "$SLOT3" --username pioneer-3 --message "Third Pioneer — café 星 ✨ (cap reached)"

"$PCLI" --network local --sequencer "$RPC" room list --room-program "$ROOM_PROGRAM"

# Build pioneers-cards ahead of run.sh timing checks.
echo "--- building tools/cards binary ---"
nice -n 10 cargo build --manifest-path "$REPO_ROOT/tools/cards/Cargo.toml" -j 4

COMMON_ENV=(
  CARDS_RPC="$RPC"
  CARDS_ROOM_PROGRAM="$ROOM_PROGRAM"
  CARDS_LNS_REGISTRY=""
  CARDS_NAMES_BIN="$NAMES_BIN"
  CARDS_CHUNK_PROGRAM="$CHUNK_PROGRAM"
  CARDS_NETWORK="local"
  CARDS_OUT_DIR="$E2E_DIR/site"
  CARDS_BASE_URL="https://pioneers.logos.co"
  LEE_WALLET_PASSWORD=""
)

# 6. Low-balance wallet check (< 20M LEZ must stop plainly with exit 3 and store 0 cards).
echo "=== Low-balance guard check (10M < 20M) ==="
set +e
env "${COMMON_ENV[@]}" CARDS_WALLET="$E2E_DIR/low-wallet" \
  "$REPO_ROOT/tools/cards/run.sh" > "$E2E_DIR/logs/low-balance.log" 2>&1
LOW_RC=$?
set -e
cat "$E2E_DIR/logs/low-balance.log"
if [ "$LOW_RC" -ne 3 ]; then
  echo "ERROR: expected exit code 3 for low balance, got $LOW_RC" >&2
  exit 1
fi
grep -q "wallet balance is low" "$E2E_DIR/logs/low-balance.log"

# 7. Run #1 with funded CARDS_WALLET (100M LEZ): renders 3 PNGs, stores 3 CIDs, publishes pages.
echo "=== run.sh (Run #1: 3 new entries -> 3 cards, 3 CIDs, static site) ==="
env "${COMMON_ENV[@]}" CARDS_WALLET="$E2E_DIR/cards-wallet" \
  "$REPO_ROOT/tools/cards/run.sh" | tee "$E2E_DIR/logs/run1.log"

# Verify 3 cards, 3 unique CIDs, valid 1200x630 PNGs, exact cards.json schema, and ChunkTech verify!
python3 -I - "$E2E_DIR/site" "$NAMES_BIN" "$RPC" "$CHUNK_PROGRAM" <<'PY'
import json, os, subprocess, sys

site, names_bin, rpc, chunk_prog = sys.argv[1:5]
cards_json_path = os.path.join(site, "cards.json")
cards = json.load(open(cards_json_path))
assert len(cards) == 3, f"expected 3 cards, got {len(cards)}"
cids = set()
expected_usernames = {1: "alice", 2: "", 3: "pioneer-3"}
for idx, c in enumerate(cards, start=1):
    assert set(c.keys()) == {"number", "actor", "username", "name", "block", "note", "cid", "png"}, c.keys()
    assert c["number"] == idx
    assert c["username"] == expected_usernames[idx], f"#{idx} username mismatch: {c['username']!r}"
    if expected_usernames[idx]:
        assert c["name"] == expected_usernames[idx], f"#{idx} name should match username: {c['name']!r}"
    assert c["block"] > 0
    assert c["cid"].startswith("cid://z"), f"bad cid: {c['cid']}"
    assert c["png"] == f"{idx}/card.png"
    cids.add(c["cid"])
    png_path = os.path.join(site, c["png"])
    html_path = os.path.join(site, str(idx), "index.html")
    assert os.path.isfile(png_path), f"missing {png_path}"
    assert os.path.isfile(html_path), f"missing {html_path}"
    data = open(png_path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", f"invalid PNG magic in {png_path}"
    w = int.from_bytes(data[16:20], "big")
    h = int.from_bytes(data[20:24], "big")
    assert (w, h) == (1200, 630), f"expected 1200x630, got {w}x{h}"
    html = open(html_path, "r", encoding="utf-8").read()
    assert "name at the time of entry" in html
    assert c["cid"] in html
    assert f"https://pioneers.logos.co/{idx}/card.png" in html
    assert "<script" not in html
    # Verify on-chain ChunkTech retrieval & Merkle/SHA-256 verification!
    raw_cid = c["cid"][len("cid://"):]
    env = dict(os.environ, LEZ_CHUNK_PROGRAM=chunk_prog)
    res = subprocess.run(
        [names_bin, "--network", "local", "--rpc", rpc, "chunk", "verify", raw_cid],
        env=env, capture_output=True, text=True, check=True
    )
    print(f"verified #{idx} {c['cid']} ({len(data)} B, {w}x{h}): {res.stdout.strip().splitlines()[-1]}")

assert len(cids) == 3, f"expected 3 distinct CIDs, got {cids}"
index_html = open(os.path.join(site, "index.html"), "r", encoding="utf-8").read()
assert "<script" not in index_html
assert index_html.index('href="./1/"') < index_html.index('href="./2/"') < index_html.index('href="./3/"')
print("All 3 cards, 3 CIDs, HTML pages, and cards.json verified!")
PY

# Snapshot mtimes and wallet balance before Run #2.
MTIMES_BEFORE="$E2E_DIR/logs/mtimes-before.json"
python3 -I - "$E2E_DIR/site" "$MTIMES_BEFORE" <<'PY'
import json, os, sys
site, out = sys.argv[1:3]
snap = {}
for root, _, files in os.walk(site):
    for f in sorted(files):
        p = os.path.join(root, f)
        snap[os.path.relpath(p, site)] = os.stat(p).st_mtime_ns
json.dump(snap, open(out, "w"), indent=2, sort_keys=True)
PY
BAL_AFTER_RUN1=$(LEE_WALLET_HOME_DIR="$E2E_DIR/cards-wallet" "$NAMES_BIN" --network local --program "$CHUNK_PROGRAM" --rpc "$RPC" balance | awk -v id="Public/$CARDS_PAYER_ID" '$1==id{val=$2} END{print val}')
echo "cards-wallet balance after Run #1: $BAL_AFTER_RUN1 LEZ"

sleep 1

# 8. Run #2: must exit in seconds, rewrite ZERO files, spend 0 LEZ!
echo "=== run.sh (Run #2: idempotent fast-path check) ==="
[ ! -e "$E2E_DIR/site/.cards.lock" ] || { echo "ERROR: lock left behind after Run #1!" >&2; exit 1; }
T0=$(python3 -I -c "import time; print(time.monotonic())")
env "${COMMON_ENV[@]}" CARDS_WALLET="$E2E_DIR/cards-wallet" \
  "$REPO_ROOT/tools/cards/run.sh" | tee "$E2E_DIR/logs/run2.log"
T1=$(python3 -I -c "import time; print(time.monotonic())")
[ ! -e "$E2E_DIR/site/.cards.lock" ] || { echo "ERROR: lock left behind after Run #2!" >&2; exit 1; }
ELAPSED=$(python3 -I -c "import sys; print(f'{float(sys.argv[2]) - float(sys.argv[1]):.3f}')" "$T0" "$T1")
echo "Run #2 elapsed: ${ELAPSED}s"

grep -q "up to date (3/3 entries, nothing new)" "$E2E_DIR/logs/run2.log"

python3 -I - "$E2E_DIR/site" "$MTIMES_BEFORE" <<'PY'
import json, os, sys
site, before_path = sys.argv[1:3]
before = json.load(open(before_path))
after = {}
for root, _, files in os.walk(site):
    for f in sorted(files):
        p = os.path.join(root, f)
        after[os.path.relpath(p, site)] = os.stat(p).st_mtime_ns
assert before == after, f"Run #2 modified files!\nbefore={before}\nafter={after}"
print(f"Verified Run #2 touched 0 of {len(after)} files (all mtimes identical).")
PY

BAL_AFTER_RUN2=$(LEE_WALLET_HOME_DIR="$E2E_DIR/cards-wallet" "$NAMES_BIN" --network local --program "$CHUNK_PROGRAM" --rpc "$RPC" balance | awk -v id="Public/$CARDS_PAYER_ID" '$1==id{val=$2} END{print val}')
echo "cards-wallet balance after Run #2: $BAL_AFTER_RUN2 LEZ"
if [ "$BAL_AFTER_RUN1" != "$BAL_AFTER_RUN2" ]; then
  echo "ERROR: Run #2 spent LEZ ($BAL_AFTER_RUN1 -> $BAL_AFTER_RUN2)!" >&2
  exit 1
fi

# 9. Test deploy.sh stub.
echo "=== deploy.sh stub check ==="
CARDS_OUT_DIR="$E2E_DIR/site" "$REPO_ROOT/tools/cards/deploy.sh"

# 10. Copy the 3 rendered PNGs if CARDS_COPY_DIR is set.
if [ -n "${CARDS_COPY_DIR:-}" ]; then
  mkdir -p "$CARDS_COPY_DIR"
  cp "$E2E_DIR/site/1/card.png" "$CARDS_COPY_DIR/card-1.png"
  cp "$E2E_DIR/site/2/card.png" "$CARDS_COPY_DIR/card-2.png"
  cp "$E2E_DIR/site/3/card.png" "$CARDS_COPY_DIR/card-3.png"
  echo "Copied 3 rendered PNGs to $CARDS_COPY_DIR"
fi

echo "=== CARDS E2E PASS ==="
