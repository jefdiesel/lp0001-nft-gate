// SPDX-License-Identifier: MIT OR Apache-2.0
//! Which rows of a mint v6 collection have been drawn (docs/DRAW-READ.md). Reads the collection,
//! its draws pages, the block of each claim and the drand round after it, and deals the rows.
//!
//! The reading runs on its own thread, one per collection: a call answers with what is known.
//! Nothing is guessed: the rows stop at the first claim whose block or round isn't there yet, or
//! whose block doesn't have [`ON_TOP`] more on top of it. Blocks and rounds are kept on disk. A
//! block that isn't final can still be replaced, so a collection's newest one is read again each
//! time, and each once more when it is final. A row that was shown stays until its block is read
//! and is another one, or isn't there any more.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::collections::{in_parallel, read_actor_state_within};
use crate::config::{parse_account_b58, write_private_atomic, NetworkConfig};
use crate::jobs::now_ms;
use crate::rpc::raw_rpc_call_within;
use crate::v6;

pub const OFF: &str = "Random NFTs aren't on this network yet.";
pub const NOT_FOUND: &str = "This collection was not found on chain.";
pub const READING: &str = "Reading the collection…";
pub const NO_CHAIN: &str = "The network can't be reached just now. Your NFT is safe.";
pub const NO_DRAND: &str =
    "The random number can't be fetched just now: no drand server answers. Your NFT is safe.";

/// The most a call waits for a read that is under way.
const ANSWER_WITHIN: Duration = Duration::from_millis(1_500);
/// The same for a button somebody pressed.
const PRESS_WITHIN: Duration = Duration::from_secs(6);
/// A finished read is good for this long.
const FRESH_MS: u64 = 4_000;
const READ_TIMEOUT: Duration = Duration::from_secs(6);
/// A claim is drawn once this many blocks are on top of its own: the testnet often replaces its
/// newest one.
pub const ON_TOP: u64 = 3;
/// Blocks became final about 600 later (testnet, 2027-01-01).
const FINAL_AFTER: u64 = 650;
/// Blocks or rounds read before the rows known so far are shown.
const STEP: usize = 64;
/// Collections kept in memory.
const MAX_KNOWN: usize = 64;
/// A relay that has no answer this long after a round came out is not just early.
const ROUND_LATE_MS: u64 = 30_000;
/// Any relay will do: each signature is checked.
const RELAYS: [&str; 4] = [
    "https://api.drand.sh",
    "https://drand.cloudflare.com",
    "https://api2.drand.sh",
    "https://api3.drand.sh",
];

// ── What is read ─────────────────────────────────────────────────────────────

/// The reads a draw needs. `Ok(None)`: not there yet.
pub trait Source: Sync {
    fn state(&self, account: &str, program: &str) -> Result<Option<Vec<u8>>, String>;
    /// The first [`v6::BLOCK_HEAD`] bytes of a block.
    fn block_head(&self, id: u64) -> Result<Option<Vec<u8>>, String>;
    /// The newest block's number. Another server may answer with an older one.
    fn tip(&self) -> Result<u64, String>;
    /// A block that is final, and so are all before it (0: none found).
    fn final_block(&self, tip: u64) -> Result<u64, String>;
    /// A round's signature, checked by the caller.
    fn round(&self, round: u64) -> Result<Option<[u8; 48]>, String>;
    fn now_ms(&self) -> u64;
}

pub struct Network {
    pub rpc_url: String,
}

/// The public relays, or those a test names in `PIONEERS_DRAND_RELAYS` (split by commas).
fn relays() -> Vec<String> {
    match std::env::var("PIONEERS_DRAND_RELAYS") {
        Ok(s) if !s.trim().is_empty() => s.split(',').map(|r| r.trim().to_owned()).collect(),
        _ => RELAYS.map(str::to_owned).to_vec(),
    }
}

/// The relay that answered last.
static RELAY: AtomicUsize = AtomicUsize::new(0);

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(4))
            .timeout(READ_TIMEOUT)
            .max_idle_connections_per_host(8)
            .build()
    })
}

