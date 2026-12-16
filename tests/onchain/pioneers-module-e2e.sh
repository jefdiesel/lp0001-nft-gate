#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Headless local-chain e2e THROUGH THE `logos_pioneers_core` MODULE API (dev mode).
#
# Uses ONLY fresh local test wallets under `e2e-run/mod-e2e/`, a local stand-in faucet
# (`tests/onchain/local_faucet.py`), and a fresh local standalone LEZ v0.4.1 sequencer
# on free loopback ports. Stops both the faucet and the sequencer cleanly on exit.
set -euo pipefail

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
E2E_DIR=${PIONEERS_MOD_E2E_DIR:-"$REPO_ROOT/e2e-run/mod-e2e"}
BIN_DIR=${LEZ_E2E_BIN_DIR:-"$HOME/logos-build/lp0001/e2e/bin"}
SEQ_BIN=${SEQ_BIN:-"$BIN_DIR/sequencer_service"}
PACKAGER=${PACKAGER:-"$BIN_DIR/risc0-packager"}
REF_NFT_BIN=${REF_NFT_BIN:-"$BIN_DIR/nft.bin"}

CLI=${GATE_CLI_BIN:-"$REPO_ROOT/client/target/debug/gate-cli"}
PCLI=${PIONEERS_CLI_BIN:-"$REPO_ROOT/client/target/debug/pioneers-cli"}

for f in "$SEQ_BIN" "$PACKAGER" "$REF_NFT_BIN" "$CLI" "$PCLI"; do
  [ -f "$f" ] || { echo "missing required binary: $f" >&2; exit 2; }
done

pick_port() {
  local start=$1
  python3 -I - "$start" <<'PY'
import socket, sys
start = int(sys.argv[1])
for p in range(start, start + 70):
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        if s.connect_ex(("127.0.0.1", p)) != 0:
            print(p)
            raise SystemExit(0)
raise SystemExit("no free loopback port")
PY
}

SEQ_PORT=$(pick_port 3340)
FAUCET_PORT=$(pick_port 13040)
RPC="http://127.0.0.1:$SEQ_PORT"
FAUCET_URL="http://127.0.0.1:$FAUCET_PORT/faucet/pioneers"
SUBMISSION_ID="a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa"
SALT="1111111111111111111111111111111111111111111111111111111111111111"
OPEN_PERIOD_MS=3600000

echo "=== Logos Pioneers Module-API Local-Chain E2E (seq=$SEQ_PORT, faucet=$FAUCET_PORT) ==="

rm -rf "$E2E_DIR/seq" "$E2E_DIR/faucet-wallet" "$E2E_DIR/out" "$E2E_DIR/logs" "$E2E_DIR/mod-wallet-1" "$E2E_DIR/mod-wallet-2"
mkdir -p "$E2E_DIR/seq" "$E2E_DIR/faucet-wallet" "$E2E_DIR/out" "$E2E_DIR/logs" "$REPO_ROOT/e2e-run/guest-target"

export GATE_NETWORK=local
export GATE_CLI_SEQUENCER="$RPC"
export LEE_WALLET_HOME_DIR="$E2E_DIR/faucet-wallet"
export LEE_WALLET_PASSWORD=""
export GATE_CLI_WAIT_MS=180000
export RISC0_DEV_MODE=1
export RAYON_NUM_THREADS=4
unset RISC0_PROVER RISC0_EXECUTOR RISC0_SERVER_PATH || true

