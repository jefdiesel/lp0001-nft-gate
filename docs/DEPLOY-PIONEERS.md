# Deploying Logos Pioneers (Rules v3)

Production deploy runbook for the Logos Pioneers Mint program, Collection, and Room program (v3, with optional unique usernames) on LEZ v0.4.1.

## Rules Summary (v3)

- **Supply**: **11,111** claimable Logos Pioneers NFTs (`--supply 11112`; the reference NFT program's master keeps 1 unit). Claims stay open until the supply runs out (no time rule, no room dependency on Mint).
- **Room**: One room capped at **1,111** entries (`PIONEERS_ROOM_CAP=1111`, default). Entry `#1,112` is refused (`"room: full"`). Entries `#1`–`#111` are **the first line** (`PIONEERS_FIRST_LINE=111`, default).
- **Usernames**: Optional unique username per entry (`""` = none), enforced on chain via `username_marker_pda(room_program, username)` (`sha256("lp-pioneers/username/v1" || username)`). Validated with exact LNS label rules (1–32 bytes of `a-z`, `0-9`, `-`; no leading/trailing `-`; no `--`; lowercase only on chain). Refusals: `"room: bad username"` and `"room: username taken"`.
- **Notes**: Optional UTF-8 note of `0..=140` bytes (empty allowed, no Unicode control characters).
- **Deploy order**: **mint → collection (`mint pdas`) → room → `room init` → `mint init`**. No opening time is required.

---

## Prerequisites & Placeholders

Fill in the placeholders before running:

- `<SALT>`: 64-hex salt for this collection (e.g. `openssl rand -hex 32`)
- `<STAGING>`: base58 account ID (or wallet label) of a fresh public staging account with empty NFT state
- `<TREASURY>`: base58 account ID (or wallet label) of the treasury account (recorded even when `PRICE=0`)
- `<PAYER>`: base58 public fee payer (or wallet label)
- `<PACKAGER>`: path to `risc0-packager` binary

Official LEZ v0.4.1 testnet constants (from `networks/lez-testnet.json`):

```bash
export GATE_NETWORK=lez-testnet
export NFT_PROGRAM=DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w
export GATE_PROGRAM=2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je
export GATE_IMAGE_ID=614b3d674c522c3034666e99a789c655531570334f9ce3d25f6941032cc63c1d
export ZONE_ID=52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb
export SUBMISSION_ID=a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa
export ART_URI="cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw"

export SALT="<64-hex-salt>"
export STAGING="<staging-account-id-or-label>"
export TREASURY="<treasury-account-id-or-label>"
export PAYER="<payer-account-id-or-label>"
export PRICE=0
export SUPPLY=11112   # 11,111 claimable copies + 1 master unit
export PACKAGER="<path-to-risc0-packager>"

export NFT_HEX=$(python3 -I tools/b58.py hex "$NFT_PROGRAM")
export GATE_HEX=$(python3 -I tools/b58.py hex "$GATE_PROGRAM")
US=$(printf '\037')
export GUEST_FLAGS="-C${US}passes=lower-atomic${US}-C${US}link-arg=-Ttext=0x00200800${US}-C${US}link-arg=--fatal-warnings${US}-C${US}panic=abort${US}--cfg${US}getrandom_backend=\"custom\""
```

---

## Mint v6 (random copies), deployed 2027-01-01

Which piece a claim gets is drawn after the claim, by readers, from its block and a drand round. Allowlist, limit per
wallet and price are options fixed at `Init`, each off by default. Format: `programs/mint/V6.md`.

| What | Value (official LEZ v0.4.1 testnet) |
|---|---|
| Program | `Go15JrG42mH6MdKfA82b27XD7sAdCRHF8GzbsKAoa6oL` (immutable) |
| ImageID | `38bb628ef969625498aad95ca44deac8a56539afbeeeb98dc9c090b50a3c695e` |
| Packaged binary sha256 | `b88ed4ecbbf8653cf3ad1fd1377615d6c9a29c963deaf8d8743190fb7350e7a9` |
| Built from | commit `267b1061c79e60d9462681cdffeaf4920ab6c531` (private tree) |

- Gas: 428,000 for any claim, 306,000 for a free, open one.
- Test collection "Random test" (7 copies, all claimed, an 8th refused): config
  `B5opkC4eJnTuZdXRFXvWUaHNvWVgWLrJM9eR3P5MAc6u`, rows 6, 1, 2, 3, 4, 5, 0 for claims 1 to 7.
- The path of the build folder ends up in the binary, so another folder gives another sha256.

## Step 1 — Build and deploy the Mint program (`--immutable`)

The Mint program pins only `LP0001_NFT_PROGRAM` (no clock or room dependency).

```bash
mkdir -p out
LP0001_NFT_PROGRAM="$NFT_HEX" \
CARGO_ENCODED_RUSTFLAGS="$GUEST_FLAGS" \
  nice -n 10 cargo +risc0 build --release --target riscv32im-risc0-zkvm-elf \
    --manifest-path programs/mint/guest/Cargo.toml -j 4
"$PACKAGER" programs/mint/guest/target/riscv32im-risc0-zkvm-elf/release/lp0001-mint out/lp0001-mint.bin

# Check segment count (typically 3) and allocate header + segment accounts:
MINT_HDR=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
MINT_S1=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
MINT_S2=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
MINT_S3=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
gate-cli wallet program-loader deploy --elf out/lp0001-mint.bin \
  --header "$MINT_HDR" --segments "$MINT_S1" "$MINT_S2" "$MINT_S3" \
  --payer "$PAYER" --immutable

export MINT_PROGRAM="${MINT_HDR#Public/}"
gate-cli header --program "$MINT_PROGRAM"
```

---

## Step 2 — Derive the Collection (`definition_pda`)

The collection ID is deterministically derived from `(MINT_PROGRAM, SALT, STAGING)` (initializer-bound, front-run immune):

```bash
pioneers-cli mint pdas \
  --mint-program "$MINT_PROGRAM" \
  --salt "$SALT" \
  --staging "$STAGING"

# Set COLLECTION_ID to the printed `definition_pda` base58 address:
export COLLECTION_ID="<definition_pda-from-above>"
export COLLECTION_HEX=$(python3 -I tools/b58.py hex "$COLLECTION_ID")
```

---

## Step 3 — Build and deploy the Room program (`--immutable`)

The Room program pins the gate, gate image ID, NFT program, collection ID, submission ID, and zone ID. `PIONEERS_ROOM_CAP` defaults to `1111` and `PIONEERS_FIRST_LINE` defaults to `111`. No opening time is required.

```bash
LP0001_GATE="$GATE_HEX" \
LP0001_GATE_IMAGE_ID="$GATE_IMAGE_ID" \
LP0001_NFT_PROGRAM="$NFT_HEX" \
LP0001_COLLECTION="$COLLECTION_HEX" \
LP0001_SUBMISSION_ID="$SUBMISSION_ID" \
LP0001_ZONE_ID="$ZONE_ID" \
CARGO_ENCODED_RUSTFLAGS="$GUEST_FLAGS" \
  nice -n 10 cargo +risc0 build --release --target riscv32im-risc0-zkvm-elf \
    --manifest-path programs/room/guest/Cargo.toml -j 4
"$PACKAGER" programs/room/guest/target/riscv32im-risc0-zkvm-elf/release/lp0001-room out/lp0001-room.bin

# Allocate header + segment accounts and deploy immutable:
ROOM_HDR=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
ROOM_S1=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
ROOM_S2=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
ROOM_S3=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
gate-cli wallet program-loader deploy --elf out/lp0001-room.bin \
  --header "$ROOM_HDR" --segments "$ROOM_S1" "$ROOM_S2" "$ROOM_S3" \
  --payer "$PAYER" --immutable

export ROOM_PROGRAM="${ROOM_HDR#Public/}"
gate-cli header --program "$ROOM_PROGRAM"
```

---

## Step 4 — Initialize the Room (`room init`)

Admits the singleton `room_state_pda` with `total = 0`, `cap = 1111`, `first_line = 111`, and all pinned constants:

```bash
pioneers-cli room init \
  --room-program "$ROOM_PROGRAM" \
  --caller "$PAYER" \
  --payer "$PAYER"

pioneers-cli room state --room-program "$ROOM_PROGRAM"
```

Verify output shows `total: 0`, `cap: 1111`, `first_line: 111`, and the expected `collection` / `gate` / `zone_id`. Record `room_state_pda`.

---

## Step 5 — Initialize the Mint Collection (`mint init`)

Runs the 1-transaction staging custody transfer (`NewDefinition` → `InitializeHolding(master_pda)` → `Transfer(staging → master_pda)`) with `--supply 11112` (11,111 claimable copies; master retains 1) and `--price 0`:

```bash
pioneers-cli mint init \
  --mint-program "$MINT_PROGRAM" \
  --nft-program "$NFT_PROGRAM" \
  --staging "$STAGING" \
  --treasury "$TREASURY" \
  --salt "$SALT" \
  --name "Logos Pioneers" \
  --supply "$SUPPLY" \
  --price "$PRICE" \
  --uri "$ART_URI" \
  --payer "$PAYER"

# Verify on-chain config, NFT definition (ChunkTech CID), and program-owned master PDA:
pioneers-cli mint state \
  --mint-program "$MINT_PROGRAM" \
  --nft-program "$NFT_PROGRAM" \
  --salt "$SALT" \
  --staging "$STAGING"
```

---

## Step 6 — Record Deployed IDs in the App & Module

Update the testnet04 deployment slots in:

1. `miniapp/basecamp/qml/networks.mjs` (`PIONEERS_TESTNET04`: `mintProgram`, `mintSalt`, `mintStaging`, `roomProgram`, `roomState`, `collection`)
2. `miniapp/basecamp/core/rust-lib/core/src/config.rs` (`NetworkConfig::default()`: matching IDs plus `helper_url` / `helper_sha256` / `prover_url` / `prover_sha256`)

Note: `faucetUrl` is already set to `https://lez.itsremi.app/faucet/pioneers` and `lns_registry` is already set to `7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U`.

---

## Room-only redeploy against the existing mint

When the Mint program, Collection, and Gate are already deployed and immutable, and nobody has entered the room yet, redeploy **only** the Room program (v3) against the existing collection:

```bash
export GATE_NETWORK=lez-testnet
export NFT_PROGRAM=DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w
export GATE_PROGRAM=2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je
export GATE_IMAGE_ID=614b3d674c522c3034666e99a789c655531570334f9ce3d25f6941032cc63c1d
export ZONE_ID=52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb
export SUBMISSION_ID=a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa

# Existing deployed Collection ID (mint ExAMVE3L… and gate 2fKQb6UL… stay untouched):
export COLLECTION_ID=BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb

export PAYER="<payer-account-id-or-label>"
export PACKAGER="<path-to-risc0-packager>"

export NFT_HEX=$(python3 -I tools/b58.py hex "$NFT_PROGRAM")
export GATE_HEX=$(python3 -I tools/b58.py hex "$GATE_PROGRAM")
export COLLECTION_HEX=$(python3 -I tools/b58.py hex "$COLLECTION_ID")
US=$(printf '\037')
export GUEST_FLAGS="-C${US}passes=lower-atomic${US}-C${US}link-arg=-Ttext=0x00200800${US}-C${US}link-arg=--fatal-warnings${US}-C${US}panic=abort${US}--cfg${US}getrandom_backend=\"custom\""

# 1. Build Room v3 with the exact same cap (1,111) and first line (111):
mkdir -p out
LP0001_GATE="$GATE_HEX" \
LP0001_GATE_IMAGE_ID="$GATE_IMAGE_ID" \
LP0001_NFT_PROGRAM="$NFT_HEX" \
LP0001_COLLECTION="$COLLECTION_HEX" \
LP0001_SUBMISSION_ID="$SUBMISSION_ID" \
LP0001_ZONE_ID="$ZONE_ID" \
PIONEERS_ROOM_CAP=1111 \
PIONEERS_FIRST_LINE=111 \
CARGO_ENCODED_RUSTFLAGS="$GUEST_FLAGS" \
  nice -n 10 cargo +risc0 build --release --target riscv32im-risc0-zkvm-elf \
    --manifest-path programs/room/guest/Cargo.toml -j 4
"$PACKAGER" programs/room/guest/target/riscv32im-risc0-zkvm-elf/release/lp0001-room out/lp0001-room-v3.bin

# 2. Allocate fresh header + segment accounts and deploy --immutable:
ROOM_HDR=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
ROOM_S1=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
ROOM_S2=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
ROOM_S3=$(gate-cli wallet account new public | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | tail -1)
gate-cli wallet program-loader deploy --elf out/lp0001-room-v3.bin \
  --header "$ROOM_HDR" --segments "$ROOM_S1" "$ROOM_S2" "$ROOM_S3" \
  --payer "$PAYER" --immutable

export ROOM_PROGRAM="${ROOM_HDR#Public/}"
gate-cli header --program "$ROOM_PROGRAM"

# 3. Initialize the new Room state PDA:
pioneers-cli room init \
  --room-program "$ROOM_PROGRAM" \
  --caller "$PAYER" \
  --payer "$PAYER"

# 4. Verify cap=1111, first_line=111, version=2, and pinned collection/gate/zone:
pioneers-cli room state --room-program "$ROOM_PROGRAM"

# 5. Print the new room_state_pda (and sample username_marker PDA):
pioneers-cli room pdas --room-program "$ROOM_PROGRAM" --number 1 --username alice
```

Then update **only** `roomProgram` / `roomState` (in `miniapp/basecamp/qml/networks.mjs`) and `room_program` / `room_state` (in `miniapp/basecamp/core/rust-lib/core/src/config.rs`); leave `mintProgram`, `mintSalt`, `mintStaging`, `mintConfig`, `collection`, `gate`, and `nftProgram` unchanged.

## Mint v3 (a collection may name a minter), deployed 2026-12-24

A separate immutable program next to mint v1 (`ExAMVE3L…`) and mint v2 (`23eARzbK…`), which are
unchanged. Source: `programs/mint/src/mint_v3.rs`, guest bin `lp0001-mint-v3`, types
`MintMessageV3` / `MintStateV3` / `MintInternalV3` in `programs/mint/core`.

| What | Value (official LEZ v0.4.1 testnet) |
|---|---|
| Program | `7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx` (immutable) |
| ImageID | `f084057fdee273cdd4934f6d3622b55327106ffb139d979a727f9ce23efcd031` |
| Packaged binary sha256 | `40b5a0383817104af488781b006a19c2dbb1a7ee641b1f3c1cfbe7ec8c19d022` |
| Built from | commit `a45b1f17777225795fac212efb344de356724b0c` (clean tree), `LP0001_NFT_PROGRAM` = `DCRRy1…mw6w` |

- `Init` = v2's fields, then `minter: Option<AccountId>`, then `description: String` (at most 280
  bytes). `Claim { payer, to }` has v2's bytes.