/// The start of the base64 text in a `getBlock` answer. A busy block is almost 1 MB, and the draw
/// needs its first 80 bytes, so the rest isn't waited for.
fn head_of(mut answer: impl std::io::Read) -> Result<Option<Vec<u8>>, String> {
    use base64::Engine as _;
    const WANTED: usize = v6::BLOCK_HEAD.div_ceil(3) * 4;
    const MARK: &[u8] = b"\"result\":";
    let bad = || "The network's answer for a block doesn't read.".to_owned();
    let (mut got, mut buf) = (Vec::new(), [0_u8; 512]);
    loop {
        if let Some(at) = got.windows(MARK.len()).position(|w| w == MARK) {
            let rest = &got[at + MARK.len()..];
            if rest.starts_with(b"null") {
                return Ok(None);
            }
            if rest.len() > WANTED {
                let text = rest.strip_prefix(b"\"").ok_or_else(bad)?;
                return base64::engine::general_purpose::STANDARD
                    .decode(&text[..WANTED])
                    .map(Some)
                    .map_err(|_| bad());
            }
        }
        match answer.read(&mut buf) {
            Ok(0) | Err(_) => return Err(bad()),
            Ok(n) => got.extend_from_slice(&buf[..n]),
        }
        if got.len() > 4_096 {
            return Err(bad());
        }
    }
}

impl Source for Network {
    fn state(&self, account: &str, program: &str) -> Result<Option<Vec<u8>>, String> {
        read_actor_state_within(&self.rpc_url, account, program, READ_TIMEOUT)
    }

    fn block_head(&self, id: u64) -> Result<Option<Vec<u8>>, String> {
        let ask = json!({ "jsonrpc": "2.0", "id": 1, "method": "getBlock", "params": [id] });
        let answer = agent()
            .post(&self.rpc_url)
            .send_json(ask)
            .map_err(|_| NO_CHAIN.to_owned())?;
        let short = answer
            .header("content-length")
            .and_then(|n| n.parse::<u64>().ok())
            .is_some_and(|n| n < 32_768);
        let mut body = answer.into_reader();
        if short {
            // Read to its end, so the connection serves the next one.
            let mut all = Vec::new();
            body.take(32_768)
                .read_to_end(&mut all)
                .map_err(|_| NO_CHAIN.to_owned())?;
            return head_of(&all[..]);
        }
        head_of(&mut body)
    }

    fn tip(&self) -> Result<u64, String> {
        raw_rpc_call_within(&self.rpc_url, "getLastBlockId", json!([]), READ_TIMEOUT)?
            .as_u64()
            .ok_or_else(|| NO_CHAIN.to_owned())
    }

    fn final_block(&self, tip: u64) -> Result<u64, String> {
        use base64::Engine as _;
        let ask = |m: &str, p: Value| raw_rpc_call_within(&self.rpc_url, m, p, READ_TIMEOUT);
        for back in [FINAL_AFTER, 1_300, 3_000] {
            let Some(id) = tip.checked_sub(back) else {
                break;
            };
            let block = ask("getBlock", json!([id]))?;
            let last = block
                .as_str()
                .and_then(|t| base64::engine::general_purpose::STANDARD.decode(t).ok())
                .and_then(|raw| raw.last().copied());
            if last == Some(v6::BLOCK_FINAL) {
                return Ok(id);
            }
        }
        Ok(0)
    }

    fn round(&self, round: u64) -> Result<Option<[u8; 48]>, String> {
        let first = RELAY.load(Ordering::Relaxed);
        let relays = relays();
        let mut early = false;
        for k in 0..relays.len() {
            let at = (first + k) % relays.len();
            let url = format!("{}/{}/public/{round}", relays[at], v6::DRAND_CHAIN);
            let said: Value = match agent().get(&url).call() {
                Ok(r) => r.into_json().unwrap_or(Value::Null),
                // A round that isn't out: 404 or 425.
                Err(ureq::Error::Status(404 | 425, _)) => {
                    early = true;
                    continue;
                }
                Err(_) => continue,
            };
            let signature: Option<[u8; 48]> = said["signature"]
                .as_str()
                .and_then(|s| hex::decode(s).ok())
                .and_then(|b| b.try_into().ok());
            // A relay that gives something else is passed over.
            if let Some(s) = signature.filter(|s| v6::round_is_real(round, s)) {
                RELAY.store(at, Ordering::Relaxed);
                return Ok(Some(s));
            }
        }
        if early {
            Ok(None)
        } else {
            Err(NO_DRAND.to_owned())
        }
    }

    fn now_ms(&self) -> u64 {
        now_ms()
    }
}

