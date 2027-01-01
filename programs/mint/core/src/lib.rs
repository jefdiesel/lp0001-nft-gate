// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared wire types, initializer-bound PDA derivations, and NFT wire codecs for the
//! Logos Pioneers mint program.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{account::AccountId, program::PdaSeed};

/// State version byte for [`MintState`].
pub const MINT_STATE_VERSION: u8 = 1;

/// Default supply passed to `NewDefinition` for Logos Pioneers: 11,112 total units
/// (the master keeps 1 unit; 11,111 copies are claimable).
pub const DEFAULT_PIONEERS_SUPPLY: u128 = 11_112;
/// Number of claimable Logos Pioneers copies (`DEFAULT_PIONEERS_SUPPLY - 1`).
pub const DEFAULT_PIONEERS_COPIES: u128 = 11_111;

/// Logos Pioneers ChunkTech art CID URI (59 bytes; Logos reference NFT `MAX_URI_LEN` is 256).
pub const PIONEERS_ART_URI: &str = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw";

/// PDA seed domain prefixes for the mint program.
pub const DOMAIN_MINT_CONFIG: &[u8] = b"lp0001/pioneers/mint/config/v1:";
pub const DOMAIN_MINT_DEFINITION: &[u8] = b"lp0001/pioneers/mint/definition/v1:";
pub const DOMAIN_MINT_MASTER: &[u8] = b"lp0001/pioneers/mint/master/v1:";
/// Per-copy record PDA domain (mint v2): which copy number a holding received.
pub const DOMAIN_MINT_COPY: &[u8] = b"lp0001/pioneers/mint/copy/v1:";

/// State version byte for [`CopyRecord`].
pub const COPY_RECORD_VERSION: u8 = 1;

// ---------------------------------------------------------------------------------------------
// Deploy-constant parsing & SHA-256 helpers
// ---------------------------------------------------------------------------------------------

/// Parses a 64-hex-character deploy constant into 32 bytes, or returns `fallback` if `None`.
#[must_use]
pub const fn deploy_constant_bytes32(hex_opt: Option<&str>, fallback: [u8; 32]) -> [u8; 32] {
    let Some(hex) = hex_opt else {
        return fallback;
    };
    let bytes = hex.as_bytes();
    assert!(bytes.len() == 64, "deploy constant must be 64 hex chars");
    let mut out = [0_u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = (hex_nibble(bytes[i * 2]) << 4) | hex_nibble(bytes[i * 2 + 1]);
        i += 1;
    }
    out
}

const fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => panic!("invalid hex digit in deploy constant"),
    }
}

/// Computes SHA-256 over the concatenation of `parts` using `risc0_zkvm::sha`.
#[must_use]
pub fn sha256_parts(parts: &[&[u8]]) -> [u8; 32] {
    use risc0_zkvm::sha::{Impl, Sha256 as _};
    let mut buf = Vec::with_capacity(parts.iter().map(|p| p.len()).sum());
    for part in parts {
        buf.extend_from_slice(part);
    }
    let digest = Impl::hash_bytes(&buf);
    let mut out = [0_u8; 32];
    out.copy_from_slice(digest.as_bytes());
    out
}

// ---------------------------------------------------------------------------------------------
// Initializer-bound PDA derivations for the mint program
// ---------------------------------------------------------------------------------------------

/// Config PDA seed bound to `(salt, staging)` so nobody can front-run `Init` for our salt.
#[must_use]
pub fn config_seed(salt: &[u8; 32], staging: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_MINT_CONFIG, salt, staging.value()]))
}

/// NFT definition PDA seed bound to `(salt, staging)`.
#[must_use]
pub fn definition_seed(salt: &[u8; 32], staging: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[
        DOMAIN_MINT_DEFINITION,
        salt,
        staging.value(),
    ]))
}

/// NFT master PDA seed bound to `(salt, staging)`.
#[must_use]
pub fn master_seed(salt: &[u8; 32], staging: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_MINT_MASTER, salt, staging.value()]))
}

/// Config PDA account under `mint_program` for `(salt, staging)`.
#[must_use]
pub fn config_pda(mint_program: &AccountId, salt: &[u8; 32], staging: &AccountId) -> AccountId {
    AccountId::for_public_pda(mint_program, &config_seed(salt, staging))
}

