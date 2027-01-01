// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
use std::sync::atomic::AtomicU64;

const PROGRAM: &str = "A87cJcWrp5w4t5ttMogoz6b43TKdTnFGgcBfnAeUAjj2";

fn vectors() -> Value {
    serde_json::from_str(include_str!("testdata/draw-v1.json")).unwrap()
}

fn bytes<const N: usize>(v: &Value) -> [u8; N] {
    hex::decode(v.as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap()
}

/// A chain with one collection on it.
#[derive(Default)]
struct Chain {
    config: String,
    accounts: Mutex<HashMap<String, Vec<u8>>>,
    /// id -> (hash, timestamp)
    blocks: Mutex<BTreeMap<u64, ([u8; 32], u64)>>,
    rounds: Mutex<BTreeMap<u64, [u8; 48]>>,
    last_final: AtomicU64,
    tip: AtomicU64,
    tip_down: Mutex<bool>,
    now: AtomicU64,
    down: Mutex<bool>,
    drand_down: Mutex<bool>,
    block_reads: Mutex<Vec<u64>>,
    round_reads: Mutex<Vec<u64>>,
}

fn state_bytes(copies: u64, minted: u64) -> (String, Vec<u8>) {
    let (salt, staging) = ([7_u8; 32], [8_u8; 32]);
    let config = crate::collections::config_pda(PROGRAM, &salt, &staging).unwrap();
    let text = |b: &mut Vec<u8>, s: &str| {
        b.extend((s.len() as u32).to_le_bytes());
        b.extend(s.as_bytes());
    };
    let mut b = vec![6];
    b.extend(salt);
    b.extend(staging);
    b.extend([1; 32]);
    b.extend([2; 32]);
    b.extend(0_u128.to_le_bytes());
    b.extend([3; 32]);
    text(&mut b, "Skulls");
    text(&mut b, "cid://x");
    b.extend(u128::from(copies + 1).to_le_bytes());
    b.extend(minted.to_le_bytes());
    text(&mut b, "Bones");
    b.push(0);
    b.extend(0_u32.to_le_bytes());
    (config, b)
}

impl Chain {
    /// The blocks of a vector's case, its claims on a collection of ours.
    fn of(case: &Value) -> Self {
        let chain = Self::default();
        let mut claims = Vec::new();
        for b in case["blocks"].as_array().unwrap() {
            let id = b["id"].as_u64().unwrap();
            let t = b["timestamp_ms"].as_u64().unwrap();
            chain
                .blocks
                .lock()
                .unwrap()
                .insert(id, (bytes(&b["hash"]), t));
            let round = b["round"].as_u64().unwrap();
            chain
                .rounds
                .lock()
                .unwrap()
                .insert(round, bytes(&b["signature"]));
            claims.extend(vec![id; b["claims"].as_u64().unwrap() as usize]);
        }
        chain.now.store(u64::MAX / 2, Ordering::Relaxed);
        chain.last_final.store(u64::MAX, Ordering::Relaxed);
        chain.tip.store(u64::MAX, Ordering::Relaxed);
        let mut chain = chain;
        chain.config = state_bytes(1, 0).0;
        chain.claims(case["copies"].as_u64().unwrap(), &claims);
        chain
    }

    fn claims(&self, copies: u64, claims: &[u64]) {
        let mut accounts = self.accounts.lock().unwrap();
        let (config, raw) = state_bytes(copies, claims.len() as u64);
        for (page, list) in claims.chunks(128).enumerate() {
            let mut b = vec![1];
            b.extend(bs58::decode(&config).into_vec().unwrap());
            b.extend((page as u32).to_le_bytes());
            b.extend((list.len() as u32).to_le_bytes());
            list.iter().for_each(|id| b.extend(id.to_le_bytes()));
            accounts.insert(v6::draws_pda(PROGRAM, &config, page as u32).unwrap(), b);
        }
        accounts.insert(config, raw);
    }

    fn read(&self, entry: &Entry, dir: &Path) -> Value {
        refresh(entry, &dir.join("k.json"), PROGRAM, &self.config, self);
        all_answer(&self.config, &lock(&entry.view), false)
    }

    /// The rows this collection's claims must get, dealt straight from the vector's blocks.
    fn expected(&self, copies: u64, claims: &[u64]) -> Vec<u32> {
        let mut d = v6::Deal::new(&self.config, copies).unwrap();
        claims
            .iter()
            .map(|id| {
                let (hash, t) = self.blocks.lock().unwrap()[id];
                let s = self.rounds.lock().unwrap()[&v6::round_for(t)];
                d.row(&hash, &s).unwrap()
            })
            .collect()
    }
}

impl Source for Chain {
    fn state(&self, account: &str, _: &str) -> Result<Option<Vec<u8>>, String> {
        if *self.down.lock().unwrap() {
            return Err("down".into());
        }
        Ok(self.accounts.lock().unwrap().get(account).cloned())
    }
    fn block_head(&self, id: u64) -> Result<Option<Vec<u8>>, String> {
        if *self.down.lock().unwrap() {
            return Err("down".into());
        }
        self.block_reads.lock().unwrap().push(id);
        Ok(self.blocks.lock().unwrap().get(&id).map(|(hash, t)| {
            let mut b = id.to_le_bytes().to_vec();
            b.extend([0; 32]);
            b.extend(hash);
            b.extend(t.to_le_bytes());
            b
        }))
    }
    fn tip(&self) -> Result<u64, String> {
        if *self.down.lock().unwrap() || *self.tip_down.lock().unwrap() {
            return Err("down".into());
        }
        Ok(self.tip.load(Ordering::Relaxed))
    }
    fn final_block(&self, _: u64) -> Result<u64, String> {
        Ok(self.last_final.load(Ordering::Relaxed))
    }
    fn round(&self, r: u64) -> Result<Option<[u8; 48]>, String> {
        self.round_reads.lock().unwrap().push(r);
        if *self.drand_down.lock().unwrap() {
            return Err(NO_DRAND.into());
        }
        Ok(self.rounds.lock().unwrap().get(&r).copied())
    }
    fn now_ms(&self) -> u64 {
        self.now.load(Ordering::Relaxed)
    }
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pio-draws-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn every_vector_gives_its_rows() {
    let v = vectors();
    for r in v["rounds"].as_array().unwrap() {
        let t = r["timestamp_ms"].as_u64().unwrap();
        assert_eq!(v6::round_for(t), r["round"].as_u64().unwrap(), "{t}");
    }
    let mut signatures = 0;
    for case in v["cases"].as_array().unwrap() {
        let config = bs58::encode(bytes::<32>(&case["config"])).into_string();
        let mut deal = v6::Deal::new(&config, case["copies"].as_u64().unwrap()).unwrap();
        let mut rows = Vec::new();
        for b in case["blocks"].as_array().unwrap() {
            let round = v6::round_for(b["timestamp_ms"].as_u64().unwrap());
            assert_eq!(round, b["round"].as_u64().unwrap());
            let mut signature: [u8; 48] = bytes(&b["signature"]);
            assert!(v6::round_is_real(round, &signature), "round {round}");
            assert!(!v6::round_is_real(round + 1, &signature));
            signatures += 1;
            for _ in 0..b["claims"].as_u64().unwrap() {
                rows.push(deal.row(&bytes(&b["hash"]), &signature).unwrap());
            }
            signature[20] ^= 1;
            assert!(!v6::round_is_real(round, &signature));
        }
        assert_eq!(json!(rows), case["rows"], "{}", case["name"]);
    }
    assert!(signatures > 5);
}

#[test]
fn a_whole_collection_is_read_once() {
    let v = vectors();
    let case = &v["cases"][1];
    let chain = Chain::of(case);
    let d = dir("whole");
    let entry = Entry::default();
    let started = Instant::now();
    let a = chain.read(&entry, &d);
    println!("1,111 claims read and dealt in {:?}", started.elapsed());
    assert_eq!(a["state"], "complete");
    assert_eq!(
        (a["drawn"].as_u64(), a["settled"].as_u64()),
        (Some(1111), Some(1111))
    );
    let mut rows: Vec<u64> = serde_json::from_value(a["rows"].clone()).unwrap();
    rows.sort_unstable();
    assert_eq!(rows, (0..1111).collect::<Vec<u64>>());
    let blocks = case["blocks"].as_array().unwrap().len();
    assert_eq!(chain.block_reads.lock().unwrap().len(), blocks);
    assert_eq!(chain.round_reads.lock().unwrap().len(), blocks);
    // Again, and after a restart: the blocks and rounds come from disk.
    assert_eq!(chain.read(&entry, &d)["rows"], a["rows"]);
    assert_eq!(chain.read(&Entry::default(), &d)["rows"], a["rows"]);
    assert_eq!(chain.block_reads.lock().unwrap().len(), blocks);
    assert_eq!(chain.round_reads.lock().unwrap().len(), blocks);
}

#[test]
fn nothing_is_guessed_before_its_round_is_out() {
    let v = vectors();
    let case = &v["cases"][0];
    let chain = Chain::of(case);
    let d = dir("early");
    let entry = Entry::default();
    // Claim 1's round is out, the other two rounds are not.
    let out = v6::round_out_ms(case["blocks"][0]["round"].as_u64().unwrap());
    chain.now.store(out, Ordering::Relaxed);
    let a = chain.read(&entry, &d);
    assert_eq!(
        (a["state"].as_str(), a["drawn"].as_u64()),
        (Some("drawing"), Some(1))
    );
    assert_eq!(a["message"], "6 pieces are still being drawn.");
    assert_eq!(chain.round_reads.lock().unwrap().len(), 1);
    let view = lock(&entry.view).clone();
    assert_eq!(row_answer("c", 1, &view, false)["state"], "drawn");
    let two = row_answer("c", 2, &view, false);
    assert_eq!(
        (two["state"].as_str(), &two["row"]),
        (Some("drawing"), &Value::Null)
    );
    assert_eq!(row_answer("c", 8, &view, false)["ok"], false);
    // All out.
    chain.now.store(out + 60_000, Ordering::Relaxed);
    let b = chain.read(&entry, &d);
    assert_eq!(b["state"], "complete");
    assert_eq!(b["rows"][0], a["rows"][0]);
}

#[test]
fn servers_that_fail_or_lie_give_no_row() {
    let v = vectors();
    let chain = Chain::of(&v["cases"][0]);
    let d = dir("fail");
    let entry = Entry::default();
    *chain.down.lock().unwrap() = true;
    let a = chain.read(&entry, &d);
    assert_eq!(
        (a["state"].as_str(), a["message"].as_str()),
        (Some("unreachable"), Some(NO_CHAIN))
    );
    *chain.down.lock().unwrap() = false;
    *chain.drand_down.lock().unwrap() = true;
    let a = chain.read(&entry, &d);
    assert_eq!(
        (a["minted"].as_u64(), a["drawn"].as_u64()),
        (Some(7), Some(0))
    );
    assert_eq!(
        (a["state"].as_str(), a["message"].as_str()),
        (Some("unreachable"), Some(NO_DRAND))
    );
    *chain.drand_down.lock().unwrap() = false;
    // A signature of another round is no round.
    let good = chain.rounds.lock().unwrap().clone();
    let first = *good.keys().next().unwrap();
    let other = *good.values().last().unwrap();
    chain.rounds.lock().unwrap().insert(first, other);
    assert_eq!(chain.read(&entry, &d)["drawn"], 0);
    *chain.rounds.lock().unwrap() = good;
    assert_eq!(chain.read(&entry, &d)["state"], "complete");
    // A block with another id is no block.
    assert!(v6::decode_block(&[0; 80], 5).is_err());
}

#[test]
fn a_replaced_block_is_drawn_again() {
    let v = vectors();
    let chain = Chain::of(&v["cases"][0]);
    let d = dir("replaced");
    let entry = Entry::default();
    chain.last_final.store(101, Ordering::Relaxed);
    let a = chain.read(&entry, &d);
    assert_eq!(
        (a["state"].as_str(), a["settled"].as_u64()),
        (Some("complete"), Some(1))
    );
    let claims = [101, 102, 102, 102, 102, 105, 105];
    assert_eq!(a["rows"], json!(chain.expected(7, &claims)));
    // 102 and all after it are replaced.
    for id in [102, 105] {
        chain.blocks.lock().unwrap().get_mut(&id).unwrap().0[0] ^= 1;
    }
    let b = chain.read(&entry, &d);
    assert_eq!(b["rows"], json!(chain.expected(7, &claims)));
    assert_eq!(b["rows"][0], a["rows"][0]);
    assert_ne!(b["rows"], a["rows"]);
}

#[test]
fn other_accounts_are_refused() {
    let v = vectors();
    let chain = Chain::of(&v["cases"][0]);
    let raw = chain.accounts.lock().unwrap()[&chain.config].clone();
    let c = v6::decode_config(&raw, PROGRAM, &chain.config).unwrap();
    assert_eq!((c.name.as_str(), c.copies(), c.minted), ("Skulls", 7, 7));
    assert!(!c.allowlist && c.wallet_limit == 0 && c.price == 0);
    assert!(v6::decode_config(&raw, PROGRAM, PROGRAM).is_err());
    for cut in 0..raw.len() {
        assert!(v6::decode_config(&raw[..cut], PROGRAM, &chain.config).is_err());
    }
    let mut v5 = raw.clone();
    v5[0] = 3;
    assert!(v6::decode_config(&v5, PROGRAM, &chain.config).is_err());
    let d = dir("refused");
    // A network without the program is refused before anything is read.
    let cfg = NetworkConfig {
        mint_program_v6: String::new(),
        ..NetworkConfig::default()
    };
    assert_eq!(all(&d, &cfg, &chain.config)["error"], OFF);
    chain.accounts.lock().unwrap().clear();
    let entry = Entry::default();
    chain.read(&entry, &d);
    assert_eq!(lock(&entry.view).refused, NOT_FOUND);
    assert_eq!(one(&d, &cfg, &chain.config, "0")["ok"], false);
}

#[test]
fn a_blocks_start_is_read_from_a_long_answer() {
    use base64::Engine as _;
    let raw: Vec<u8> = (0..=255).cycle().take(5_000).collect();
    let text = base64::engine::general_purpose::STANDARD.encode(&raw);
    let whole = format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"{text}\"}}");
    let head = head_of(whole.as_bytes()).unwrap().unwrap();
    assert_eq!(head[..80], raw[..80]);
    assert_eq!(head_of(&b"{\"id\":1,\"result\":null}"[..]).unwrap(), None);
    assert!(head_of(&b"{\"error\":{}}"[..]).is_err());
    assert!(head_of(&whole.as_bytes()[..90]).is_err());
}

/// The real testnet and the real drand relays: `cargo test live_ -- --ignored`.
#[test]
#[ignore = "reads the network"]
fn live_blocks_and_rounds() {
    let net = Network {
        rpc_url: NetworkConfig::default().rpc,
    };
    let last = net.final_block(net.tip().unwrap()).unwrap();
    assert!(last > 0);
    let ids: Vec<u64> = (last - 199..=last).collect();
    let started = Instant::now();
    let blocks = in_parallel(&ids, |id| block_of(&net, *id).unwrap().unwrap());
    println!("200 blocks in {:?}", started.elapsed());
    let started = Instant::now();
    let got = in_parallel(&blocks, |b| {
        net.round(v6::round_for(b.timestamp_ms)).unwrap()
    });
    println!("200 rounds in {:?}", started.elapsed());
    assert!(got.iter().all(Option::is_some));
    assert_eq!(net.round(v6::round_for(now_ms()) + 1_000).unwrap(), None);
}

#[test]
fn a_piece_counts_only_once_its_row_is_drawn() {
    let (config, raw) = state_bytes(3, 2);
    let c = v6::decode_config(&raw, PROGRAM, &config).unwrap();
    let mut view = View {
        config: Some(c),
        rows: vec![2],
        state: "drawing",
        ..Default::default()
    };
    let claimed = Piece::Claimed {
        name: "Skulls".to_owned(),
        uri: "cid://x".to_owned(),
    };
    assert_eq!(piece_in(&view, false, 2), claimed);
    assert!(matches!(
        piece_in(&view, false, 0),
        Piece::Later("drawing", _)
    ));
    assert_eq!(piece_in(&view, false, 3), Piece::None);
    view.rows = vec![2, 0];
    assert_eq!(piece_in(&view, false, 0), claimed);
    assert_eq!(piece_in(&view, false, 1), Piece::Unclaimed);
    view.config = None;
    view.state = "";
    view.rows.clear();
    assert!(matches!(
        piece_in(&view, true, 0),
        Piece::Later("reading", _)
    ));
}

#[test]
fn a_claims_place_follows_the_chain() {
    let v = vectors();
    let chain = Chain::of(&v["cases"][0]);
    let d = dir("place");
    let entry = Entry::default();
    chain.last_final.store(101, Ordering::Relaxed);
    let claims = [101, 102, 102, 102, 102, 105, 105];
    chain.read(&entry, &d);
    let at = |n: u64, reading: bool| place_in(&lock(&entry.view), reading, n);
    let first = chain.expected(7, &claims);
    assert_eq!(
        (at(6, false).row, at(6, false).block),
        (Some(first[5]), 105)
    );
    assert!(at(1, false).settled && !at(6, false).settled);
    // The newest block is replaced: claims 6 and 7 are drawn again, the others stay.
    chain.blocks.lock().unwrap().get_mut(&105).unwrap().0[0] ^= 1;
    assert!(at(6, true).reading);
    chain.read(&entry, &d);
    let second = chain.expected(7, &claims);
    assert_eq!(first[..5], second[..5]);
    assert_eq!(at(6, false).row, Some(second[5]));
    // Gone: still being drawn.
    let gone = chain.blocks.lock().unwrap().remove(&105).unwrap();
    chain.read(&entry, &d);
    assert_eq!((at(6, false).row, at(6, false).state), (None, "drawing"));
    assert_eq!(at(5, false).row, Some(second[4]));
    // Gone from the count too, then back.
    chain.claims(7, &claims[..5]);
    chain.read(&entry, &d);
    assert_eq!((at(6, false).row, at(6, false).state), (None, "drawing"));
    assert_eq!(at(6, true).state, "reading");
    chain.blocks.lock().unwrap().insert(105, gone);
    chain.claims(7, &claims);
    chain.read(&entry, &d);
    assert_eq!(at(6, false).row, Some(second[5]));
}

#[test]
fn nobody_has_it_is_said_only_from_a_finished_read() {
    let v = vectors();
    let chain = Chain::of(&v["cases"][0]);
    let d = dir("stale");
    let entry = Entry::default();
    chain.last_final.store(101, Ordering::Relaxed);
    // Six of seven are claimed, so one row is free.
    let claims = [101, 102, 102, 102, 102, 105];
    chain.claims(7, &claims);
    chain.read(&entry, &d);
    let rows = chain.expected(7, &claims);
    let free = (0..7).find(|r| !rows.contains(r)).unwrap();
    let said = |row: u32, reading: bool| piece_in(&lock(&entry.view), reading, row);
    assert_eq!(said(free, false), Piece::Unclaimed);
    // A read is under way: neither "nobody has it" nor a row that may change.
    assert!(matches!(said(free, true), Piece::Later("reading", _)));
    assert!(matches!(said(rows[5], true), Piece::Later("reading", _)));
    assert!(matches!(said(rows[0], true), Piece::Claimed { .. }));
    assert!(matches!(said(rows[5], false), Piece::Claimed { .. }));
    // The read failed: what was known stays, and nothing new is said.
    *chain.down.lock().unwrap() = true;
    chain.read(&entry, &d);
    assert!(matches!(said(free, false), Piece::Later("unreachable", _)));
    assert!(matches!(said(rows[5], false), Piece::Claimed { .. }));
}

/// Seven claims; the newest two are in block 105, and nothing after 101 is final.
struct Shown {
    chain: Chain,
    dir: PathBuf,
    entry: Entry,
    claims: [u64; 7],
}

impl Shown {
    fn new(name: &str, tip: u64) -> Self {
        let chain = Chain::of(&vectors()["cases"][0]);
        chain.last_final.store(101, Ordering::Relaxed);
        chain.tip.store(tip, Ordering::Relaxed);
        Self {
            chain,
            dir: dir(name),
            entry: Entry::default(),
            claims: [101, 102, 102, 102, 102, 105, 105],
        }
    }
    fn tip(&self, tip: u64) {
        self.chain.tip.store(tip, Ordering::Relaxed);
    }
    fn replace(&self, id: u64) {
        self.chain.blocks.lock().unwrap().get_mut(&id).unwrap().0[0] ^= 1;
    }
    fn expected(&self) -> Vec<u32> {
        self.chain.expected(7, &self.claims)
    }
    fn rows(&self) -> Vec<u32> {
        serde_json::from_value(self.chain.read(&self.entry, &self.dir)["rows"].clone()).unwrap()
    }
    fn place(&self, n: u64) -> Place {
        place_in(&lock(&self.entry.view), false, n)
    }
}

#[test]
fn a_piece_shows_with_three_blocks_on_top() {
    let s = Shown::new("on-top", 107);
    assert_eq!(s.rows(), s.expected()[..5]);
    assert_eq!((s.place(6).row, s.place(6).state), (None, "drawing"));
    assert!(!s.chain.block_reads.lock().unwrap().contains(&105));
    let early = s.expected()[5];
    assert!(matches!(
        piece_in(&lock(&s.entry.view), false, early),
        Piece::Later("drawing", _)
    ));
    s.tip(108);
    assert_eq!(s.rows(), s.expected());
    assert_eq!(s.place(6).state, "drawn");
}

#[test]
fn a_block_replaced_before_that_never_shows_its_first_draw() {
    let s = Shown::new("early-replaced", 106);
    let first = s.expected();
    assert_eq!(s.rows(), first[..5]);
    s.replace(105);
    for tip in [106, 107] {
        s.tip(tip);
        assert_eq!(s.rows(), first[..5]);
    }
    s.tip(108);
    assert_eq!(s.rows(), s.expected());
    assert_ne!(s.expected(), first);
}

#[test]
fn a_shown_piece_stays_until_its_block_is_read_as_another() {
    let s = Shown::new("stays", 108);
    let first = s.expected();
    assert_eq!(s.rows(), first);
    // The newest block's number can't be read.
    *s.chain.tip_down.lock().unwrap() = true;
    assert_eq!(s.rows(), first);
    *s.chain.tip_down.lock().unwrap() = false;
    // Another server answers: it is 5 behind, and has neither the block nor its claims.
    s.tip(103);
    assert_eq!(s.rows(), first);
    let block = s.chain.blocks.lock().unwrap().remove(&105).unwrap();
    s.chain.claims(7, &s.claims[..5]);
    assert_eq!(s.rows(), first);
    assert_eq!(s.place(6).state, "drawn");
    // Offline, also after a restart.
    *s.chain.down.lock().unwrap() = true;
    assert_eq!(s.rows(), first);
    let again = Entry::default();
    let a = s.chain.read(&again, &s.dir);
    assert_eq!(
        (&a["rows"], &a["minted"]),
        (&json!(first), &json!(7)),
        "{a}"
    );
    *s.chain.down.lock().unwrap() = false;
    // Absent, and the newest is past it: taken back.
    s.tip(106);
    assert_eq!(s.rows(), first[..5]);
    assert_eq!(s.place(6).state, "drawing");
    s.chain.blocks.lock().unwrap().insert(105, block);
    s.chain.claims(7, &s.claims);
    s.tip(108);
    assert_eq!(s.rows(), first);
    // Replaced: the new draw, also when the newest number can't be read then.
    s.replace(105);
    *s.chain.tip_down.lock().unwrap() = true;
    assert_eq!(s.rows(), first[..5]);
    assert_eq!(s.place(6).state, "unreachable");
    *s.chain.tip_down.lock().unwrap() = false;
    assert_eq!(s.rows(), s.expected());
    assert_ne!(s.expected(), first);
}

#[test]
fn an_unreadable_tip_never_shows_or_frees_a_new_piece() {
    let s = Shown::new("no-tip", 108);
    *s.chain.tip_down.lock().unwrap() = true;
    assert_eq!(s.rows(), Vec::<u32>::new());
    assert_eq!((s.place(6).row, s.place(6).state), (None, "unreachable"));
    assert!(matches!(
        piece_in(&lock(&s.entry.view), false, 0),
        Piece::Later("unreachable", _)
    ));
}

#[test]
fn what_an_older_core_read_too_early_is_read_again() {
    let s = Shown::new("older", 106);
    let first = s.expected();
    s.tip(108);
    assert_eq!(s.rows(), first);
    // As core 0.10.1 kept it: no word on how many were on top.
    let path = s.dir.join("k.json");
    let mut kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for b in kept["blocks"].as_object_mut().unwrap().values_mut() {
        b.as_object_mut().unwrap().remove("ready");
    }
    kept.as_object_mut().unwrap().remove("claims");
    kept.as_object_mut().unwrap().remove("state");
    std::fs::write(&path, kept.to_string()).unwrap();
    s.tip(106);
    let a = s.chain.read(&Entry::default(), &s.dir);
    assert_eq!(a["rows"], json!(first[..5]));
}
