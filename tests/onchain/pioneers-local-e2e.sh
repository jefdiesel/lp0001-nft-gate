#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Rerunnable local-chain end-to-end test for Logos Pioneers (mint + room + gate + NFT) on
# standalone LEZ v0.4.1 sequencer in dev mode (`RISC0_DEV_MODE=1`).
#
# Uses ONLY fresh local test accounts generated under `e2e-run/` (never any external keys,
# never any public chain) and stops the local sequencer cleanly on exit.
set -euo pipefail

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
E2E_DIR=${PIONEERS_E2E_DIR:-"$REPO_ROOT/e2e-run"}
BIN_DIR=${LEZ_E2E_BIN_DIR:-"$HOME/logos-build/lp0001/e2e/bin"}
SEQ_BIN=${SEQ_BIN:-"$BIN_DIR/sequencer_service"}
PACKAGER=${PACKAGER:-"$BIN_DIR/risc0-packager"}
REF_NFT_BIN=${REF_NFT_BIN:-"$BIN_DIR/nft.bin"}

CLI=${GATE_CLI_BIN:-"$REPO_ROOT/client/target/debug/gate-cli"}
PCLI=${PIONEERS_CLI_BIN:-"$REPO_ROOT/client/target/debug/pioneers-cli"}

for f in "$SEQ_BIN" "$PACKAGER" "$REF_NFT_BIN" "$CLI" "$PCLI"; do
  [ -f "$f" ] || { echo "missing required binary: $f" >&2; exit 2; }
done

# Pick a free loopback port (avoid 3320 if busy).
pick_port() {
  python3 -I - <<'PY'
import socket
for p in range(3328, 3399):
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        if s.connect_ex(("127.0.0.1", p)) != 0:
            print(p)
            raise SystemExit(0)
raise SystemExit("no free loopback port in 3328..3398")
PY
}

PORT=${PIONEERS_E2E_PORT:-$(pick_port)}
RPC="http://127.0.0.1:$PORT"
SUBMISSION_ID="a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa"
SALT="0101010101010101010101010101010101010101010101010101010101010101"
SALT_PAID="0202020202020202020202020202020202020202020202020202020202020202"
OPEN_PERIOD_MS=${PIONEERS_E2E_OPEN_PERIOD_MS:-360000}
MIN_TOTAL=3
MIN_AFTER_CUTOFF=2

echo "=== Logos Pioneers local-chain e2e (port=$PORT, open_period=${OPEN_PERIOD_MS}ms, min_total=$MIN_TOTAL, min_after=$MIN_AFTER_CUTOFF) ==="

# Fresh state under e2e-run/ (keep guest-target cached for fast reruns).
rm -rf "$E2E_DIR/seq" "$E2E_DIR/wallet" "$E2E_DIR/out" "$E2E_DIR/logs"
mkdir -p "$E2E_DIR/seq" "$E2E_DIR/wallet" "$E2E_DIR/out" "$E2E_DIR/logs" "$E2E_DIR/guest-target"

export GATE_NETWORK=local
export GATE_CLI_SEQUENCER="$RPC"
export LEE_WALLET_HOME_DIR="$E2E_DIR/wallet"
export LEE_WALLET_PASSWORD=""
export GATE_CONFIG="$E2E_DIR/gate-config.json"
export GATE_CLI_WAIT_MS=180000
export RISC0_DEV_MODE=1
export RISC0_PROVER=local
export RAYON_NUM_THREADS=4
unset RISC0_EXECUTOR RISC0_SERVER_PATH || true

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
  local tdir="$E2E_DIR/guest-target/$out"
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