/// Collection (`Definition`) PDA account under `mint_program` for `(salt, staging)`.
#[must_use]
pub fn definition_pda(mint_program: &AccountId, salt: &[u8; 32], staging: &AccountId) -> AccountId {
    AccountId::for_public_pda(mint_program, &definition_seed(salt, staging))
}

/// Program-owned NFT master PDA account under `mint_program` for `(salt, staging)`.
#[must_use]
pub fn master_pda(mint_program: &AccountId, salt: &[u8; 32], staging: &AccountId) -> AccountId {
    AccountId::for_public_pda(mint_program, &master_seed(salt, staging))
}

/// Copy record PDA seed: one record per `(config, holding)`.
#[must_use]
pub fn copy_seed(config: &AccountId, holding: &AccountId) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[
        DOMAIN_MINT_COPY,
        config.value(),
        holding.value(),
    ]))
}

/// Copy record PDA account under `mint_program` for the copy `holding` claimed from `config`.
#[must_use]
pub fn copy_pda(mint_program: &AccountId, config: &AccountId, holding: &AccountId) -> AccountId {
    AccountId::for_public_pda(mint_program, &copy_seed(config, holding))
}

// ---------------------------------------------------------------------------------------------
// Minimal wire codecs for Logos's reference NFT program (`lez-programs` @ 1a549ea9)
// ---------------------------------------------------------------------------------------------

pub mod nft_wire {
    use super::*;

    /// Maximum NFT name length in UTF-8 bytes (from `nft_core::MAX_NAME_LEN`).
    pub const MAX_NAME_LEN: usize = 64;
    /// Maximum NFT metadata URI length in UTF-8 bytes (from `nft_core::MAX_URI_LEN`).
    pub const MAX_URI_LEN: usize = 256;
    /// Maximum NFT metadata creators length in UTF-8 bytes (from `nft_core::MAX_CREATORS_LEN`).
    pub const MAX_CREATORS_LEN: usize = 256;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum MetadataStandard {
        Simple,
        Expanded,
    }

    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub struct NftMetadata {
        pub standard: MetadataStandard,
        pub uri: String,
        pub creators: String,
    }

    /// Exact wire-compatible mirror of `nft_core::Message`.
    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum NftMessage {
        NewDefinition {
            name: String,
            printable_supply: u128,
            metadata: NftMetadata,
            master: AccountId,
        },
        InitializeHolding {
            definition: AccountId,
        },
        Transfer {
            to: AccountId,
        },
        PrintNft {
            to: AccountId,
        },
        Burn {
            amount: u128,
        },
        ReadState,
    }
}

// ---------------------------------------------------------------------------------------------
// Mint program state and messages
// ---------------------------------------------------------------------------------------------

/// Immutable configuration + `minted` counter stored at `config_pda(mint_program, salt, staging)`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct MintState {
    pub version: u8,
    pub salt: [u8; 32],
    pub staging: AccountId,
    pub definition: AccountId,
    pub master: AccountId,
    pub price: u128,
    pub treasury: AccountId,
    pub name: String,
    pub uri: String,
    pub supply: u128,
    pub minted: u64,
}

impl MintState {
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        Some(borsh::from_slice(bytes).expect("mint actor state must decode"))
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// Which copy number a holding received (mint v2), stored at `copy_pda(config, holding)` when
/// the copy is printed. A copy later moved to another account keeps its record here, under the
/// holding it was first printed to.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct CopyRecord {
    pub version: u8,
    pub config: AccountId,
    pub holding: AccountId,
    /// 1-based: the collection's `minted` count right after this claim.
    pub number: u64,
}

