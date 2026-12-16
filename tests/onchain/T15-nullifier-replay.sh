#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# T15 (after T1): same-transaction replay. Spec §2.8 point 1: the identical private
# Prove sent twice is refused because its nullifier is already in LEZ state. This is
# CHAIN-level: a native gate_program test has no nullifier set, so it cannot show it.
# Pass: resubmitting T01's exact transaction bytes is refused (either synchronously at
# sendTransaction, or dropped at block execution when sendTransaction is stateless as in
# LEZ v0.4.1 so it is never included in any later block), and the slot's fact is unchanged.
. "$(dirname "$0")/env.sh"; . "$(dirname "$0")/lib.sh" T15
T1=$G/run/T01
HASH=$(grep -oE "^submitted [0-9a-f]{64}" $T1/prove.out | tail -1 | cut -d' ' -f2)
[ -n "$HASH" ] || { VERDICT=FAIL; note "no Prove tx hash in T01"; finish_test; exit 1; }
SLOT=$(python3 -I -c "import json;print(json.load(open('$T1/proof.json'))['slot'])")
BEFORE=$($CLI read-slot --slot "$SLOT" 2>/dev/null | grep '^state' || true)
BEFORE_BLK=$(curl -s -X POST "$RPC" -H content-type:application/json \
  -d '{"jsonrpc":"2.0","id":1,"method":"getLastBlockId","params":[]}' \
  | python3 -I -c "import sys,json; print(json.load(sys.stdin)['result'])")

# getTransaction returns [raw_base64, block_id]; sendTransaction submits the identical transaction.
TX_JSON=$(curl -s -X POST "$RPC" -H content-type:application/json \
  -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getTransaction\",\"params\":[\"$HASH\"]}")
RAW=$(printf '%s' "$TX_JSON" | python3 -I -c "import sys,json; print(json.load(sys.stdin)['result'][0])")
ORIG_BLK=$(printf '%s' "$TX_JSON" | python3 -I -c "import sys,json; print(json.load(sys.stdin)['result'][1])")

run replay curl -s -X POST "$RPC" -H content-type:application/json \
  -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"sendTransaction\",\"params\":[\"$RAW\"]}"
RESP=$(tail -n 1 "$O/replay.out")
note "replay response: $(printf '%s' "$RESP" | head -c 300)"

if printf '%s' "$RESP" | grep -q '"error"\|Nullifier already seen\|invalid transaction'; then
  note "chain refused the repeated transaction at RPC"
else
  # LEZ v0.4.1 sendTransaction runs only stateless checks and enqueues to the mempool;
  # check_nullifiers_are_valid rejects the replay during block building. Wait 2 blocks and
  # confirm it is never included again and the original block + slot state are untouched.
  TARGET_BLK=$((BEFORE_BLK + 2))
  for _ in $(seq 1 60); do
    CUR_BLK=$(curl -s -X POST "$RPC" -H content-type:application/json \
      -d '{"jsonrpc":"2.0","id":1,"method":"getLastBlockId","params":[]}' \
      | python3 -I -c "import sys,json; print(json.load(sys.stdin)['result'])")
    [ "$CUR_BLK" -ge "$TARGET_BLK" ] && break
    sleep 2
  done
  NOW_ORIG_BLK=$(curl -s -X POST "$RPC" -H content-type:application/json \
    -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getTransaction\",\"params\":[\"$HASH\"]}" \
    | python3 -I -c "import sys,json; print(json.load(sys.stdin)['result'][1])")
  if [ "$CUR_BLK" -lt "$TARGET_BLK" ]; then
    VERDICT=FAIL; note "blocks did not advance past $BEFORE_BLK (at $CUR_BLK)"
  elif [ "$NOW_ORIG_BLK" != "$ORIG_BLK" ]; then
    VERDICT=FAIL; note "replayed tx block changed ($ORIG_BLK -> $NOW_ORIG_BLK)"
  else
    note "dropped at block execution across blocks $((BEFORE_BLK + 1))..$CUR_BLK (original block remains $ORIG_BLK)"
  fi
fi
AFTER=$($CLI read-slot --slot "$SLOT" 2>/dev/null | grep '^state' || true)
[ "$BEFORE" = "$AFTER" ] || { VERDICT=FAIL; note "the slot fact changed during a replay"; }
finish_test