- Config state: the v1 layout with version byte **3**, then `minter` (borsh `Option<AccountId>`),
  then `description` (borsh string). v1/v2 decoders refuse it; `MintStateV3::decode_any` reads
  all versions.
- With `minter = Some(m)` a claim is refused unless `payer == m` and the transaction declares
  `m`'s native balance as a signer and `m` signs (`app collection-claim` does this). Copies are
  numbered in claim order by the same `copy_pda(config, holding)` records as v2.
- Deployed by the deployer's own copy of the v2 deploy script, with its own state, work and bin
  folders; the ids above are the ones it recorded.

### First v3 collection: Gauntlet Run Finishers (2026-12-24)

| What | Value |
|---|---|
| Config | `5rgtCwddmHHBQUGVx4urwegDGtBundP7Qca8y99LHHSX` |
| Definition (collection id) | `8txFF6wdRoe529AWqUGbH6Z2cF3xeTJ2pNZ8SuUALeGz` |
| Master | `5TYMrexM9QrjyMQ66bQZ8qBLB8J3z49BmyTK1g3jrtRY` |
| Minter = treasury | referee `2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD` (its wallet is kept in the referee's wallet folder, on the referee's machine) |
| Price / supply | 0 / 100,000 copies (printable supply 100,001) |
| Picture | `cid://zz3MgqSM55CSwxPKiY3hPB534ZP2cnf5SNqKVtssaFuzPyNJiVv9p` (ChunkTech v2, 960x720 PNG, last frame of the void-ascent video) |
| Init tx | `f157dcce3d2c28eb4e83fabbb4e889d84ee104dec3b61cf0daffafe81aab5088` (block 28527) |
| Copy #1 | `370bf858f7c77e89e1ca8378e0ba6635dd959d76ebc6371353d3b07ccca055f5` (block 28530): the referee claimed to test holding `HpqdWyzk…xyej`; copy record `Hu7PTkRe…t9fp` holds number 1 |
| Refused self-claim | `901e194275d35c6ba9bbc9d153a687f0b7686bad98dcbd10ba02b5e7d3776e87` (block 28536, receipt `success: false`): "mint: only this collection's minter may claim" |