impl CopyRecord {
    #[must_use]
    /// `None` for an empty account, bytes that don't decode, or another record version:
    /// apps read these from chain and must not crash on a bad account.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        borsh::from_slice::<Self>(bytes)
            .ok()
            .filter(|r| r.version == COPY_RECORD_VERSION)
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintMessage {
    /// Root call on an authorized staging public account. Admits `config_pda(salt, staging)`,
    /// creates the collection `definition_pda(salt, staging)`, initializes `master_pda(salt, staging)`,
    /// and transfers master custody from `staging` to `master_pda` in one atomic transaction.
    Init {
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
    },
    /// Root call on `config_pda`. Transfers `price` native LEZ from `payer` to `treasury` (only
    /// when `price > 0`), optionally initializes `to`'s NFT holding when `Actor(to, NFT_PROGRAM)`'s
    /// grant is supplied (enabling 1-tx private claims for brand-new accounts), and prints one copy
    /// from `master_pda` to `to`, atomically. Claims stay open until the NFT master's supply runs out.
    Claim { payer: AccountId, to: AccountId },
}

/// Internal messages sent only between actors of the mint program.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintInternal {
    InitConfig {
        staging: AccountId,
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
    },
    /// Sent by `claim_root` from the config actor to `copy_pda(config, holding)` (mint v2).
    RecordCopy { holding: AccountId, number: u64 },
}

// ---------------------------------------------------------------------------------------------
// Mint v3: a collection may name a minter, the only account that can claim from it
// ---------------------------------------------------------------------------------------------
//
// Everything for v3 sits below the v1/v2 items, so their source lines (and the panic locations
// built into the v2 image) do not move.

/// State version byte for [`MintStateV3`] (mint v3). v1 and v2 configs carry
/// [`MINT_STATE_VERSION`], so the first byte tells the layouts apart.
pub const MINT_STATE_V3_VERSION: u8 = 3;
/// Longest mint v3 collection description, in UTF-8 bytes.
pub const MAX_DESCRIPTION_LEN: usize = 280;

/// Mint v3 configuration, stored at `config_pda(mint_program, salt, staging)` of the v3 program.
/// The fields up to `minted` are laid out as in [`MintState`]; `minter` and `description`
/// follow. `version` is [`MINT_STATE_V3_VERSION`], so v1/v2 decoders refuse it instead of
/// misreading it.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct MintStateV3 {
    pub version: u8,
    pub salt: [u8; 32],
    pub staging: AccountId,
    pub definition: AccountId,
    pub master: AccountId,
    pub price: u128,
    pub treasury: AccountId,
    pub name: String,
    pub uri: String,
    pub supply: u128,
    pub minted: u64,
    /// `Some(m)`: only `Claim { payer: m, .. }` in a transaction `m` signs is accepted (the
    /// minter prints copies to the accounts it chooses). `None`: anyone claims, as in v2.
    pub minter: Option<AccountId>,
    /// Plain text about the collection, at most [`MAX_DESCRIPTION_LEN`] bytes; may be empty.
    pub description: String,
}

impl MintStateV3 {
    /// `None` for an empty account, bytes that don't decode, or another state version.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        borsh::from_slice::<Self>(bytes)
            .ok()
            .filter(|s| s.version == MINT_STATE_V3_VERSION)
    }

    /// Reads a config of any mint program version: a v3 state as is, a v1/v2 state with no
    /// minter and no description. `None` for an empty account or bytes that are neither.
    #[must_use]
    pub fn decode_any(bytes: &[u8]) -> Option<Self> {
        match bytes.first() {
            Some(&MINT_STATE_V3_VERSION) => Self::decode(bytes),
            Some(&MINT_STATE_VERSION) => borsh::from_slice::<MintState>(bytes)
                .ok()
                .map(Self::from_v1),
            _ => None,
        }
    }

    /// A v1/v2 config as a v3 one: no minter, no description, its own version byte kept.
    #[must_use]
    pub fn from_v1(s: MintState) -> Self {
        Self {
            version: s.version,
            salt: s.salt,
            staging: s.staging,
            definition: s.definition,
            master: s.master,
            price: s.price,
            treasury: s.treasury,
            name: s.name,
            uri: s.uri,
            supply: s.supply,
            minted: s.minted,
            minter: None,
            description: String::new(),
        }
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// Root messages of the mint v3 program. `Claim` has the same wire bytes as
/// [`MintMessage::Claim`]; `Init` adds `minter` and `description` after `treasury`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintMessageV3 {
    /// As [`MintMessage::Init`], plus the collection's `minter` and `description`.
    Init {
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
        minter: Option<AccountId>,
        description: String,
    },
    /// As [`MintMessage::Claim`]. When the config names a minter, refused unless
    /// `payer == minter` and the transaction carries the minter's grant over its native balance
    /// (`Actor::native_balance(minter)` declared as a signer, which only the minter's signature
    /// gives).
    Claim { payer: AccountId, to: AccountId },
}