// ── What is known ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct KnownBlock {
    hash: String,
    timestamp_ms: u64,
    /// Read when the block was final.
    settled: bool,
    /// Read when [`ON_TOP`] blocks were on top of it. Core 0.10.1 and older didn't wait for that.
    #[serde(default)]
    ready: bool,
}

/// Kept on disk for each collection. What doesn't read is fetched again.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Known {
    blocks: BTreeMap<u64, KnownBlock>,
    /// Checked signatures, as hex.
    rounds: BTreeMap<u64, String>,
    /// Full pages whose blocks are all final.
    pages: BTreeMap<u32, Vec<u64>>,
    /// The collection's account as hex and the block of each claim, as last read: what was shown
    /// still shows when the network can't be reached.
    state: String,
    claims: Vec<u64>,
}

#[derive(Debug, Clone, Default)]
struct View {
    config: Option<v6::Config>,
    rows: Vec<u32>,
    /// The block of each claim.
    claims: Vec<u64>,
    /// The first rows that can't change any more.
    settled: usize,
    /// Why the rows stop before the last claim ("" when they don't).
    state: &'static str,
    /// The account isn't a collection: the read ends with this.
    refused: String,
    read_ms: u64,
}

#[derive(Default)]
struct Entry {
    view: Mutex<View>,
    known: Mutex<Option<Known>>,
    /// A read is under way.
    busy: Mutex<bool>,
    done: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn file(data_dir: &Path, cfg: &NetworkConfig, config: &str) -> PathBuf {
    let zone: String = cfg
        .zone_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    data_dir.join("draws").join(format!("{zone}-{config}.json"))
}

fn load(path: &Path) -> Known {
    let mut known: Known = std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    known
        .blocks
        .retain(|_, b| (b.settled || b.ready) && hex::decode(&b.hash).is_ok_and(|h| h.len() == 32));
    known
}

fn hash_of(b: &KnownBlock) -> Option<[u8; 32]> {
    hex::decode(&b.hash).ok()?.try_into().ok()
}

fn signature_of(s: &str) -> Option<[u8; 48]> {
    hex::decode(s).ok()?.try_into().ok()
}

/// The rows of the claims in `claims` (their blocks, in order), up to the first that can't be
/// worked out yet, and how many of them can't change any more.
fn deal(
    config: &str,
    copies: u64,
    claims: &[u64],
    known: &Known,
) -> Result<(Vec<u32>, usize), String> {
    let mut dealer = v6::Deal::new(config, copies)?;
    let (mut rows, mut settled) = (Vec::with_capacity(claims.len()), 0);
    // Every block in `known` had enough on top when it was read.
    for id in claims {
        let Some(block) = known.blocks.get(id) else {
            break;
        };
        let signature = known
            .rounds
            .get(&v6::round_for(block.timestamp_ms))
            .and_then(|s| signature_of(s));
        let (Some(hash), Some(signature)) = (hash_of(block), signature) else {
            break;
        };
        let Some(row) = dealer.row(&hash, &signature) else {
            break;
        };
        if block.settled && settled == rows.len() {
            settled += 1;
        }
        rows.push(row);
    }
    Ok((rows, settled))
}

// ── Reading ──────────────────────────────────────────────────────────────────

fn block_of(source: &dyn Source, id: u64) -> Result<Option<v6::Block>, String> {
    source
        .block_head(id)?
        .map(|head| v6::decode_block(&head, id))
        .transpose()
}

/// Reads all there is to read of a collection, showing the rows as they become known.
fn read_all(
    entry: &Entry,
    path: &Path,
    program: &str,
    config: &str,
    source: &dyn Source,
) -> Result<(), &'static str> {
    let mut known = lock(&entry.known).take().unwrap_or_else(|| load(path));
    let before = known.clone();
    if lock(&entry.view).config.is_none() {
        show_known(entry, program, config, &known);
    }
    let end = read_chain(entry, program, config, source, &mut known);
    if known != before {
        if let Ok(bytes) = serde_json::to_vec(&known) {
            let _ = write_private_atomic(path, &bytes);
        }
    }
    *lock(&entry.known) = Some(known);
    end
}