Known limits:
- A refused claim panics, and a panic is charged the transaction's whole gas limit. With the
  wallet's default gas limit (10,000,000) the reserve is about 80M, so the refused test claim ran
  with the test wallet's `gas_limit` lowered to 300,000 for that one run (a full claim uses about
  73k gas). Normal claims are not affected: they are measured.
- On the referee's machine, referee commands need `RISC0_SERVER_PATH` set to an r0vm 3.1.0; the
  older r0vm 3.0.5 also on that machine won't do.

## Mint v4 (the minter writes a note on each copy), deployed 2026-12-25

Mint v3 plus a note: the minter may write up to 1,024 bytes on each copy it prints, kept in that
copy's record. A separate immutable program; mint v1, v2 and v3 are unchanged. Source:
`programs/mint/src/mint_v4.rs` (in this repo since Logos Pioneers 0.8.1), guest bin
`lp0001-mint-v4`.

| What | Value (official LEZ v0.4.1 testnet) |
|---|---|
| Program | `2FrbT6PkM9En9ZkYV8CYxVwNXRRqibEsKvnv1PmXngP9` (immutable) |
| ImageID | `6567f765000c0e2fe11578d52fcbde1b9189346c3355007772f3d16a34f1aee3` |
| Packaged binary sha256 | `4527a6cc5999e1d09182c699bc0e1e560e3b4c3da7aa9fb43107f97a4612abd8` |
| Built from | commit `c0cd331e4ae0af55e07c13b95cad3cc2d77116c6`, `LP0001_NFT_PROGRAM` = `DCRRy1…mw6w` |