init_key_of() {
  "$CLI" wallet account get --keys --account-id "Public/$1" 2>/dev/null | grep -oE '[0-9a-fA-F]{66}' | head -1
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

# 1. Create fresh local wallet and fresh local test accounts (zero external keys).
echo "--- creating fresh local wallet under $LEE_WALLET_HOME_DIR ---"
mkdir -p "$LEE_WALLET_HOME_DIR"

PUB_LABELS=(pay staging staging_paid treasury pub_buyer1 pub_buyer_paid pub_buyer_extra actor1 actor2 actor3 actor4 actor_dup)
PRIV_LABELS=(priv1 priv2 priv3 priv4 priv_paid priv_closed_test)

# Capture initial keys printed by `wallet account new public` offline (before sequencer starts).
PUB_KEYS_FILE="$E2E_DIR/logs/pub-keys.txt"
: > "$PUB_KEYS_FILE"
for lbl in "${PUB_LABELS[@]}"; do
  OUT=$("$CLI" wallet account new public --label "$lbl")
  KEY=$(echo "$OUT" | grep -oE '[0-9a-fA-F]{66}' | head -1)
  [ -n "$KEY" ] || { echo "failed to parse initial key for $lbl: $OUT" >&2; exit 1; }
  echo "$lbl $KEY" >> "$PUB_KEYS_FILE"
done
for lbl in "${PRIV_LABELS[@]}"; do
  "$CLI" wallet account new private --label "$lbl" > /dev/null
done

# 2. Build fresh local sequencer genesis config funding only our fresh local accounts.
GENESIS_JSON="$E2E_DIR/local.json"
python3 -I - "$GENESIS_JSON" "$PUB_KEYS_FILE" <<PY
import json, subprocess, sys

cli = "$CLI"
priv_labels = "${PRIV_LABELS[*]}".split()

pub_keys = {}
with open(sys.argv[2]) as f:
    for line in f:
        lbl, key = line.strip().split()
        pub_keys[lbl] = key

out = subprocess.check_output([cli, "wallet", "account", "list"], text=True)
accts = {}
for line in out.splitlines():
    parts = line.split()
    for p in parts:
        if p.startswith("[") and p.endswith("]"):
            lbl = p[1:-1]
            for q in parts:
                if q.startswith("Public/") or q.startswith("Private/"):
                    accts[lbl] = q

actions = []
for lbl, key in pub_keys.items():
    bal = 100_000_000_000 if lbl == "pay" else 10_000_000_000
    actions.append({
        "supply_account": {
            "recipient": {"identified": {"key": key}},
            "balance": bal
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
        "salt": "2222222222222222222222222222222222222222222222222222222222222222",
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

# 3. Start local standalone sequencer on loopback port.
echo "--- starting local sequencer on 127.0.0.1:$PORT ---"
"$SEQ_BIN" setup "$E2E_DIR/seq" --config "$GENESIS_JSON" \
  --funding-public-key 0101010101010101010101010101010101010101010101010101010101010100 \
  --create-channel > "$E2E_DIR/logs/seq-setup.log" 2>&1
env -u RISC0_PROVER -u RISC0_EXECUTOR RISC0_DEV_MODE=1 \
  "$SEQ_BIN" start "$E2E_DIR/seq" --rpc-listen-address "127.0.0.1:$PORT" --gossip-listen-addr 127.0.0.1:0 \
  > "$E2E_DIR/logs/sequencer.log" 2>&1 &
SEQ_PID=$!

for i in $(seq 1 30); do
  if "$PCLI" --network local --sequencer "$RPC" clock-now >/dev/null 2>&1; then
    break
  fi
  sleep 1
done
"$PCLI" --network local --sequencer "$RPC" clock-now

ZONE_ID=$("$CLI" --network local --sequencer "$RPC" zone-id)
CHANNEL_ID=$("$CLI" --network local --sequencer "$RPC" channel-id)
echo "zone_id=$ZONE_ID channel_id=$CHANNEL_ID"

echo "--- shielding test funds from pay -> priv1..priv4 + priv_closed_test ---"
for lbl in "${PRIV_LABELS[@]}"; do
  "$CLI" --network local --sequencer "$RPC" wallet auth-transfer send \
    --from pay --to "Private/$(acct "$lbl")" --amount 500000000 > "$E2E_DIR/logs/shield-$lbl.log" 2>&1 || {
      cat "$E2E_DIR/logs/shield-$lbl.log" >&2
      exit 1
    }
done

# 4. Deploy reference NFT program + gate (immutable).
echo "--- deploying reference NFT program ---"
NFT_PROGRAM=$(deploy_bin "$REF_NFT_BIN")
NFT_HEX=$(hex_of "$NFT_PROGRAM")
echo "NFT_PROGRAM=$NFT_PROGRAM ($NFT_HEX)"

export LP0001_NFT_PROGRAM="$NFT_HEX"
build_guest guests/gate lp0001-gate lp0001-gate
GATE_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-gate.bin" --immutable)
GATE_HEX=$(hex_of "$GATE_PROGRAM")
GATE_HEADER=$("$CLI" --network local --sequencer "$RPC" header --program "$GATE_PROGRAM")
GATE_IMAGE_ID=$(echo "$GATE_HEADER" | grep -oE '[0-9a-f]{64}' | head -1)
echo "GATE_PROGRAM=$GATE_PROGRAM ($GATE_HEX)"
echo "GATE_IMAGE_ID=$GATE_IMAGE_ID"

# 5. Deploy order Step 1: Build + deploy Mint program (immutable).
PIONEERS_MIN_TOTAL="$MIN_TOTAL" PIONEERS_MIN_AFTER_CUTOFF="$MIN_AFTER_CUTOFF" \
  build_guest programs/mint/guest lp0001-mint lp0001-mint
MINT_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-mint.bin" --immutable)
echo "MINT_PROGRAM=$MINT_PROGRAM"

# 6. Deploy order Step 2: Compute definition PDA from mint program id, salt, and staging account.
STAGING_ID=$(acct staging)
echo "--- computing initializer-bound PDAs ---"
PDAS_OUT=$("$PCLI" --network local --sequencer "$RPC" mint pdas \
  --mint-program "$MINT_PROGRAM" --salt "$SALT" --staging "$STAGING_ID")
echo "$PDAS_OUT"
COLLECTION_ID=$(echo "$PDAS_OUT" | awk '/^definition_pda/{print $2}')
COLLECTION_HEX=$(hex_of "$COLLECTION_ID")
echo "COLLECTION_ID=$COLLECTION_ID ($COLLECTION_HEX)"

# 7. Deploy order Step 3: Build + deploy Room program (immutable) with COLLECTION_ID pinned.
NOW_MS=$("$PCLI" --network local --sequencer "$RPC" clock-now | awk '{print $4}')
OPENING_TIME_MS=$NOW_MS
CUTOFF_MS=$((OPENING_TIME_MS + OPEN_PERIOD_MS))
echo "OPENING_TIME_MS=$OPENING_TIME_MS OPEN_PERIOD_MS=$OPEN_PERIOD_MS CUTOFF_MS=$CUTOFF_MS"

LP0001_GATE="$GATE_HEX" \
LP0001_GATE_IMAGE_ID="$GATE_IMAGE_ID" \
LP0001_NFT_PROGRAM="$NFT_HEX" \
LP0001_COLLECTION="$COLLECTION_HEX" \
LP0001_SUBMISSION_ID="$SUBMISSION_ID" \
LP0001_ZONE_ID="$ZONE_ID" \
PIONEERS_OPENING_TIME_MS="$OPENING_TIME_MS" \
PIONEERS_OPEN_PERIOD_MS="$OPEN_PERIOD_MS" \
  build_guest programs/room/guest lp0001-room lp0001-room
ROOM_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-room.bin" --immutable)
echo "ROOM_PROGRAM=$ROOM_PROGRAM"

echo "--- room init ---"
"$PCLI" --network local --sequencer "$RPC" room init \
  --room-program "$ROOM_PROGRAM" --caller pay

# Write gate-config.json pointing consumer at ROOM_PROGRAM so gate-cli prove works out of the box!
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

# 8. Deploy order Step 4: Mint Init (price 0 — production setting, default ChunkTech CID URI).
echo "=== STEP A: Mint Init (price=0, 1-tx staging) ==="
"$PCLI" --network local --sequencer "$RPC" mint init \
  --mint-program "$MINT_PROGRAM" \
  --nft-program "$NFT_PROGRAM" \
  --room-program "$ROOM_PROGRAM" \
  --staging staging \
  --treasury treasury \
  --salt "$SALT" \
  --name "Logos Pioneers" \
  --supply 20 \
  --price 0 \
  --payer pay

"$PCLI" --network local --sequencer "$RPC" mint state \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" --salt "$SALT" --staging staging

# 9. Public claim (price 0) in ONE transaction for fresh public account pub_buyer1.
echo "=== STEP B: Public Claim (price=0, 1 tx, fresh public account pub_buyer1) ==="
"$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" --staging staging --buyer pub_buyer1

echo "--- Refusal check: public buyer claiming a second copy must fail ---"
if "$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" --staging staging --buyer pub_buyer1 --dry-run 2>&1 | tee "$E2E_DIR/logs/refuse-already-holding.log"; then
  echo "ERROR: second claim by already-holding buyer unexpectedly succeeded!" >&2
  exit 1
fi
grep -q "recipient already holds an NFT" "$E2E_DIR/logs/refuse-already-holding.log"

# 10. Private claim (price 0, Mode 3A promoted) in ONE transaction for brand-new private account priv1!
echo "=== STEP C: Private Claim (price=0, Mode 3A promoted, ONE tx for brand-new priv1) ==="
PRIV1_OUT=$("$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" --staging staging --buyer priv1 --private)
echo "$PRIV1_OUT"
PRIV1_TX=$(echo "$PRIV1_OUT" | awk '/^claim_private_ok/{print $3}')
PRIV1_ID=$(acct priv1)
DECODE_PRIV1=$("$CLI" --network local --sequencer "$RPC" decode-tx --hash "$PRIV1_TX")
if echo "$DECODE_PRIV1" | grep -q "$PRIV1_ID"; then
  echo "ERROR: canonical private account id leaked into private claim tx!" >&2
  exit 1
fi
echo "privacy_verified: priv1 canonical id $PRIV1_ID absent from tx $PRIV1_TX"

# 10b. Paid path (price=10_000_000) on a second salt: both public and 1-tx private claim.
echo "=== STEP C2: Paid Path Check (price=10000000, public + 1-tx private claim) ==="
"$PCLI" --network local --sequencer "$RPC" mint init \
  --mint-program "$MINT_PROGRAM" \
  --nft-program "$NFT_PROGRAM" \
  --room-program "$ROOM_PROGRAM" \
  --staging staging_paid \
  --treasury treasury \
  --salt "$SALT_PAID" \
  --name "Logos Pioneers Paid" \
  --supply 10 \
  --price 10000000 \
  --payer pay

"$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT_PAID" --staging staging_paid --buyer pub_buyer_paid

"$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT_PAID" --staging staging_paid --buyer priv_paid --private

# 11. On-chain gate-cli prove for priv1 -> room enter -> Entry #1!
echo "=== STEP D: On-chain gate-cli prove (priv1 -> actor1) + room enter (#1) ==="
"$CLI" --network local --sequencer "$RPC" prove \
  --holder priv1 --payer priv1 --onchain-actor actor1 --out "$E2E_DIR/proof1.json"
SLOT1=$(python3 -I -c "import json;print(json.load(open('$E2E_DIR/proof1.json'))['slot'])")
echo "SLOT1=$SLOT1"

"$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor1 --slot "$SLOT1" --message "First Pioneer in the room! 🚀"

"$PCLI" --network local --sequencer "$RPC" room entry --room-program "$ROOM_PROGRAM" 1

# 12. Refusals for second entry: (a) same slot with another actor, (b) same actor with another slot.
echo "=== STEP E: Refusals for second entry (same slot & same actor) ==="
"$CLI" --network local --sequencer "$RPC" prove \
  --holder priv1 --payer priv1 --onchain-actor actor_dup --out "$E2E_DIR/proof1_dup_slot.json"
if "$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor_dup --slot "$SLOT1" --message "Duplicate slot attempt" --dry-run \
  2>&1 | tee "$E2E_DIR/logs/refuse-dup-slot.log"; then
  echo "ERROR: duplicate slot entry unexpectedly succeeded!" >&2
  exit 1
fi
grep -q "room: slot already entered" "$E2E_DIR/logs/refuse-dup-slot.log"

echo "--- Claiming for priv2 (1 private tx) ---"
"$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" --staging staging --buyer priv2 --private

"$CLI" --network local --sequencer "$RPC" prove \
  --holder priv2 --payer priv2 --onchain-actor actor1 --out "$E2E_DIR/proof2_dup_actor.json"
SLOT2=$(python3 -I -c "import json;print(json.load(open('$E2E_DIR/proof2_dup_actor.json'))['slot'])")
if "$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor1 --slot "$SLOT2" --message "Duplicate actor attempt" --dry-run \
  2>&1 | tee "$E2E_DIR/logs/refuse-dup-actor.log"; then
  echo "ERROR: duplicate actor entry unexpectedly succeeded!" >&2
  exit 1
fi
grep -q "room: actor already entered" "$E2E_DIR/logs/refuse-dup-actor.log"

# 13. Second account enters room -> Entry #2!
echo "=== STEP F: Second account enters room (priv2 -> actor2 -> #2) ==="
"$CLI" --network local --sequencer "$RPC" prove \
  --holder priv2 --payer priv2 --onchain-actor actor2 --out "$E2E_DIR/proof2.json"
"$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor2 --slot "$SLOT2" --message "Second Pioneer entry — café 星 ✨"

"$PCLI" --network local --sequencer "$RPC" room list --room-program "$ROOM_PROGRAM"

# 14. Wait past cutoff and verify claims close EXACTLY by the rule (min_total=3, min_after_cutoff=2).
echo "=== STEP G: Close switch across cutoff (min_total=$MIN_TOTAL, min_after_cutoff=$MIN_AFTER_CUTOFF) ==="
while true; do
  CUR_MS=$("$PCLI" --network local --sequencer "$RPC" clock-now | awk '{print $4}')
  if [ "$CUR_MS" -ge "$CUTOFF_MS" ]; then
    echo "passed cutoff: now=$CUR_MS >= cutoff=$CUTOFF_MS"
    break
  fi
  REM_S=$(( (CUTOFF_MS - CUR_MS + 999) / 1000 ))
  echo "waiting for cutoff (${REM_S}s remaining)..."
  sleep 3
done

echo "--- After cutoff, room=(total=2, after_cutoff=0): claim STILL OPEN (priv3) ---"
"$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" --staging staging --buyer priv3 --private

"$CLI" --network local --sequencer "$RPC" prove \
  --holder priv3 --payer priv3 --onchain-actor actor3 --out "$E2E_DIR/proof3.json"
SLOT3=$(python3 -I -c "import json;print(json.load(open('$E2E_DIR/proof3.json'))['slot'])")
"$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor3 --slot "$SLOT3" --message "Entry #3 (first after cutoff)"

echo "--- After cutoff, room=(total=3 >= 3, after_cutoff=1 < 2): claim STILL OPEN (priv4) ---"
"$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" --staging staging --buyer priv4 --private

"$CLI" --network local --sequencer "$RPC" prove \
  --holder priv4 --payer priv4 --onchain-actor actor4 --out "$E2E_DIR/proof4.json"
SLOT4=$(python3 -I -c "import json;print(json.load(open('$E2E_DIR/proof4.json'))['slot'])")
"$PCLI" --network local --sequencer "$RPC" room enter \
  --room-program "$ROOM_PROGRAM" --gate "$GATE_PROGRAM" \
  --actor actor4 --slot "$SLOT4" --message "Entry #4 (second after cutoff -> closes mint)"

echo "--- After cutoff, room=(total=4 >= 3, after_cutoff=2 >= 2): claims MUST NOW BE CLOSED ---"
if "$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" --staging staging --buyer pub_buyer_extra --dry-run \
  2>&1 | tee "$E2E_DIR/logs/refuse-closed-public.log"; then
  echo "ERROR: public claim unexpectedly succeeded after close!" >&2
  exit 1
fi
grep -q "mint: closed" "$E2E_DIR/logs/refuse-closed-public.log"

if "$PCLI" --network local --sequencer "$RPC" mint claim \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" --staging staging --buyer priv_closed_test --private --dry-run \
  2>&1 | tee "$E2E_DIR/logs/refuse-closed-private.log"; then
  echo "ERROR: private claim unexpectedly succeeded after close!" >&2
  exit 1
fi
grep -q "mint: closed" "$E2E_DIR/logs/refuse-closed-private.log"

echo "=== FINAL ON-CHAIN STATE ==="
"$PCLI" --network local --sequencer "$RPC" room state --room-program "$ROOM_PROGRAM"
"$PCLI" --network local --sequencer "$RPC" room list --room-program "$ROOM_PROGRAM"
"$PCLI" --network local --sequencer "$RPC" mint state \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" --salt "$SALT" --staging staging
echo "=== E2E PASS ==="