/// What was shown before a restart.
fn show_known(entry: &Entry, program: &str, config: &str, known: &Known) {
    let raw = hex::decode(&known.state).unwrap_or_default();
    let Ok(state) = v6::decode_config(&raw, program, config) else {
        return;
    };
    if let Ok((rows, settled)) = deal(config, state.copies(), &known.claims, known) {
        let mut view = lock(&entry.view);
        view.config = Some(state);
        view.claims = known.claims.clone();
        view.rows = rows;
        view.settled = settled;
    }
}

fn read_chain(
    entry: &Entry,
    program: &str,
    config: &str,
    source: &dyn Source,
    known: &mut Known,
) -> Result<(), &'static str> {
    let Ok(raw) = source.state(config, program) else {
        return Err("unreachable");
    };
    let bytes = raw.as_deref().map(hex::encode).unwrap_or_default();
    let found = match raw.filter(|r| !r.is_empty()) {
        None => Err(NOT_FOUND.to_owned()),
        Some(raw) => v6::decode_config(&raw, program, config),
    };
    let state = match found {
        Ok(s) => s,
        Err(why) => {
            lock(&entry.view).refused = why;
            return Ok(());
        }
    };
    lock(&entry.view).refused.clear();
    let (copies, minted) = (state.copies(), state.minted);
    // Each claim's block.
    let pages: Vec<u32> = (0..minted.div_ceil(v6::PAGE_LEN) as u32).collect();
    let read = in_parallel(&pages, |page| match known.pages.get(page) {
        Some(p) if p.len() as u64 == v6::PAGE_LEN => Ok(Some(p.clone())),
        _ => {
            let account = v6::draws_pda(program, config, *page)?;
            source
                .state(&account, program)?
                .map(|raw| v6::decode_page(&raw, config, *page))
                .transpose()
        }
    });
    let mut claims: Vec<u64> = Vec::with_capacity(minted as usize);
    let mut short = false;
    for page in &read {
        let Ok(page) = page else {
            return Err("unreachable");
        };
        let Some(page) = page else {
            short = true;
            break;
        };
        claims.extend(page);
        if page.len() as u64 != v6::PAGE_LEN {
            break;
        }
    }
    // Claims that came after the config was read wait for the next time.
    claims.truncate(minted as usize);
    short |= (claims.len() as u64) < minted;

    let open = |known: &Known| {
        let all = claims.iter().chain(&known.claims);
        all.into_iter()
            .any(|id| !known.blocks.get(id).is_some_and(|b| b.settled))
    };
    // Read before the blocks, so each has at least this many on top when it is read. Final blocks
    // don't need it.
    let tip = if open(known) { source.tip().ok() } else { None };
    let unread = open(known) && tip.is_none();
    let mut why: Option<&'static str> = unread.then_some("unreachable");
    // A replaced block replaces all after it: from the newest back to the first that still stands.
    let shown: Vec<u64> = known
        .blocks
        .iter()
        .rev()
        .filter(|(_, b)| !b.settled)
        .map(|(id, _)| *id)
        .collect();
    for id in shown {
        match block_of(source, id) {
            Ok(Some(now)) if hex::encode(now.hash) == known.blocks[&id].hash => break,
            Ok(None) if !tip.is_some_and(|t| t > id) => break,
            Ok(_) => {
                known.blocks.remove(&id);
            }
            Err(_) => {
                why = Some("unreachable");
                break;
            }
        }
    }
    // A server that is behind doesn't know the newest claims. Their blocks stand, so they do too.
    if known.claims.len() > claims.len() && known.claims.starts_with(&claims) {
        let more = known.claims[claims.len()..].iter().copied();
        claims.extend(more.take_while(|id| known.blocks.contains_key(id)));
    }
    let seen = claims.len() as u64;
    if minted >= seen {
        known.state = bytes;
        lock(&entry.view).config = Some(state);
    } else if lock(&entry.view).config.is_none() {
        lock(&entry.view).config = Some(v6::Config {
            minted: seen,
            ..state
        });
    }
    known.claims.clone_from(&claims);
    if short {
        why = why.or(Some("drawing"));
    }
    let wanted: BTreeSet<u64> = claims.iter().copied().collect();
    let deep = |id: u64, by: u64| tip.is_some_and(|t| id.saturating_add(by) <= t);
    let old = wanted
        .iter()
        .any(|id| deep(*id, FINAL_AFTER) && !known.blocks.get(id).is_some_and(|b| b.settled));
    // Not found: looked for again the next time.
    let last_final = match tip {
        Some(t) if old => source.final_block(t).unwrap_or(0),
        _ => 0,
    };
    let ids: Vec<u64> = wanted
        .iter()
        .copied()
        .filter(|id| match known.blocks.get(id) {
            None => deep(*id, ON_TOP),
            Some(b) => !b.settled && *id <= last_final,
        })
        .collect();
    if tip.is_some()
        && wanted
            .iter()
            .any(|id| !known.blocks.contains_key(id) && !deep(*id, ON_TOP))
    {
        why = why.or(Some("drawing"));
    }

    let show = |known: &Known| {
        if let Ok((rows, settled)) = deal(config, copies, &claims, known) {
            let mut view = lock(&entry.view);
            view.rows = rows;
            view.claims = claims.clone();
            view.settled = settled;
        }
    };
    // Blocks and their rounds, a few at a time, oldest first.
    let mut steps: Vec<&[u64]> = ids.chunks(STEP).collect();
    steps.push(&[]);
    for step in steps {
        for (id, got) in step
            .iter()
            .zip(in_parallel(step, |id| block_of(source, *id)))
        {
            match got {
                Ok(Some(b)) => {
                    known.blocks.insert(
                        *id,
                        KnownBlock {
                            hash: hex::encode(b.hash),
                            timestamp_ms: b.timestamp_ms,
                            settled: *id <= last_final,
                            ready: true,
                        },
                    );
                }
                Ok(None) => why = why.or(Some("drawing")),
                Err(_) => why = Some("unreachable"),
            }
        }
        let rounds: BTreeSet<u64> = wanted
            .iter()
            .filter_map(|id| known.blocks.get(id))
            .map(|b| v6::round_for(b.timestamp_ms))
            .filter(|r| {
                let kept = known.rounds.get(r);
                kept.and_then(|s| signature_of(s)).is_none()
            })
            .collect();
        let rounds: Vec<u64> = rounds.into_iter().collect();
        for part in rounds.chunks(STEP) {
            let got = in_parallel(part, |r| {
                let out = v6::round_out_ms(*r);
                let now = source.now_ms();
                // Not out yet. A clock that is far off doesn't decide it.
                if out > now && out - now < 3_600_000 {
                    return Ok(None);
                }
                match source.round(*r) {
                    Ok(Some(s)) if v6::round_is_real(*r, &s) => Ok(Some(s)),
                    Ok(None) if now.saturating_sub(out) < ROUND_LATE_MS => Ok(None),
                    _ => Err(()),
                }
            });
            for (r, got) in part.iter().zip(got) {
                match got {
                    Ok(Some(s)) => {
                        known.rounds.insert(*r, hex::encode(s));
                    }
                    Ok(None) => why = why.or(Some("drawing")),
                    Err(()) => {
                        if why != Some("unreachable") {
                            why = Some("no_drand");
                        }
                    }
                }
            }
            show(known);
            if why == Some("no_drand") {
                break;
            }
        }
        show(known);
        if matches!(why, Some("no_drand" | "unreachable")) {
            break;
        }
    }
    for (page, list) in read.into_iter().enumerate() {
        if let Ok(Some(list)) = list {
            let full = list.len() as u64 == v6::PAGE_LEN;
            if full
                && list
                    .iter()
                    .all(|id| known.blocks.get(id).is_some_and(|b| b.settled))
            {
                known.pages.insert(page as u32, list);
            }
        }
    }
    why.map_or(Ok(()), Err)
}