/// Internal messages sent only between actors of the mint v3 program.
// A wire type decoded once per message; boxing `InitConfig` would only add an allocation.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintInternalV3 {
    InitConfig {
        staging: AccountId,
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
        minter: Option<AccountId>,
        description: String,
    },
    /// Sent by the v3 claim from the config actor to `copy_pda(config, holding)`.
    RecordCopy { holding: AccountId, number: u64 },
}

// ---------------------------------------------------------------------------------------------
// Mint v4: the minter writes a note on each copy
// ---------------------------------------------------------------------------------------------
//
// Below the v3 items for the same reason v3 sits below v2: no earlier line moves. A v4 config is
// a [`MintStateV3`] (same layout, same version byte); only the claim and the copy record differ.

/// State version byte for [`CopyRecordV2`] (mint v4).
pub const COPY_RECORD_V2_VERSION: u8 = 2;
/// Longest note on a copy, in bytes.
pub const MAX_NOTE_LEN: usize = 1024;

/// A mint v4 copy's record, stored at `copy_pda(config, holding)` when the copy is printed and
/// never changed after. The fields up to `number` are laid out as in [`CopyRecord`].
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct CopyRecordV2 {
    pub version: u8,
    pub config: AccountId,
    pub holding: AccountId,
    /// 1-based: the collection's `minted` count right after this claim.
    pub number: u64,
    /// What the minter wrote about this copy, at most [`MAX_NOTE_LEN`] bytes. The program gives
    /// it no meaning; readers must treat it as untrusted bytes. Empty without a minter.
    pub note: Vec<u8>,
}

impl CopyRecordV2 {
    /// `None` for an empty account, bytes that don't decode, or another record version.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        borsh::from_slice::<Self>(bytes)
            .ok()
            .filter(|r| r.version == COPY_RECORD_V2_VERSION)
    }

    /// Reads a copy record of any mint program version: a v2/v3 record has an empty note.
    #[must_use]
    pub fn decode_any(bytes: &[u8]) -> Option<Self> {
        match bytes.first() {
            Some(&COPY_RECORD_V2_VERSION) => Self::decode(bytes),
            Some(&COPY_RECORD_VERSION) => CopyRecord::decode(bytes).map(|r| Self {
                version: r.version,
                config: r.config,
                holding: r.holding,
                number: r.number,
                note: Vec::new(),
            }),
            _ => None,
        }
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// Root messages of the mint v4 program. `Init` has the same wire bytes as
/// [`MintMessageV3::Init`]; `Claim` adds `note` after `to`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintMessageV4 {
    /// As [`MintMessageV3::Init`].
    Init {
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
        minter: Option<AccountId>,
        description: String,
    },
    /// As [`MintMessageV3::Claim`], plus the `note` kept in the copy's record. Refused when the
    /// note is over [`MAX_NOTE_LEN`] bytes, or not empty in a collection with no minter.
    Claim {
        payer: AccountId,
        to: AccountId,
        note: Vec<u8>,
    },
}

/// Internal messages sent only between actors of the mint v4 program.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum MintInternalV4 {
    InitConfig {
        staging: AccountId,
        salt: [u8; 32],
        name: String,
        printable_supply: u128,
        metadata: nft_wire::NftMetadata,
        price: u128,
        treasury: AccountId,
        minter: Option<AccountId>,
        description: String,
    },
    /// Sent by the v4 claim from the config actor to `copy_pda(config, holding)`.
    RecordCopy {
        holding: AccountId,
        number: u64,
        note: Vec<u8>,
    },
}

// ---------------------------------------------------------------------------------------------
// Mint v5: each copy is made from a prompt, and nobody else can have the same words
// ---------------------------------------------------------------------------------------------
//
// Below the v4 items, so no earlier line moves. `Init`, the config, the claim's bytes and the copy
// record are v4's; the claim's `note` is the prompt as typed. A v5 claim also takes the account of
// the prompt's words, so a second claim of the same ones finds it taken.

