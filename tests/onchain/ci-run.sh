#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Prepare a fresh LEZ v0.4.1 standalone chain, fund a wallet from local-test genesis accounts,
# build/deploy Logos's reference NFT program (mutable) plus the gate (immutable), unsafe test
# gate, consumer, and T4 hostile program, and run tests T01-T15 with development receipts.
# Called by .github/workflows/e2e.yml (and runnable locally).
#
# Required env: SEQ_BIN LOCAL_JSON CLI RPC WORKSPACE E2E_DIR
# Plus REF_NFT_BIN (prebuilt reference NFT .bin) or REF_NFT_SRC (lez-programs checkout path).
# Optional: CARGO_RISCZERO (default: "cargo risczero"), PAYER_SECRET (published local-test key).
set -uo pipefail
for v in SEQ_BIN LOCAL_JSON CLI RPC WORKSPACE E2E_DIR; do
  [ -n "${!v:-}" ] || { echo "ci-run: $v is required" >&2; exit 2; }
done
PAYER_SECRET=${PAYER_SECRET:-10a26a9aec7d34b82364eeae45c5294dbb0a764b000b94eeb9b58511dc487c4d}
SUBMISSION=lp0001-gate/draft-ci-submission

G=$E2E_DIR/gate
W=$E2E_DIR/wallet
S=$E2E_DIR/scripts
B=$E2E_DIR/bin
mkdir -p "$G/run" "$W" "$S" "$B"
export GATE_NETWORK=local
export LEE_WALLET_HOME_DIR=$W
export LEE_WALLET_PASSWORD=""
export GATE_CONFIG=$G/gate-config.json
export GATE_CLI_SEQUENCER=$RPC
export RISC0_DEV_MODE=1
if [ "${RISC0_PROVER:-}" = local ]; then
  export RISC0_PROVER=local
  export RISC0_EXECUTOR=${RISC0_EXECUTOR:-local}
  unset RISC0_SERVER_PATH
elif [ -n "${RISC0_SERVER_PATH:-}" ]; then
  export RISC0_SERVER_PATH
  unset RISC0_PROVER RISC0_EXECUTOR
else
  unset RISC0_SERVER_PATH RISC0_PROVER RISC0_EXECUTOR
fi