/// Reads on this thread; one read of a collection at a time.
fn refresh(entry: &Entry, path: &Path, program: &str, config: &str, source: &dyn Source) {
    let end = read_all(entry, path, program, config, source);
    let mut view = lock(&entry.view);
    view.state = end.err().unwrap_or("");
    view.read_ms = source.now_ms().max(1);
}

/// Ends a read also when it panics, so the next call can start one.
struct Busy(Arc<Entry>);
impl Drop for Busy {
    fn drop(&mut self) {
        *lock(&self.0.busy) = false;
        self.0.done.notify_all();
    }
}

fn entry_of(key: &Path) -> Arc<Entry> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Entry>>>> = OnceLock::new();
    let mut all = lock(ALL.get_or_init(Default::default));
    if all.len() >= MAX_KNOWN && !all.contains_key(key) {
        // What was drawn is on disk.
        all.retain(|_, e| *lock(&e.busy));
    }
    all.entry(key.to_path_buf()).or_default().clone()
}

/// What is known of a collection now. Starts a read when there is none, and waits for it until
/// `within`.
fn look(
    data_dir: &Path,
    cfg: &NetworkConfig,
    config: &str,
    within: Duration,
) -> Result<(View, bool), String> {
    let program = cfg.mint_program_v6.trim().to_owned();
    if program.is_empty() {
        return Err(OFF.to_owned());
    }
    let config = parse_account_b58(config)?;
    let path = file(data_dir, cfg, &config);
    let entry = entry_of(&path);
    let mut busy = lock(&entry.busy);
    if !*busy && now_ms().saturating_sub(lock(&entry.view).read_ms) >= FRESH_MS {
        *busy = true;
        let ends = Busy(entry.clone());
        let source = Network {
            rpc_url: cfg.rpc.trim().to_owned(),
        };
        std::thread::spawn(move || {
            refresh(&ends.0, &path, &program, &config, &source);
        });
    }
    let (busy, _) = entry
        .done
        .wait_timeout_while(busy, within, |b| *b)
        .unwrap_or_else(|e| e.into_inner());
    let reading = *busy;
    drop(busy);
    let view = lock(&entry.view).clone();
    if view.refused.is_empty() {
        Ok((view, reading))
    } else {
        Err(view.refused)
    }
}