/// Longest prompt of a mint v5 copy, in bytes.
pub const MAX_PROMPT_LEN: usize = 120;
/// State version byte for [`WordsRecord`].
pub const WORDS_RECORD_VERSION: u8 = 1;
const DOMAIN_MINT_WORDS: &[u8] = b"lp0001/pioneers/mint/words/v1:";

/// The words of a prompt: lower case, `a` to `z`, with single spaces. An apostrophe is dropped, `3d`
/// is `threed`, 0 to 3 are `no`, `one`, `two`, `three`, and anything else is a space. Prompts with
/// the same words are the same copy. The rules are the Zombies font's own (its app has the same
/// function and the same test cases).
#[must_use]
pub fn prompt_words(prompt: &[u8]) -> Vec<u8> {
    let text: Vec<u8> = prompt
        .iter()
        .filter(|b| **b != b'\'')
        .map(u8::to_ascii_lowercase)
        .collect();
    let in_word = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    let mut spaced = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == b'3' && !(i > 0 && in_word(text.get(i - 1))) {
            let mut j = i + 1;
            while text.get(j) == Some(&b' ') {
                j += 1;
            }
            if text.get(j) == Some(&b'-') {
                j += 1;
            }
            if text.get(j) == Some(&b'd') && !in_word(text.get(j + 1)) {
                spaced.extend_from_slice(b"threed");
                i = j + 1;
                continue;
            }
        }
        match text[i] {
            b'0' => spaced.extend_from_slice(b" no "),
            b'1' => spaced.extend_from_slice(b" one "),
            b'2' => spaced.extend_from_slice(b" two "),
            b'3' => spaced.extend_from_slice(b" three "),
            b if b.is_ascii_lowercase() => spaced.push(b),
            _ => spaced.push(b' '),
        }
        i += 1;
    }
    let words: Vec<&[u8]> = spaced
        .split(|b| *b == b' ')
        .filter(|w| !w.is_empty())
        .collect();
    words.join(&b' ')
}

/// The words of a prompt a v5 copy can have: 1 to [`MAX_PROMPT_LEN`] bytes of printable ASCII with
/// at least one word in it. `None` otherwise.
#[must_use]
pub fn mintable_words(prompt: &[u8]) -> Option<Vec<u8>> {
    if prompt.len() > MAX_PROMPT_LEN || !prompt.iter().all(|b| (b' '..=b'~').contains(b)) {
        return None;
    }
    Some(prompt_words(prompt)).filter(|words| !words.is_empty())
}

/// Words PDA seed: one account per `(config, words)`.
#[must_use]
pub fn words_seed(config: &AccountId, words: &[u8]) -> PdaSeed {
    PdaSeed::new(sha256_parts(&[DOMAIN_MINT_WORDS, config.value(), words]))
}

/// Words PDA account under `mint_program`: taken once a copy of `config` has these words.
#[must_use]
pub fn words_pda(mint_program: &AccountId, config: &AccountId, words: &[u8]) -> AccountId {
    AccountId::for_public_pda(mint_program, &words_seed(config, words))
}

/// Who has these words, stored at `words_pda(config, words)` by the claim and never changed
/// after. `holding` is where the copy was printed; it may have been sent on since.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct WordsRecord {
    pub version: u8,
    pub config: AccountId,
    pub holding: AccountId,
    /// The copy's number, as in its [`CopyRecordV2`].
    pub number: u64,
}

impl WordsRecord {
    /// `None` for an empty account, bytes that don't decode, or another record version.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        borsh::from_slice::<Self>(bytes)
            .ok()
            .filter(|r| r.version == WORDS_RECORD_VERSION)
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// The one internal message mint v5 adds to [`MintInternalV4`]'s, whose first bytes are 0 and 1.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
#[borsh(use_discriminant = true)]
#[repr(u8)]
pub enum MintInternalV5 {
    /// Sent by the v5 claim from the config actor to `words_pda(config, words)`.
    TakeWords {
        holding: AccountId,
        number: u64,
        words: Vec<u8>,
    } = 2,
}

// ---------------------------------------------------------------------------------------------
// Mint v6: random copies, allowlist, limit per wallet, price (format: programs/mint/V6.md)
// ---------------------------------------------------------------------------------------------
//
// In their own files, so no earlier line moves.

pub mod draw;
pub mod v6;