die() { echo "ci-run: $*" >&2; exit 1; }
x() { "$@" > "$E2E_DIR/setup.log" 2>&1 || { tail -40 "$E2E_DIR/setup.log"; die "setup step failed: $*"; }; }
acct() { "$CLI" wallet account list 2>/dev/null | grep "\[$1\]" | awk '{print $2}' | sed 's|^Public/||; s|^Private/||' | head -1; }
hex_of() { python3 -I - "$1" <<'PY'
import sys
A='123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'
n=0
for c in sys.argv[1]: n=n*58+A.index(c)
print(n.to_bytes(32,'big').hex())
PY
}
# LEZ v0.4.1 unseen public accounts require their 66-hex initial key (`--to-initial-key`).
init_key_of() { "$CLI" wallet account get --keys --account-id "Public/$1" 2>/dev/null | grep -oE '[0-9a-fA-F]{66}' | head -1; }
# Compute exact segment count for wallet program-loader deploy from a RISC0 ProgramBinary (.bin).
bin_segments() { python3 -I - "$1" <<'PY'
import struct, sys
b = open(sys.argv[1], 'rb').read()
assert b[:4] == b'R0BF', f'{sys.argv[1]} is not a RISC0 ProgramBinary'
hlen = struct.unpack_from('<I', b, 8)[0]
ulen = struct.unpack_from('<I', b, 12 + hlen)[0]
print(max(1, (ulen + 98303) // 98304))
PY
}
# Find a deployable .bin produced by cargo risczero build (docker/ or release/).
guest_bin() { find "$1/target/riscv32im-risc0-zkvm-elf/docker" "$1/target/riscv32im-risc0-zkvm-elf/release" -maxdepth 1 -name '*.bin' 2>/dev/null | head -1; }
build_guest() { # dir  bin_name
  local dir=$1 name=$2 elf_name=${2%.bin} out
  local tdir="$E2E_DIR/guest-target/$elf_name"
  if [ -n "${PACKAGER:-}" ]; then
    # Native guest build with cargo +risc0 + risc0-packager (no Docker required).
    local us guest_flags
    us=$(printf '\037')
    guest_flags="-C${us}passes=lower-atomic${us}-C${us}link-arg=-Ttext=0x00200800${us}-C${us}link-arg=--fatal-warnings${us}-C${us}panic=abort${us}--cfg${us}getrandom_backend=\"custom\""
    x env CARGO_TARGET_DIR="$tdir" CARGO_ENCODED_RUSTFLAGS="$guest_flags" \
      cargo +risc0 build --release --target riscv32im-risc0-zkvm-elf --manifest-path "$dir/Cargo.toml"
    out="$tdir/riscv32im-risc0-zkvm-elf/release/$elf_name"
    [ -f "$out" ] || die "no ELF produced at $out"
    x "$PACKAGER" "$out" "$B/$name"
  else
    x env CARGO_TARGET_DIR="$dir/target" bash -c '
      if [ -n "${CARGO_RISCZERO:-}" ]; then
        exec "$CARGO_RISCZERO" risczero build --manifest-path "$1/Cargo.toml"
      else
        exec cargo risczero build --manifest-path "$1/Cargo.toml"
      fi
    ' _ "$dir"
    out=$(guest_bin "$dir")
    [ -n "$out" ] || die "no .bin produced by $dir (cargo risczero build)"
    cp "$out" "$B/$name"
  fi
}
deploy() { # bin_path [--immutable]
  local bin=$1 imm=${2:-}
  local segs hdr seg i
  segs=$(bin_segments "$bin") || die "deploy: invalid ProgramBinary $bin"
  hdr=$("$CLI" wallet account new public 2>/dev/null | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
  [ -n "$hdr" ] || die "deploy: failed to allocate header account"
  local seg_args=()
  for i in $(seq 1 "$segs"); do
    seg=$("$CLI" wallet account new public 2>/dev/null | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
    [ -n "$seg" ] || die "deploy: failed to allocate segment account $i"
    seg_args+=("$seg")
  done
  local cmd=("$CLI" wallet program-loader deploy --elf "$bin" --header "$hdr" --segments "${seg_args[@]}" --payer "Public/$(acct pay)")
  if [ "$imm" = "--immutable" ]; then
    cmd+=(--immutable)
  fi
  x "${cmd[@]}"
  echo "${hdr#Public/}"
}

# ---- a fresh chain home and a running standalone sequencer (127.0.0.1 only) ----
RPC_ADDR=$(python3 -I -c "import urllib.parse,sys;u=urllib.parse.urlparse(sys.argv[1]);print(f'{u.hostname}:{u.port}')" "$RPC")
SEQ_HOME=$E2E_DIR/seq
"$SEQ_BIN" setup "$SEQ_HOME" --config "$LOCAL_JSON" \
  --funding-public-key 0101010101010101010101010101010101010101010101010101010101010100 \
  --create-channel > "$E2E_DIR/sequencer-setup.log" 2>&1 || { cat "$E2E_DIR/sequencer-setup.log"; die "sequencer setup"; }
"$SEQ_BIN" start "$SEQ_HOME" --rpc-listen-address "$RPC_ADDR" --gossip-listen-addr 127.0.0.1:0 > "$E2E_DIR/sequencer.log" 2>&1 &
SEQ_PID=$!
trap 'kill $SEQ_PID 2>/dev/null || true' EXIT
ready=0
for _ in $(seq 1 120); do
  if curl -s -X POST "$RPC" -H content-type:application/json \
    -d '{"jsonrpc":"2.0","id":1,"method":"getLastBlockId","params":[]}' | grep -q '"result"'; then
    ready=1
    break
  fi
  sleep 1
done
[ "$ready" = 1 ] || { tail -40 "$E2E_DIR/sequencer.log"; die "sequencer did not become ready at $RPC"; }

# ---- a shadow tests dir whose env.sh has no build-host settings ----
cp "$WORKSPACE"/tests/onchain/T*.sh "$WORKSPACE"/tests/onchain/lib.sh "$S"/
cat > "$S/env.sh" <<EOS
# CI/local e2e env: a fresh local chain, development receipts.
G=$G
R=$WORKSPACE
CLI=$CLI
RPC=$RPC
export GATE_NETWORK=local
export GATE_CLI_SEQUENCER=\$RPC
export LEE_WALLET_HOME_DIR=$W
export LEE_WALLET_PASSWORD=""
export GATE_CONFIG=$GATE_CONFIG
export RISC0_DEV_MODE=1
unset LP0001_REAL_PROVING
EOS
if [ "${RISC0_PROVER:-}" = local ]; then
  cat >> "$S/env.sh" <<EOS
export RISC0_PROVER=local
export RISC0_EXECUTOR=${RISC0_EXECUTOR:-local}
unset RISC0_SERVER_PATH
EOS
elif [ -n "${RISC0_SERVER_PATH:-}" ]; then
  cat >> "$S/env.sh" <<EOS
export RISC0_SERVER_PATH=$RISC0_SERVER_PATH
unset RISC0_PROVER RISC0_EXECUTOR
EOS
else
  cat >> "$S/env.sh" <<EOS
unset RISC0_SERVER_PATH RISC0_PROVER RISC0_EXECUTOR
EOS
fi
echo 'mkdir -p "$G/run"' >> "$S/env.sh"

# ---- wallet: labels, funding from published genesis accounts (LEZ v0.4.1 flags) ----
for l in pay defn mstr actA actB atk; do [ -n "$(acct $l)" ] || x "$CLI" wallet account new public --label "$l"; done
for l in h1 h2 h3 h4 h5 h6 gas; do [ -n "$(acct $l)" ] || x "$CLI" wallet account new private --label "$l"; done
GEN_PUB=$("$CLI" wallet account import public --secret "$PAYER_SECRET" | grep -oE '[1-9A-HJ-NP-Za-km-z]{32,44}' | head -1)
PAY_INIT_KEY=$(init_key_of "$(acct pay)")
[ ${#PAY_INIT_KEY} = 66 ] || die "no 66-hex initial key for pay (got '$PAY_INIT_KEY')"
x "$CLI" wallet auth-transfer send --from "Public/$GEN_PUB" --to-initial-key "$PAY_INIT_KEY" --amount 4000000000
# Shield pay -> gas (self-paid out of the shielded credit); gas then pays sealed funding of h1..h6.
x "$CLI" wallet auth-transfer send --from pay --to "Private/$(acct gas)" --amount 400000000
for l in h1 h2 h3 h4 h5 h6; do
  AMT=200000000
  [ "$l" = h1 ] && AMT=400000000
  K=$("$CLI" wallet account show-keys --account-id "Private/$(acct $l)" 2>/dev/null)
  NPK=$(echo "$K" | sed -n 1p); VPK=$(echo "$K" | sed -n 2p)
  [ ${#NPK} = 64 ] || die "no npk for $l"
  x "$CLI" wallet --fee-payer "Private/$(acct gas)" auth-transfer send --from pay --to-npk "$NPK" --to-vpk "$VPK" --amount "$AMT"
  POS=$("$CLI" wallet pending list 2>/dev/null | grep -E "^Message [0-9]+: to $(acct $l) " | tail -1 | grep -oE '^Message [0-9]+' | grep -oE '[0-9]+')
  [ -n "$POS" ] || die "no pending credit for $l"
  x "$CLI" wallet pending receive --position "$POS"
done
for l in actA actB atk; do
  L_INIT_KEY=$(init_key_of "$(acct $l)")
  [ ${#L_INIT_KEY} = 66 ] || die "no 66-hex initial key for $l"
  x "$CLI" wallet auth-transfer send --from pay --to-initial-key "$L_INIT_KEY" --amount 50000000
done

# ---- programs: Logos reference NFT program (mutable, as on official testnet) must exist first ----
if [ -n "${REF_NFT_BIN:-}" ]; then
  cp "$REF_NFT_BIN" "$B/nft.bin"
elif [ -n "${REF_NFT_SRC:-}" ]; then
  build_guest "$REF_NFT_SRC/programs/nft/methods/guest" nft.bin
else
  die "set REF_NFT_BIN or REF_NFT_SRC to deploy Logos's reference NFT program on the local chain"
fi
NFT=$(deploy "$B/nft.bin")
[ -n "$NFT" ] || die "reference NFT deploy"
export GATE_NFT_PROGRAM="$NFT"
export LP0001_NFT_PROGRAM=$(hex_of "$NFT")
build_guest "$WORKSPACE/guests/gate" lp0001-gate.bin
GATE=$(deploy "$B/lp0001-gate.bin" --immutable)
GATE_IMAGE=$("$CLI" header --program "$GATE" | awk '/^image_id /{print $2}')
[ ${#GATE_IMAGE} = 64 ] || die "no gate_image_id for $GATE (got '$GATE_IMAGE')"
build_guest "$WORKSPACE/guests/gate-unsafe-test" lp0001-gate-unsafe-test.bin
TGATE=$(deploy "$B/lp0001-gate-unsafe-test.bin")

# ---- reference NFT collection: definition, initialized holdings, copies to h1/h3/h4/h6 ----
x "$CLI" nft new-definition --definition defn --master mstr --name "LP0001 CI" --supply 8 --payer pay
DEFN=$(acct defn)
for l in h1 h2 h3 h4 h5 h6; do
  x "$CLI" nft init-holding --definition "$DEFN" --from "$l" --payer "$l"
done
x "$CLI" nft init-holding --definition "$DEFN" --from atk --payer pay
for l in h1 h3 h4 h6; do
  x "$CLI" nft print --from mstr --to "$l" --payer "$l"
done
x "$CLI" nft pending

# LEZ v0.4.1: zone_id (`getZoneId`) and channel_id (`getChannelId`) are distinct!
ZONE=$("$CLI" zone-id | tail -1 | tr -d '[:space:]')
CHANNEL=$("$CLI" channel-id | tail -1 | tr -d '[:space:]')
SUB_HEX=$(python3 -I -c "import hashlib,sys;print(hashlib.sha256(sys.argv[1].encode()).hexdigest())" "$SUBMISSION")
export LP0001_GATE=$(hex_of "$GATE") LP0001_NFT_PROGRAM LP0001_COLLECTION=$(hex_of "$DEFN") \
       LP0001_SUBMISSION_ID="$SUB_HEX" LP0001_ZONE_ID="$ZONE"
build_guest "$WORKSPACE/guests/consumer" lp0001-consumer.bin
CONSUMER=$(deploy "$B/lp0001-consumer.bin")
export LP0001_T4_REAL_NFT="$LP0001_NFT_PROGRAM" \
       LP0001_T4_ATTACKER=$(hex_of "$(acct atk)") LP0001_T4_COLLECTION="$LP0001_COLLECTION"
build_guest "$WORKSPACE/tests-only/hostile-guest" lp0001-t4-hostile.bin
HOSTILE=$(deploy "$B/lp0001-t4-hostile.bin")

python3 -I - "$GATE_CONFIG" "$GATE" "$GATE_IMAGE" "$TGATE" "$CONSUMER" "$HOSTILE" "$ZONE" "$CHANNEL" "$DEFN" "$RPC" "$NFT" "$SUB_HEX" <<'PY'
import json, sys
cfg, gate, gate_image, tgate, consumer, hostile, zone, channel, defn, rpc, nft, sub = sys.argv[1:13]
json.dump({
  "sequencer": rpc, "gate": gate, "gate_image_id": gate_image, "unsafe_test_gate": tgate,
  "consumer": consumer, "t4_hostile": hostile, "zone_id": zone, "channel_id": channel,
  "collection": defn, "nft_program": nft, "submission_id": sub, "max_fee": "6000000",
}, open(cfg, "w"), indent=1)
PY

# ---- tests that dev mode can exercise, in dependency order ----
# Left out: T00 (unit tests, already in ci.yml), 90/91 and BENCH-* (real proving),
# and rc3/* (testnet, real proofs).
TESTS="T03-unauthorized-root T06-window T01-holder-proves T02-non-member T05-gas-payer
       T07-reprove T08-consumer T09-transfer-then-prove T10-agreement T11-linkability
       T12-immutable T13-collision T14-timestamps T15-nullifier-replay T04-hostile"
failed=0
for t in $TESTS; do
  echo "== $t =="
  bash "$S/$t.sh" || { echo "($t did not pass; continuing)"; failed=1; }
done
cat "$G/run/RESULTS.txt" 2>/dev/null || true
exit $failed