/// (state, message, when to ask again) of a collection.
fn standing(view: &View, reading: bool) -> (&'static str, String, u64) {
    let minted = view.config.as_ref().map(|c| c.minted);
    let left = minted.map_or(0, |m| m.saturating_sub(view.rows.len() as u64));
    if minted.is_some() && left == 0 {
        return ("complete", String::new(), 15_000);
    }
    if reading && view.state != "drawing" {
        return ("reading", READING.to_owned(), 1_000);
    }
    match view.state {
        "no_drand" => ("unreachable", NO_DRAND.to_owned(), 15_000),
        "unreachable" => ("unreachable", NO_CHAIN.to_owned(), 15_000),
        "drawing" if left == 1 => ("drawing", "1 piece is still being drawn.".to_owned(), 5_000),
        "drawing" => (
            "drawing",
            format!("{left} pieces are still being drawn."),
            5_000,
        ),
        _ => ("reading", READING.to_owned(), 1_000),
    }
}

fn refusal(error: &str) -> Value {
    json!({ "ok": false, "error": error })
}

fn all_answer(config: &str, view: &View, reading: bool) -> Value {
    let (state, message, again_ms) = standing(view, reading);
    json!({
        "ok": true,
        "config": config,
        "copies": view.config.as_ref().map_or(0, v6::Config::copies),
        "minted": view.config.as_ref().map_or(0, |c| c.minted),
        "drawn": view.rows.len(),
        "settled": view.settled,
        "rows": view.rows,
        "state": state,
        "message": message,
        "again_ms": again_ms
    })
}

fn row_answer(config: &str, number: u64, view: &View, reading: bool) -> Value {
    let row = number
        .checked_sub(1)
        .and_then(|i| usize::try_from(i).ok())
        .and_then(|i| view.rows.get(i));
    let (state, message, again_ms) = match (row, &view.config) {
        (Some(_), _) => ("drawn", String::new(), 0),
        (None, Some(c)) if number > c.copies() => {
            return refusal("The collection has no copy with this number.")
        }
        (None, Some(c)) if number > c.minted => {
            ("unclaimed", "Nobody has this one yet.".to_owned(), 15_000)
        }
        _ => match standing(view, reading) {
            ("drawing", _, again) => (
                "drawing",
                "This piece is still being drawn.".to_owned(),
                again,
            ),
            other => other,
        },
    };
    json!({ "ok": true, "config": config, "number": number, "row": row,
        "state": state, "message": message, "again_ms": again_ms })
}

/// `draws(config)` for any app.
pub fn all(data_dir: &Path, cfg: &NetworkConfig, config: &str) -> Value {
    match look(data_dir, cfg, config, ANSWER_WITHIN) {
        Ok((view, reading)) => all_answer(config.trim(), &view, reading),
        Err(e) => refusal(&e),
    }
}