SEQ_PID=""
FAUCET_PID=""
cleanup() {
  if [ -n "$FAUCET_PID" ]; then
    echo "--- stopping local faucet (pid=$FAUCET_PID) ---"
    kill "$FAUCET_PID" 2>/dev/null || true
    wait "$FAUCET_PID" 2>/dev/null || true
  fi
  if [ -n "$SEQ_PID" ]; then
    echo "--- stopping local sequencer (pid=$SEQ_PID) ---"
    kill "$SEQ_PID" 2>/dev/null || true
    wait "$SEQ_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

hex_of() { python3 -I "$REPO_ROOT/tools/b58.py" hex "$1"; }

bin_segments() {
  python3 -I - "$1" <<'PY'
import struct, sys
b = open(sys.argv[1], 'rb').read()
hlen = struct.unpack_from('<I', b, 8)[0]
ulen = struct.unpack_from('<I', b, 12 + hlen)[0]
print(max(1, (ulen + 98303) // 98304))
PY
}

build_guest() {
  local dir=$1 bin=$2 out=$3
  local tdir="$REPO_ROOT/e2e-run/guest-target/$out"
  local us guest_flags elf
  us=$(printf '\037')
  guest_flags="-C${us}passes=lower-atomic${us}-C${us}link-arg=-Ttext=0x00200800${us}-C${us}link-arg=--fatal-warnings${us}-C${us}panic=abort${us}--cfg${us}getrandom_backend=\"custom\""
  nice -n 10 env CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR="$tdir" CARGO_ENCODED_RUSTFLAGS="$guest_flags" \
    cargo +risc0 build --release --target riscv32im-risc0-zkvm-elf --manifest-path "$REPO_ROOT/$dir/Cargo.toml" -j 4
  elf="$tdir/riscv32im-risc0-zkvm-elf/release/$bin"
  "$PACKAGER" "$elf" "$E2E_DIR/out/$out.bin"
}

new_pub() {
  local lbl=$1
  local out id key
  out=$("$CLI" --network local --sequencer "$RPC" wallet account new public --label "$lbl")
  id=$(echo "$out" | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1 | sed 's|^Public/||')
  key=$(echo "$out" | awk '/With initial key/{print $4}' | tail -1)
  echo "$lbl $key" >> "$E2E_DIR/pub_keys.txt"
  echo "$id"
}

deploy_bin() {
  local bin=$1 extra=${2:-}
  local segs hdr seg_args=() s
  segs=$(bin_segments "$bin")
  hdr=$("$CLI" --network local --sequencer "$RPC" wallet account new public \
    | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
  for _ in $(seq 1 "$segs"); do
    s=$("$CLI" --network local --sequencer "$RPC" wallet account new public \
      | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
    seg_args+=("$s")
  done
  "$CLI" --network local --sequencer "$RPC" wallet program-loader deploy \
    --elf "$bin" --header "$hdr" --segments "${seg_args[@]}" --payer pay $extra \
    > "$E2E_DIR/logs/deploy-$(basename "$bin").log" 2>&1
  echo "${hdr#Public/}"
}

# 1. Create fresh genesis operator/faucet wallet under e2e-run/mod-e2e/faucet-wallet
: > "$E2E_DIR/pub_keys.txt"
PAY_ID=$(new_pub pay)
STAGING_ID=$(new_pub staging)
TREASURY_ID=$(new_pub treasury)
echo "operator accounts: pay=$PAY_ID staging=$STAGING_ID treasury=$TREASURY_ID"

GENESIS_JSON="$E2E_DIR/genesis.json"
python3 -I - "$GENESIS_JSON" "$E2E_DIR/pub_keys.txt" <<'PY'
import json, sys
out, keys_path = sys.argv[1:3]
actions = []
with open(keys_path) as f:
    for line in f:
        lbl, key = line.strip().split()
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
        "channel_id": "0202020202020202020202020202020202020202020202020202020202020202",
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
    "gossip": {"listen_addr": "/ip4/0.0.0.0/udp/0/quic-v1", "bootstrap_peers": []}
}
with open(out, "w") as f:
    json.dump(cfg, f, indent=2)
PY

# 2. Start fresh local standalone sequencer
"$SEQ_BIN" setup "$E2E_DIR/seq" --config "$GENESIS_JSON" \
  --funding-public-key 0101010101010101010101010101010101010101010101010101010101010100 \
  --create-channel > "$E2E_DIR/logs/seq-setup.log" 2>&1
env -u RISC0_PROVER -u RISC0_EXECUTOR RISC0_DEV_MODE=1 \
  "$SEQ_BIN" start "$E2E_DIR/seq" --rpc-listen-address "127.0.0.1:$SEQ_PORT" --gossip-listen-addr 127.0.0.1:0 \
  > "$E2E_DIR/logs/sequencer.log" 2>&1 &
SEQ_PID=$!

for _ in $(seq 1 30); do
  if "$PCLI" --network local --sequencer "$RPC" clock-now >/dev/null 2>&1; then break; fi
  sleep 1
done

ZONE_ID=$("$CLI" --network local --sequencer "$RPC" zone-id)
CHANNEL_ID=$("$CLI" --network local --sequencer "$RPC" channel-id)
echo "zone_id=$ZONE_ID channel_id=$CHANNEL_ID"

# 3. Deploy NFT, Gate, Mint, Room + init Room and Mint (price=0)
NFT_PROGRAM=$(deploy_bin "$REF_NFT_BIN")
NFT_HEX=$(hex_of "$NFT_PROGRAM")

export LP0001_NFT_PROGRAM="$NFT_HEX"
build_guest guests/gate lp0001-gate lp0001-gate
GATE_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-gate.bin" --immutable)
GATE_HEX=$(hex_of "$GATE_PROGRAM")
GATE_IMAGE_ID=$("$CLI" --network local --sequencer "$RPC" header --program "$GATE_PROGRAM" | grep -oE '[0-9a-f]{64}' | head -1)

build_guest programs/mint/guest lp0001-mint lp0001-mint
MINT_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-mint.bin" --immutable)

COLLECTION_ID=$("$PCLI" --network local --sequencer "$RPC" mint pdas \
  --mint-program "$MINT_PROGRAM" --salt "$SALT" --staging "$STAGING_ID" \
  | awk '/^definition_pda/{print $2}')
COLLECTION_HEX=$(hex_of "$COLLECTION_ID")

NOW_MS=$("$PCLI" --network local --sequencer "$RPC" clock-now | awk '{print $4}')
LP0001_GATE="$GATE_HEX" \
LP0001_GATE_IMAGE_ID="$GATE_IMAGE_ID" \
LP0001_NFT_PROGRAM="$NFT_HEX" \
LP0001_COLLECTION="$COLLECTION_HEX" \
LP0001_SUBMISSION_ID="$SUBMISSION_ID" \
LP0001_ZONE_ID="$ZONE_ID" \
PIONEERS_OPENING_TIME_MS="$NOW_MS" \
PIONEERS_OPEN_PERIOD_MS="$OPEN_PERIOD_MS" \
  build_guest programs/room/guest lp0001-room lp0001-room
ROOM_PROGRAM=$(deploy_bin "$E2E_DIR/out/lp0001-room.bin" --immutable)
ROOM_STATE=$("$PCLI" --network local --sequencer "$RPC" room pdas --room-program "$ROOM_PROGRAM" | awk '/^room_state_pda/{print $2}')

"$PCLI" --network local --sequencer "$RPC" room init --room-program "$ROOM_PROGRAM" --caller pay > "$E2E_DIR/logs/room-init.log" 2>&1
"$PCLI" --network local --sequencer "$RPC" mint init \
  --mint-program "$MINT_PROGRAM" --nft-program "$NFT_PROGRAM" --room-program "$ROOM_PROGRAM" \
  --staging "$STAGING_ID" --treasury "$TREASURY_ID" --salt "$SALT" \
  --name "Logos Pioneers" --supply 20 --price 0 --payer pay > "$E2E_DIR/logs/mint-init.log" 2>&1

echo "Deployed: nft=$NFT_PROGRAM gate=$GATE_PROGRAM mint=$MINT_PROGRAM room=$ROOM_PROGRAM collection=$COLLECTION_ID"

# 4. Start local stand-in faucet (/faucet/pioneers, 25M drip)
FAUCET_PORT="$FAUCET_PORT" \
FAUCET_GATE_CLI="$CLI" \
FAUCET_WALLET_DIR="$E2E_DIR/faucet-wallet" \
FAUCET_RPC="$RPC" \
FAUCET_FROM="pay" \
FAUCET_DRIP="25000000" \
  python3 -I "$REPO_ROOT/tests/onchain/local_faucet.py" > "$E2E_DIR/logs/faucet.log" 2>&1 &
FAUCET_PID=$!

for _ in $(seq 1 20); do
  if python3 -I -c "import urllib.request; print(urllib.request.urlopen('$FAUCET_URL').read().decode())" 2>/dev/null; then
    break
  fi
  sleep 0.5
done

# 5. Write local module NetworkConfig JSON and run `module_e2e` THROUGH THE MODULE API!
MOD_CFG="$E2E_DIR/module-config.json"
cat > "$MOD_CFG" <<EOF
{
  "network_id": "local",
  "network_label": "Local LEZ v0.4.1",
  "rpc": "$RPC",
  "zone_id": "$ZONE_ID",
  "channel": "$CHANNEL_ID",
  "nft_program": "$NFT_PROGRAM",
  "gate": "$GATE_PROGRAM",
  "gate_image_id": "$GATE_IMAGE_ID",
  "mint_program": "$MINT_PROGRAM",
  "mint_salt": "$SALT",
  "mint_staging": "$STAGING_ID",
  "mint_config": "",
  "room_program": "$ROOM_PROGRAM",
  "room_state": "$ROOM_STATE",
  "collection": "$COLLECTION_ID",
  "submission_id": "$SUBMISSION_ID",
  "art_cid": "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw",
  "faucet_url": "$FAUCET_URL",
  "cli_network": "local"
}
EOF

nice -n 10 cargo run --manifest-path "$REPO_ROOT/miniapp/basecamp/core/rust-lib/core/Cargo.toml" \
  --example module_e2e -j 4 -- "$MOD_CFG" "$PCLI" "$E2E_DIR"
