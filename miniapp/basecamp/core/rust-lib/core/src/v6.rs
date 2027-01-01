// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mint v6 as readers need it: its accounts, and the draw that gives each claim a row of the
//! collection's table. Everything here follows `programs/mint/V6.md`; no other file of the core
//! knows the format. Checked against `programs/mint/vectors/draw-v1.json`.

use sha2::{Digest, Sha256};

use crate::collections::{derive_pda, read_exact, read_str};

const DOMAIN_CONFIG: &[u8] = b"lp0001/pioneers/mint/config/v1:";
const DOMAIN_DRAWS: &[u8] = b"lp0001/pioneers/mint/draws/v1:";
const DOMAIN_DRAW: &[u8] = b"lez-draw/v1";
const STATE_VERSION: u8 = 6;
const PAGE_VERSION: u8 = 1;
/// Claims one draws page keeps.
pub const PAGE_LEN: u64 = 128;
/// The most copies the program takes.
pub const MAX_COPIES: u128 = 1_000_000;
/// The bytes at the start of a block a reader needs.
pub const BLOCK_HEAD: usize = 80;
/// The last byte of a block that can't be replaced any more.
pub const BLOCK_FINAL: u8 = 2;

/// drand quicknet, fixed by the program's format.
pub const DRAND_CHAIN: &str = "52db9ba70e0cc0f6eaf7803dd07447a1f5477735fd3f661792ba94600c84e971";
const DRAND_KEY: &str = "83cf0f2896adee7eb8b5f01fcad3912212c437e0073e911fb90022d3e760183c8c4b450b6a0a6c3ac6a5776a2d1064510d1fec758c921cc22b0e17e63aaf4bcb5ed66304de9cf809bd274ca73bab4af5a6e9c76a4bc09e76eae8991ef5ece45a";
const DRAND_GENESIS_MS: u64 = 1_692_803_367_000;
const DRAND_PERIOD_MS: u64 = 3_000;
/// The round comes out at least this long after the block's timestamp.
const DRAW_DELAY_MS: u64 = 30_000;

/// A v6 collection's config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub definition: String,
    pub master: String,
    pub treasury: String,
    pub price: u128,
    pub name: String,
    pub uri: String,
    pub supply: u128,
    pub minted: u64,
    pub description: String,
    pub allowlist: bool,
    pub wallet_limit: u32,
}

impl Config {
    #[must_use]
    pub fn copies(&self) -> u64 {
        u64::try_from(self.supply.saturating_sub(1)).unwrap_or(0)
    }
}

/// Reads the state of `config` under the v6 `program`, and checks that it is that program's own
/// account for it.
pub fn decode_config(bytes: &[u8], program: &str, config: &str) -> Result<Config, String> {
    let mut pos = 0;
    let p = &mut pos;
    if read_exact(bytes, p, 1, "version")?[0] != STATE_VERSION {
        return Err("This isn't a mint v6 collection.".to_owned());
    }
    let key = |raw: &[u8]| bs58::encode(raw).into_string();
    let salt = read_exact(bytes, p, 32, "salt")?.to_vec();
    let staging = read_exact(bytes, p, 32, "staging")?.to_vec();
    let definition = key(read_exact(bytes, p, 32, "definition")?);
    let master = key(read_exact(bytes, p, 32, "master")?);
    let price = u128::from_le_bytes(read_exact(bytes, p, 16, "price")?.try_into().expect("16"));
    let treasury = key(read_exact(bytes, p, 32, "treasury")?);
    let name = read_str(bytes, p, 64, "name")?;
    let uri = read_str(bytes, p, 256, "uri")?;
    let supply = u128::from_le_bytes(read_exact(bytes, p, 16, "supply")?.try_into().expect("16"));
    let minted = u64::from_le_bytes(read_exact(bytes, p, 8, "minted")?.try_into().expect("8"));
    let description = read_str(bytes, p, 280, "description")?;
    let allowlist = match read_exact(bytes, p, 1, "allowlist")?[0] {
        0 => false,
        1 => {
            read_exact(bytes, p, 32, "allowlist")?;
            true
        }
        _ => return Err("The collection's allowlist doesn't read.".to_owned()),
    };
    let wallet_limit = u32::from_le_bytes(
        read_exact(bytes, p, 4, "wallet limit")?
            .try_into()
            .expect("4"),
    );
    if *p != bytes.len() {
        return Err("The collection's config has bytes left over.".to_owned());
    }
    if derive_pda(
        &raw_id(program)?,
        &sha256(&[DOMAIN_CONFIG, &salt, &staging]),
    ) != config
    {
        return Err("This isn't a mint v6 collection.".to_owned());
    }
    if !(2..=MAX_COPIES + 1).contains(&supply) || u128::from(minted) >= supply {
        return Err("The collection's number of copies doesn't add up.".to_owned());
    }
    Ok(Config {
        definition,
        master,
        treasury,
        price,
        name,
        uri,
        supply,
        minted,
        description,
        allowlist,
        wallet_limit,
    })
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

fn raw_id(text: &str) -> Result<[u8; 32], String> {
    bs58::decode(text.trim())
        .into_vec()
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| "That isn't an account.".to_owned())
}