/// `draw_row(config, number)` for any app.
pub fn one(data_dir: &Path, cfg: &NetworkConfig, config: &str, number: &str) -> Value {
    let Some(number) = number.trim().parse::<u64>().ok().filter(|n| *n > 0) else {
        return refusal("The number is a whole number from 1.");
    };
    match look(data_dir, cfg, config, ANSWER_WITHIN) {
        Ok((view, reading)) => row_answer(config.trim(), number, &view, reading),
        Err(e) => refusal(&e),
    }
}

/// How a row of a random collection stands.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    Claimed {
        name: String,
        uri: String,
    },
    Unclaimed,
    /// The collection has no such row.
    None,
    /// Not known yet: (state, words).
    Later(&'static str, String),
}

fn piece_in(view: &View, reading: bool, row: u32) -> Piece {
    let Some(c) = &view.config else {
        let (state, words, _) = standing(view, reading);
        return Piece::Later(state, words);
    };
    if u64::from(row) >= c.copies() {
        Piece::None
    } else if let Some(at) = view.rows.iter().position(|r| *r == row) {
        if reading && at >= view.settled {
            // Its block may have been replaced: the read under way tells.
            return Piece::Later("reading", READING.to_owned());
        }
        Piece::Claimed {
            name: c.name.clone(),
            uri: c.uri.clone(),
        }
    } else {
        match standing(view, reading) {
            // What is known is older than the read under way, or than one that failed.
            ("complete", ..) if reading => Piece::Later("reading", READING.to_owned()),
            ("complete", ..) if view.state == "unreachable" => {
                Piece::Later("unreachable", NO_CHAIN.to_owned())
            }
            ("complete", ..) => Piece::Unclaimed,
            (state, words, _) => Piece::Later(state, words),
        }
    }
}

/// Whether `row` was claimed. Err: not a random collection, or none on this network.
pub fn piece_state(
    data_dir: &Path,
    cfg: &NetworkConfig,
    config: &str,
    row: u32,
) -> Result<Piece, String> {
    look(data_dir, cfg, config, PRESS_WITHIN).map(|(view, reading)| piece_in(&view, reading, row))
}

/// How a claim of this wallet stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub row: Option<u32>,
    /// "drawn", "drawing", "reading" or "unreachable".
    pub state: &'static str,
    /// The row can't change any more.
    pub settled: bool,
    /// A read is under way, so this may be about to change.
    pub reading: bool,
    /// The claim's block (0: not known).
    pub block: u64,
}

fn place_in(view: &View, reading: bool, number: u64) -> Place {
    let at = number.checked_sub(1).and_then(|n| usize::try_from(n).ok());
    let row = at.and_then(|i| view.rows.get(i)).copied();
    let state = match standing(view, reading).0 {
        _ if row.is_some() => "drawn",
        // The chain counts fewer claims just now: this one's block was replaced.
        "complete" if reading => "reading",
        "complete" => "drawing",
        other => other,
    };
    Place {
        row,
        state,
        settled: row.is_some() && at.is_some_and(|i| i < view.settled),
        reading,
        block: at.and_then(|i| view.claims.get(i)).copied().unwrap_or(0),
    }
}

/// Where claim `number` stands.
pub fn place(data_dir: &Path, cfg: &NetworkConfig, config: &str, number: u64) -> Place {
    look(data_dir, cfg, config, ANSWER_WITHIN).map_or(
        Place {
            row: None,
            state: "unreachable",
            settled: false,
            reading: false,
            block: 0,
        },
        |(view, reading)| place_in(&view, reading, number),
    )
}

/// Starts reading a collection that is about to be shown.
pub fn warm(data_dir: &Path, cfg: &NetworkConfig, config: &str) {
    let _ = look(data_dir, cfg, config, Duration::ZERO);
}

/// The row of a claim that just landed, waiting for its draw until `within`. None: not drawn by
/// then, or not readable.
pub fn row_soon(
    data_dir: &Path,
    cfg: &NetworkConfig,
    config: &str,
    number: u64,
    within: Duration,
) -> Option<u32> {
    let until = Instant::now() + within;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let (view, _) = look(data_dir, cfg, config, left.min(ANSWER_WITHIN)).ok()?;
        let at = usize::try_from(number.checked_sub(1)?).ok()?;
        if let Some(row) = view.rows.get(at) {
            return Some(*row);
        }
        if left.is_zero() {
            return None;
        }
        std::thread::sleep(left.min(Duration::from_secs(1)));
    }
}

#[cfg(test)]
#[path = "draws_tests.rs"]
mod tests;