- Config state: mint v3's layout and version byte (**3**), so only the program id tells a v4
  config from a v3 one. Logos Pioneers 0.8.1 reads configs under v4 too (`mint_program_v4` in
  `config.rs`, `mintProgramV4` in `networks.mjs`; empty means v4 is off).
- `Claim { payer, to, note }`: the note must be empty without a minter. Copy record version **2**:
  `{version u8 = 2, config [32], holding [32], number u64 LE, note Vec<u8>}` (u32 LE length, at
  most 1,024 bytes) at the same `copy_pda(config, holding)` as v2/v3.
- Logos Pioneers never claims on v4 itself (its helper sends v3's claim): a v4 collection's Claim
  is refused before anything is sent.
- Deployed by the deployer's own v4 deploy script; the ids above are the ones it recorded.

### First v4 collection: Santa Run Completion (2026-12-25)

The referee prints a copy only for a run that finished Santa Run on three lives with no Continue,
and writes the run on it (note v1, JSON): `{"v":1, "game", "character", "picture": "cid://…",
"score", "time_ms", "lives", "lives_lost", "replay": "cid://…"}`.

| What | Value |
|---|---|
| Config | `7AqYKzSyprCQsza39wT2vbMsUthP7MDEvvWWuQyJKT7Y` |
| Definition (collection id) | `GMXMrzxPGUChufZjTKQoCxQpPxHAGeMtqnhGnwow4sgo` |
| Minter | referee `2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD` |
| Price / supply | 0 / 100,000 copies (printable supply 100,001) |
| Picture | `cid://zz3MgqSM55yNC17GLjvRzmeErPk7aSLj8hv5ngWbck32EKQxWGEQt` |
| Description | "For finishing Santa Run (lns://santarun) on three lives, with no Continue. Each copy keeps its character, score and time, checked by replaying the run." |
| Copy #1 | holding `AwtAn33aoRQbNjT4CMHc7djkzpJ6QUq1srjj4CjcJLUv`, record `FoeenCGEUsYcKgqRmnJ3WHZd4TtdjTDXor98Caxm2GiR` (318 bytes, a 241-byte note: Elf, 9,970 points, 8:32.25, no lives lost) |
| Santa Run's Finisher collection (v3) | config `9yjzHJBrrmurM22tvVG7NGAZYsh28yxd1zKhaHDDf5vX`, definition `r5ZgjoemqKexyehEA8FxJUuG3yByHAP7Rqhz7YKi29g` |

The referee's games list names it on the game's row: `"completion": {"mint_program": "2FrbT6…",
"collection": "GMXMrz…", "config": "7AqYKz…", "rule": "three-lives"}`. Logos Pioneers uses it only
when `mint_program` is its own `mint_program_v4`.

## Mint v5 (a copy for each prompt), deployed 2026-12-29

A collection whose copies are made from what people type. The copy's record keeps the prompt as
typed, and the prompt's words have one owner. A separate immutable program; v1 to v4 are unchanged.
Source: `programs/mint/src/mint_v5.rs`.

| What | Value (official LEZ v0.4.1 testnet) |
|---|---|
| Program | `A87cJcWrp5w4t5ttMogoz6b43TKdTnFGgcBfnAeUAjj2` (immutable) |
| ImageID | `4351d6f2fa0a7a0a3aaf06778f192ad52d7b7c5c6e7a9e7082d3fc2c3e6ac9a6` |
| Packaged binary sha256 | `53079cec9f47124938251123a5d690540ddd157e4364d543495c350f239992b4` |
| Built from | commit `c9af9a8d192f21ff93114b44d412be2fec431e0f` |

- Messages, config (version byte 3) and copy record (version 2) are v4's. `Claim`'s `note` is the
  prompt: 1 to 120 bytes of printable ASCII with at least one word.
- The program works out the words itself (`mint_core::prompt_words`) and creates
  `words_pda(config, words)` = `{version u8 = 1, config [32], holding [32], number u64 LE}`. The
  same words again: `mint: these words are taken`.
- A claim needs no simulation: gas limit 273,000, about 1.5 times the heaviest measured (182,712 cycles).
- Known limit: a copy can be sent on with the NFT program, but its number and prompt stay recorded
  under the account that claimed it (as in v2 to v4).
- Test collection "Prompt test" (3 copies, all claimed): config
  `EBAsZ9nPvBoZbsnpMb6N8pgnTZ3NxTbi1j44u5HaFaMA`. All three stored prompts were read back equal.
- **"Zombies", the permanent collection** (10,000 copies, free, block 34672, 2026-12-29): config
  `8BarYWtk4qp7bnenJspmy6vKbXTeNaf5PFpRuFQArvx8`, NFT definition
  `DtnjynQJF1bWBmHztbKET5oKUxkBGGcpYoKDmJRSbVnb`, tx `4aab16c4…395f`, picture
  `cid://zz3MgqSM4z6K4Zy4bhjTiBm2LRTYtN77KeSBaZQrayhEprfS29we1` (read back byte for byte).
  The heaviest prompt (120 threes) measures 182,712 cycles on it. LNS page: `lns://zombies`.

## 0.10.2 (2026-12-29): the claim page

App only; core stays 0.8.1 and the helper 0.5.0 (same bytes as in 0.10.1). Public commit 24caed0, tag
`pioneers-0.10.2`, `logos_pioneers-0.10.2.lgx` sha256
`b53b23fab822958ef05cb69fa1025ea7ac650c15076c2568bc8eeba289b97ab9`.

- `MintRequestSheet.qml` fills the window. Its tests: `miniapp/basecamp/tests/tst_mint_sheet.qml`.
- `lez.nft.mint` is a hand-off, so Basecamp never returns the person by itself: `bringForward` in
  `Main.qml` asks for `basecamp.apps.launch` with the asking app's module name.
- A new app that asks: add its name to `APP_NAMES` in `mint_ui.mjs`, and its collection to
  `PROMPT_DRAWERS` in `networks.mjs` if its module can draw a prompt.

## 0.10.3 (2026-12-30): claims don't wait

App 0.10.3 (needs core >=0.8.2), core 0.8.2, helper 0.5.1. Public commit bb6d79e, tag `pioneers-0.10.3`.
`logos_pioneers-0.10.3.lgx` sha256 `7feda6d392e85db73c4487a32e42715f0e0ab9cdf7f8887bdf5bd4168dd3d3c9`;
`logos_pioneers_core-0.8.2.lgx` sha256 `73fbc5e06e77d2e04417f3ae3aef85f7d62fd8bb36c18a934c2b35a365bf0b85`.

- Cause: the background `app status` reads every missed block while it holds the wallet lock, and a claim
  waited behind it (18 minutes with a wallet a few days behind, blocks at about 50 KB/s).
- `ClaimFirst` in `core/rust-lib/core/src/wallet.rs`: a claim stops the running refresh and keeps a new one
  from starting. Stopping is safe: the wallet file is written to a temporary file and renamed.
- `wait_landed()` in `client/src/ops.rs`: after a claim, wait for the block without another full sync.
- Test it with a wallet that is a day behind, not a fresh one: a synced wallet never shows the problem.
  Measured with real claims of a test collection: 35 s and 75 s, mostly waiting for the next block.

## 0.10.4 (2026-12-30): LEZ from Names Wallet

App only; core stays 0.8.2 and the helper 0.5.1. Public commit 2f6f77a, tag `pioneers-0.10.4`,
`logos_pioneers-0.10.4.lgx` sha256 `82e93800f5f30526742b7447ffa5ec401dd7912eb27f71bf65173aafa182629e`.

- `payFromNames` in `Main.qml` uses a Names Wallet SDK of its own, so the wallet the app uses never changes.
  Offered only to an account that holds LEZ already: a new one is paid by its initial key (the faucet).
- Page tests use a stand-in for Names. Try the button in a real Basecamp with `names_ui` and a funded wallet.
- To do: the faucet's refusal ("this account already had its Logos Pioneers funds") shows as the faucet
  wrote it, and Get test LEZ stays although that account can't be paid again.