/// The account of a collection's draws page (page 0 has claims 1 to 128).
pub fn draws_pda(program: &str, config: &str, page: u32) -> Result<String, String> {
    let seed = sha256(&[DOMAIN_DRAWS, &raw_id(config)?, &page.to_le_bytes()]);
    Ok(derive_pda(&raw_id(program)?, &seed))
}

/// The block of each claim a draws page keeps.
pub fn decode_page(bytes: &[u8], config: &str, page: u32) -> Result<Vec<u64>, String> {
    let bad = || "A draws page of this collection doesn't read.".to_owned();
    let head = bytes.get(..41).ok_or_else(bad)?;
    let count = u32::from_le_bytes(head[37..41].try_into().expect("4")) as usize;
    if head[0] != PAGE_VERSION
        || head[1..33] != raw_id(config)?
        || head[33..37] != page.to_le_bytes()
        || count as u64 > PAGE_LEN
        || bytes.len() != 41 + 8 * count
    {
        return Err(bad());
    }
    Ok(bytes[41..]
        .chunks_exact(8)
        .map(|b| u64::from_le_bytes(b.try_into().expect("8")))
        .collect())
}

/// What the draw uses of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub hash: [u8; 32],
    pub timestamp_ms: u64,
}

/// Reads the start of block `id`. An answer for another block is an error.
pub fn decode_block(head: &[u8], id: u64) -> Result<Block, String> {
    let head = head
        .get(..BLOCK_HEAD)
        .filter(|h| h[..8] == id.to_le_bytes())
        .ok_or_else(|| format!("The network's answer for block {id} doesn't read."))?;
    Ok(Block {
        hash: head[40..72].try_into().expect("32"),
        timestamp_ms: u64::from_le_bytes(head[72..80].try_into().expect("8")),
    })
}

/// The first drand round at or after 30 s past a block's timestamp.
#[must_use]
pub fn round_for(timestamp_ms: u64) -> u64 {
    timestamp_ms
        .saturating_add(DRAW_DELAY_MS)
        .saturating_sub(DRAND_GENESIS_MS)
        .div_ceil(DRAND_PERIOD_MS)
        + 1
}

/// When `round` comes out, in ms.
#[must_use]
pub fn round_out_ms(round: u64) -> u64 {
    DRAND_GENESIS_MS.saturating_add(round.saturating_sub(1).saturating_mul(DRAND_PERIOD_MS))
}

/// Whether `signature` is drand quicknet's own for `round`.
#[must_use]
pub fn round_is_real(round: u64, signature: &[u8; 48]) -> bool {
    use drand_verify::{G2PubkeyRfc, Pubkey as _};
    static KEY: std::sync::OnceLock<Option<G2PubkeyRfc>> = std::sync::OnceLock::new();
    KEY.get_or_init(|| {
        let raw: [u8; 96] = hex::decode(DRAND_KEY).ok()?.try_into().ok()?;
        G2PubkeyRfc::from_fixed(raw).ok()
    })
    .as_ref()
    .is_some_and(|key| matches!(key.verify(round, b"", signature), Ok(true)))
}

/// Deals the rows of a collection, one claim after another.
pub struct Deal {
    config: [u8; 32],
    pool: Vec<u32>,
    next: u64,
}

impl Deal {
    pub fn new(config: &str, copies: u64) -> Result<Self, String> {
        let copies = u32::try_from(copies)
            .ok()
            .filter(|n| u128::from(*n) <= MAX_COPIES)
            .ok_or_else(|| "The collection has too many copies.".to_owned())?;
        Ok(Self {
            config: raw_id(config)?,
            pool: (0..copies).collect(),
            next: 1,
        })
    }

    /// The row of the next claim, from its block's hash and its round's checked signature. None:
    /// every row is dealt.
    pub fn row(&mut self, block_hash: &[u8; 32], signature: &[u8; 48]) -> Option<u32> {
        let left = self.pool.len() as u64;
        if left == 0 {
            return None;
        }
        let mut seed = sha256(&[
            DOMAIN_DRAW,
            &self.config,
            &self.next.to_le_bytes(),
            block_hash,
            &sha256(&[signature]),
        ]);
        let limit = (1_u64 << 32) / left * left;
        let word = loop {
            let found = seed
                .chunks_exact(4)
                .map(|w| u64::from(u32::from_le_bytes(w.try_into().expect("4"))))
                .find(|w| *w < limit);
            match found {
                Some(w) => break w,
                None => seed = sha256(&[&seed]),
            }
        };
        self.next += 1;
        Some(self.pool.swap_remove((word % left) as usize))
    }
}
