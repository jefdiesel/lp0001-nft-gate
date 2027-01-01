// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mint v6 tests: each refusal, each option alone and together, the block kept for each claim, and
//! the draw against `vectors/draw-v1.json`.

use std::collections::BTreeSet;

use clock_core::{ClockAccountData, Message as ClockTick, Reply, CLOCK_PROGRAM_ACCOUNT_ID};
use lee_core::{
    account::{AccountId, Actor, ActorState},
    execution_state::Authority,
    program::{ReceiveInput, Response, SyncMessage, Transition},
};
use mint_core::{
    config_pda, copy_pda, definition_pda,
    draw::{drand_randomness, drand_round, row, rows, ClaimDraw},
    master_pda,
    nft_wire::{MetadataStandard, NftMetadata},
    v6::{
        allow_leaf, allow_root, allowlist_proof, allowlist_root, clock_actor, draws_page_of,
        draws_pda, wallet_pda, ClockMessage, ClockReply, DrawsPage, InitV6, MintInternalV6,
        MintMessageV6, MintStateV6, WalletRecord, DRAWS_PER_PAGE,
    },
    CopyRecordV2, MintState, MintStateV3,
};
use nft_core::{NftCopy, NftState};

use crate::{
    mint::NFT_PROGRAM,
    mint_v6,
    tests::{TestChain, ATTACKER, BUYER, MINT_PROGRAM, SALT, STAGING, TREASURY},
};

/// LEZ v0.4.1's clock program, as in its `lez/programs/clock/src/main.rs` (a binary, so it can't be
/// called from here).
pub(crate) fn clock_program(input: &ReceiveInput) -> Response {
    assert_eq!(input.receiver.account_id, CLOCK_PROGRAM_ACCOUNT_ID);
    let clock = ClockAccountData::from_bytes(&input.pre_state);
    let send_back = |reply: Reply| {
        let sender = input.from.expect("a root call cannot read the clock");
        Response::keep_state().send(SyncMessage::new(sender, &reply).with_lent_grant(input))
    };
    match borsh::from_slice(&input.message).unwrap() {
        ClockTick::Tick {
            timestamp,
            block_id,
        } => {
            assert_eq!(clock.block_id.checked_add(1), Some(block_id));
            Response::set_state(
                ClockAccountData {
                    block_id,
                    timestamp,
                }
                .to_bytes(),
            )
        }
        ClockTick::ReadBlockId { granularity } => send_back(Reply::BlockId(
            clock.block_id - clock.block_id % granularity,
        )),
        ClockTick::ReadTimestamp { granularity } => send_back(Reply::Timestamp(
            clock.timestamp - clock.timestamp % granularity,
        )),
    }
}

/// With `MINT_MEASURE_DIR` set, keeps what each program was given and answered in the measured
/// claims, so the built programs can be run on the same input (their cycles are a claim's gas).
pub(crate) fn save_for_measuring(transition: &Transition) {
    let Some(name) = MEASURING.with_borrow(|name| name.clone()) else {
        return;
    };
    let Ok(dir) = std::env::var("MINT_MEASURE_DIR") else {
        return;
    };
    let program = transition.input.receiver.program_account_id;
    let program = match program {
        MINT_PROGRAM => "mint",
        NFT_PROGRAM => "nft",
        _ => "clock",
    };
    let step = std::fs::read_dir(&dir).unwrap().count();
    let bytes = borsh::to_vec(&(
        borsh::to_vec(&transition.input).unwrap(),
        borsh::to_vec(transition).unwrap(),
    ))
    .unwrap();
    std::fs::write(format!("{dir}/{name}.{step:03}.{program}"), bytes).unwrap();
}

thread_local! {
    static MEASURING: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn measured(name: &str, run: impl FnOnce() -> Result<(), String>) {
    MEASURING.set(Some(name.to_owned()));
    run().unwrap();
    MEASURING.set(None);
}

/// The claims a gas limit has to cover: the plainest, and the heaviest there can be.
#[test]
fn v6_the_lightest_and_heaviest_claims_work() {
    let mut chain = started(&open(10));
    let first = Claim::new(&chain, BUYER, BUYER);
    measured("lightest", || first.send(&mut chain));

    let skull_size = |mut init: InitV6| {
        init.name = "n".repeat(64);
        init.metadata.uri = "u".repeat(256);
        init.metadata.creators = "c".repeat(256);
        init.description = "d".repeat(280);
        init
    };
    for (name, listed) in [("open-full-page", false), ("heaviest", true)] {
        let mut init = skull_size(open(300));
        let proof: Vec<[u8; 32]> = (0..32).map(|n| [n * 7 + 1; 32]).collect();
        if listed {
            init.price = 1;
            init.allowlist = Some(allow_root(&BUYER, 999, &proof));
            init.wallet_limit = 998;
        }
        let mut chain = started(&init);
        chain.fund(BUYER, 1_000);
        for n in 1..=128 {
            let mut claim = Claim::new(&chain, BUYER, person(n));
            if listed {
                (claim.allowance, claim.proof) = (999, proof.clone());
            }
            if n == 128 {
                measured(name, || claim.send(&mut chain));
            } else {
                claim.send(&mut chain).unwrap();
            }
        }
        assert_eq!(page(&chain, 0).unwrap().blocks.len(), 128);
    }
}

/// The block the chain starts with already applied.
const LAST_BLOCK: u64 = 38_000;

fn new_chain() -> TestChain {
    let mut chain = TestChain::new_v6();
    set_clock(&mut chain, LAST_BLOCK);
    chain
}

fn set_clock(chain: &mut TestChain, block_id: u64) {
    chain
        .accounts
        .entry(CLOCK_PROGRAM_ACCOUNT_ID)
        .or_default()
        .set_actor_state(
            clock_core::clock_account_id(),
            ClockAccountData {
                block_id,
                timestamp: block_id * 60_000,
            }
            .to_bytes()
            .into(),
        );
    chain.admitted.insert(CLOCK_PROGRAM_ACCOUNT_ID);
}

/// Block `id`: its transactions, then the clock's tick, last as in every LEZ block.
fn block<T>(chain: &mut TestChain, id: u64, transactions: impl FnOnce(&mut TestChain) -> T) -> T {
    let result = transactions(chain);
    chain
        .run_public_tx(
            clock_core::clock_actor(),
            &ClockTick::Tick {
                timestamp: id * 60_000,
                block_id: id,
            },
            vec![(clock_core::clock_actor(), Authority::None)],
            vec![],
        )
        .expect("the clock ticks to this block");
    result
}

fn cfg() -> AccountId {
    config_pda(&MINT_PROGRAM, &SALT, &STAGING)
}
fn def() -> AccountId {
    definition_pda(&MINT_PROGRAM, &SALT, &STAGING)
}
fn mstr() -> AccountId {
    master_pda(&MINT_PROGRAM, &SALT, &STAGING)
}
fn mint_actor(account: AccountId) -> Actor {
    Actor::new(account, MINT_PROGRAM)
}
fn person(n: u64) -> AccountId {
    let mut id = [0xA5; 32];
    id[..8].copy_from_slice(&n.to_le_bytes());
    AccountId::new(id)
}

/// An open, free collection with no limit.
fn open(copies: u128) -> InitV6 {
    InitV6 {
        salt: SALT,
        name: "Skulls".to_owned(),
        printable_supply: copies + 1,
        metadata: NftMetadata {
            standard: MetadataStandard::Simple,
            uri: "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw".to_owned(),
            creators: "maker".to_owned(),
        },
        price: 0,
        treasury: TREASURY,
        description: "Random skulls.".to_owned(),
        allowlist: None,
        wallet_limit: 0,
    }
}

fn init_with(
    chain: &mut TestChain,
    init: &InitV6,
    authority: Authority,
    signers: Vec<AccountId>,
) -> Result<(), String> {
    chain.run_public_tx(
        mint_actor(STAGING),
        &MintMessageV6::Init(init.clone()),
        vec![
            (mint_actor(STAGING), authority),
            (Actor::new(STAGING, NFT_PROGRAM), Authority::Signer),
            (mint_actor(cfg()), Authority::None),
            (Actor::new(def(), NFT_PROGRAM), Authority::None),
            (Actor::new(mstr(), NFT_PROGRAM), Authority::None),
        ],
        signers,
    )
}

fn started(init: &InitV6) -> TestChain {
    let mut chain = new_chain();
    init_with(&mut chain, init, Authority::Signer, vec![STAGING]).unwrap();
    chain
}

/// A claim as an app would send it, with each part open to change.
#[derive(Clone)]
struct Claim {
    payer: AccountId,
    to: AccountId,
    allowance: u32,
    proof: Vec<[u8; 32]>,
    pages: Vec<u32>,
    payer_authority: Authority,
    signers: Vec<AccountId>,
    wallet_account: AccountId,
}

impl Claim {
    fn new(chain: &TestChain, payer: AccountId, to: AccountId) -> Self {
        let page = (state(chain).minted / DRAWS_PER_PAGE) as u32;
        Self {
            payer,
            to,
            allowance: 0,
            proof: Vec::new(),
            pages: vec![page, page + 1],
            payer_authority: Authority::Signer,
            signers: vec![payer, to],
            wallet_account: wallet_pda(&MINT_PROGRAM, &cfg(), &payer),
        }
    }

    fn listed(mut self, list: &[(AccountId, u32)], index: usize) -> Self {
        self.allowance = list[index].1;
        self.proof = allowlist_proof(list, index).unwrap();
        self
    }

    fn send(&self, chain: &mut TestChain) -> Result<(), String> {
        chain.admitted.insert(self.to);
        chain.admitted.insert(self.payer);
        let mut actors = vec![
            (mint_actor(cfg()), Authority::None),
            (Actor::new(def(), NFT_PROGRAM), Authority::None),
            (Actor::new(mstr(), NFT_PROGRAM), Authority::None),
            (Actor::new(self.to, NFT_PROGRAM), Authority::Signer),
            (
                mint_actor(copy_pda(&MINT_PROGRAM, &cfg(), &self.to)),
                Authority::None,
            ),
            (clock_actor(), Authority::None),
            (Actor::native_balance(self.payer), self.payer_authority),
            (Actor::native_balance(TREASURY), Authority::None),
            (mint_actor(self.wallet_account), Authority::None),
        ];
        for page in &self.pages {
            actors.push((
                mint_actor(draws_pda(&MINT_PROGRAM, &cfg(), *page)),
                Authority::None,
            ));
        }
        chain.run_public_tx(
            mint_actor(cfg()),
            &MintMessageV6::Claim {
                payer: self.payer,
                to: self.to,
                allowance: self.allowance,
                proof: self.proof.clone(),
            },
            actors,
            self.signers.clone(),
        )
    }
}

fn claim(chain: &mut TestChain, to: AccountId) -> Result<(), String> {
    Claim::new(chain, to, to).send(chain)
}

fn state(chain: &TestChain) -> MintStateV6 {
    MintStateV6::decode(&chain.actor_state(cfg(), MINT_PROGRAM)).expect("a v6 config")
}
fn page(chain: &TestChain, page: u32) -> Option<DrawsPage> {
    DrawsPage::decode(&chain.actor_state(draws_pda(&MINT_PROGRAM, &cfg(), page), MINT_PROGRAM))
}
fn record(chain: &TestChain, to: AccountId) -> Option<CopyRecordV2> {
    CopyRecordV2::decode(&chain.actor_state(copy_pda(&MINT_PROGRAM, &cfg(), &to), MINT_PROGRAM))
}
fn claimed(chain: &TestChain, wallet: AccountId) -> u32 {
    let account = wallet_pda(&MINT_PROGRAM, &cfg(), &wallet);
    WalletRecord::decode(&chain.actor_state(account, MINT_PROGRAM)).map_or(0, |r| r.claimed)
}
fn owns(chain: &TestChain, who: AccountId) -> bool {
    NftState::decode(&chain.actor_state(who, NFT_PROGRAM))
        == Some(NftState::Copy(NftCopy {
            definition_id: def(),
            owned: true,
        }))
}

/// The claim is refused for this reason and leaves every account as it was.
fn refused(chain: &mut TestChain, claim: &Claim, why: &str) {
    let before = chain.accounts.clone();
    let err = claim.send(chain).expect_err("the claim must be refused");
    assert!(err.contains(why), "expected {why:?}, got: {err}");
    assert_eq!(chain.accounts, before, "a refused claim changes nothing");
}

const MUST_SIGN: &str = "the payer must sign";
const NOT_LISTED: &str = "not on the allowlist";
const ALL_CLAIMED: &str = "claimed all it can";

#[test]
fn v6_a_claim_keeps_the_id_of_its_own_block() {
    let mut chain = started(&open(10));
    // The clock ticks last, so during block 38,001 it still says 38,000.
    block(&mut chain, 38_001, |chain| claim(chain, person(1))).unwrap();
    block(&mut chain, 38_002, |_| ());
    // Several claims in one block are numbered in turn and share the block.
    block(&mut chain, 38_003, |chain| {
        for n in 2..=4 {
            claim(chain, person(n)).unwrap();
        }
    });
    assert_eq!(
        page(&chain, 0).unwrap().blocks,
        [38_001, 38_003, 38_003, 38_003]
    );
    for n in 1..=4 {
        let rec = record(&chain, person(n)).unwrap();
        assert_eq!((rec.number, rec.holding), (n, person(n)));
        assert_eq!((rec.config, rec.note), (cfg(), Vec::new()));
        assert!(owns(&chain, person(n)));
    }
    assert_eq!(state(&chain).minted, 4);
    // With no option on, nobody is counted and the payer need not sign.
    assert_eq!(claimed(&chain, person(1)), 0);
    let mut unsigned = Claim::new(&chain, BUYER, person(5));
    unsigned.payer_authority = Authority::None;
    unsigned.signers = vec![person(5)];
    unsigned.send(&mut chain).unwrap();
}

#[test]
fn v6_init_keeps_every_field_and_refuses_bad_ones() {
    let mut init = open(1_111);
    init.price = 7;
    init.allowlist = Some([9; 32]);
    init.wallet_limit = 3;
    let mut chain = started(&init);
    let s = state(&chain);
    assert_eq!((s.supply, s.copies(), s.minted), (1_112, 1_111, 0));
    assert_eq!((s.price, s.treasury), (7, TREASURY));
    assert_eq!((s.allowlist, s.wallet_limit), (Some([9; 32]), 3));
    assert_eq!((s.definition, s.master), (def(), mstr()));
    assert_eq!(
        (s.uri, s.description),
        (init.metadata.uri.clone(), init.description.clone())
    );
    // Earlier versions' readers don't take it for one of theirs.
    let bytes = chain.actor_state(cfg(), MINT_PROGRAM);
    assert_eq!(bytes[0], 6);
    assert_eq!(MintStateV3::decode_any(&bytes), None);
    assert!(borsh::from_slice::<MintState>(&bytes).is_err());

    // Nothing can be changed later.
    let err = init_with(&mut chain, &open(5), Authority::Signer, vec![STAGING]).unwrap_err();
    assert!(err.contains("already initialized"), "{err}");

    let err = init_with(&mut new_chain(), &open(5), Authority::None, vec![STAGING]).unwrap_err();
    assert!(err.contains("must be authorized"), "{err}");

    for (copies, fine) in [(0, false), (1, true), (1_000_000, true), (1_000_001, false)] {
        let result = init_with(
            &mut new_chain(),
            &open(copies),
            Authority::Signer,
            vec![STAGING],
        );
        assert_eq!(result.is_ok(), fine, "{copies} copies: {result:?}");
        assert!(fine || result.unwrap_err().contains("1 to 1000000 copies"));
    }
    let mut long = open(5);
    long.description = "x".repeat(281);
    let err = init_with(&mut new_chain(), &long, Authority::Signer, vec![STAGING]).unwrap_err();
    assert!(err.contains("description is too long"), "{err}");
}

#[test]
fn v6_the_last_copy_then_sold_out() {
    let mut chain = started(&open(2));
    block(&mut chain, 38_001, |chain| {
        claim(chain, person(1)).unwrap();
        // The last copy, and one claim too many in the same block.
        claim(chain, person(2)).unwrap();
        let late = Claim::new(chain, person(3), person(3));
        refused(chain, &late, "sold out");
    });
    assert_eq!(page(&chain, 0).unwrap().blocks, [38_001, 38_001]);
    let one_more = Claim::new(&chain, person(3), person(3));
    refused(&mut chain, &one_more, "sold out");
}

#[test]
fn v6_one_account_holds_one_copy() {
    let mut chain = started(&open(5));
    claim(&mut chain, person(1)).unwrap();
    let again = Claim::new(&chain, person(1), person(1));
    refused(&mut chain, &again, "already");
}

#[test]
fn v6_the_price_is_paid_by_a_payer_who_signs() {
    let mut init = open(5);
    init.price = 400;
    let mut chain = started(&init);
    chain.fund(BUYER, 1_000);
    Claim::new(&chain, BUYER, person(1))
        .send(&mut chain)
        .unwrap();
    assert_eq!((chain.balance(BUYER), chain.balance(TREASURY)), (600, 400));
    assert_eq!(claimed(&chain, BUYER), 0);

    chain.fund(person(8), 399);
    let poor = Claim::new(&chain, person(8), person(8));
    refused(&mut chain, &poor, "holds less");
    let good = Claim::new(&chain, BUYER, ATTACKER);
    payer_must_sign(&mut chain, &good);
    assert_eq!(chain.balance(BUYER), 600);
}

/// Every way to name a payer who didn't sign for it.
fn payer_must_sign(chain: &mut TestChain, good: &Claim) {
    let mut bad = good.clone();
    bad.signers = vec![good.to];
    refused(chain, &bad, MUST_SIGN);
    bad.payer_authority = Authority::None;
    refused(chain, &bad, MUST_SIGN);
    // Signed the transaction, but not for its balance (a fee payer, say).
    bad.signers = vec![good.payer, good.to];
    refused(chain, &bad, MUST_SIGN);
}

fn list() -> Vec<(AccountId, u32)> {
    vec![
        (BUYER, 2),
        (person(1), 1),
        (person(2), 5),
        (person(3), 1),
        (person(4), 1),
    ]
}

#[test]
fn v6_the_allowlist_lets_in_only_its_wallets() {
    let list = list();
    let mut init = open(20);
    init.allowlist = allowlist_root(&list);
    let mut chain = started(&init);

    let buyer = |chain: &TestChain, to| Claim::new(chain, BUYER, person(to)).listed(&list, 0);
    let good = buyer(&chain, 50);
    payer_must_sign(&mut chain, &good);
    buyer(&chain, 50).send(&mut chain).unwrap();
    buyer(&chain, 51).send(&mut chain).unwrap();
    assert_eq!(claimed(&chain, BUYER), 2);
    // Two was this wallet's number.
    let third = buyer(&chain, 52);
    refused(&mut chain, &third, ALL_CLAIMED);

    // Not on the list: no proof, or someone else's.
    let stranger = Claim::new(&chain, ATTACKER, ATTACKER);
    refused(&mut chain, &stranger, "at least 1");
    let mut no_proof = stranger.clone();
    no_proof.allowance = 1;
    refused(&mut chain, &no_proof, NOT_LISTED);
    for i in 0..list.len() {
        refused(&mut chain, &stranger.clone().listed(&list, i), NOT_LISTED);
    }
    // A wallet can't raise its number, or use a number of 0.
    let mut more = Claim::new(&chain, person(1), person(1)).listed(&list, 1);
    more.allowance = 9;
    refused(&mut chain, &more, NOT_LISTED);
    // A changed, shorter or overlong proof.
    let good = Claim::new(&chain, person(1), person(1)).listed(&list, 1);
    let mut bad = good.clone();
    bad.proof[0][0] ^= 1;
    refused(&mut chain, &bad, NOT_LISTED);
    bad = good.clone();
    bad.proof.pop();
    refused(&mut chain, &bad, NOT_LISTED);
    bad.proof = vec![[0; 32]; 33];
    refused(&mut chain, &bad, "proof is too long");
    // Everyone else on it gets in.
    for i in 1..list.len() {
        Claim::new(&chain, list[i].0, person(60 + i as u64))
            .listed(&list, i)
            .send(&mut chain)
            .unwrap();
    }
}

#[test]
fn v6_a_listed_allowance_of_zero_gives_nothing() {
    let list = [(BUYER, 0)];
    let mut init = open(5);
    init.allowlist = allowlist_root(&list);
    let mut chain = started(&init);
    let zero = Claim::new(&chain, BUYER, BUYER).listed(&list, 0);
    refused(&mut chain, &zero, "at least 1");
}

#[test]
fn v6_allowlist_proofs_work_for_lists_of_every_shape() {
    assert_eq!(allowlist_root(&[]), None);
    for size in 1..=33_u64 {
        let list: Vec<_> = (0..size).map(|n| (person(n), n as u32 + 1)).collect();
        let root = allowlist_root(&list).unwrap();
        for (i, (wallet, allowance)) in list.iter().enumerate() {
            let proof = allowlist_proof(&list, i).unwrap();
            assert_eq!(allow_root(wallet, *allowance, &proof), root);
            assert_ne!(allow_root(wallet, allowance + 1, &proof), root);
            assert_ne!(allow_root(&ATTACKER, *allowance, &proof), root);
        }
        assert_eq!(allowlist_proof(&list, size as usize), None);
    }
    assert_eq!(
        allowlist_root(&[(BUYER, 2)]),
        Some(allow_leaf(&BUYER, 2)),
        "one wallet is its own root"
    );
}

#[test]
fn v6_the_limit_counts_each_paying_wallet() {
    let mut init = open(20);
    init.wallet_limit = 2;
    let mut chain = started(&init);
    let good = Claim::new(&chain, BUYER, person(1));
    payer_must_sign(&mut chain, &good);
    // At the limit within one block: the third is refused, and another wallet is not touched.
    block(&mut chain, 38_001, |chain| {
        for n in 1..=2 {
            Claim::new(chain, BUYER, person(n)).send(chain).unwrap();
        }
        let third = Claim::new(chain, BUYER, person(3));
        refused(chain, &third, ALL_CLAIMED);
    });
    block(&mut chain, 38_002, |chain| {
        let third = Claim::new(chain, BUYER, person(3));
        refused(chain, &third, ALL_CLAIMED);
        claim(chain, person(3)).unwrap();
    });
    assert_eq!((claimed(&chain, BUYER), claimed(&chain, person(3))), (2, 1));
    // The counter can't be swapped for another wallet's.
    let mut other = Claim::new(&chain, BUYER, person(4));
    other.wallet_account = wallet_pda(&MINT_PROGRAM, &cfg(), &person(9));
    refused(&mut chain, &other, "neither a declared public actor");
    // A list's fields are refused where there is no list.
    for (allowance, proof) in [(1, vec![]), (0, vec![[0; 32]])] {
        let mut extra = Claim::new(&chain, person(4), person(4));
        (extra.allowance, extra.proof) = (allowance, proof);
        refused(&mut chain, &extra, "has no allowlist");
    }
}

/// Price, allowlist and limit in every combination.
#[test]
fn v6_the_options_work_alone_and_together() {
    let list = list();
    for bits in 0..8_u32 {
        let (priced, listed, limited) = (bits & 1 > 0, bits & 2 > 0, bits & 4 > 0);
        let mut init = open(20);
        init.price = if priced { 10 } else { 0 };
        init.allowlist = allowlist_root(&list).filter(|_| listed);
        init.wallet_limit = if limited { 3 } else { 0 };
        let mut chain = started(&init);
        // On the list with 5, so with both options the limit of 3 is the smaller.
        let payer = person(2);
        chain.fund(payer, 1_000);
        let next = |chain: &TestChain, to: u64| {
            let claim = Claim::new(chain, payer, person(to));
            if listed {
                claim.listed(&list, 2)
            } else {
                claim
            }
        };
        if bits > 0 {
            let good = next(&chain, 100);
            payer_must_sign(&mut chain, &good);
        }
        let most = match (listed, limited) {
            (_, true) => 3,
            (true, false) => 5,
            (false, false) => 8,
        };
        for n in 0..most {
            next(&chain, 100 + n).send(&mut chain).unwrap();
        }
        let one_more = next(&chain, 200);
        if listed || limited {
            refused(&mut chain, &one_more, ALL_CLAIMED);
            assert_eq!(u64::from(claimed(&chain, payer)), most);
        }
        let paid = if priced { 10 * u128::from(most) } else { 0 };
        assert_eq!(chain.balance(payer), 1_000 - paid, "options {bits}");
        assert_eq!(chain.balance(TREASURY), paid);
        if listed {
            let stranger = Claim::new(&chain, ATTACKER, ATTACKER).listed(&list, 2);
            chain.fund(ATTACKER, 1_000);
            refused(&mut chain, &stranger, NOT_LISTED);
        }
        // With a number under the limit, the number holds.
        if listed && limited {
            chain.fund(BUYER, 1_000);
            for n in 0..2 {
                let claim = Claim::new(&chain, BUYER, person(300 + n)).listed(&list, 0);
                claim.send(&mut chain).unwrap();
            }
            let third = Claim::new(&chain, BUYER, person(302)).listed(&list, 0);
            refused(&mut chain, &third, ALL_CLAIMED);
        }
    }
}

#[test]
fn v6_a_page_boundary() {
    let mut chain = started(&open(300));
    for n in 1..=126 {
        claim(&mut chain, person(n)).unwrap();
    }
    // All sent by people who saw 126 claims, so all name pages 0 and 1; one block holds them all.
    let pages = vec![0, 1];
    block(&mut chain, 38_001, |chain| {
        for n in 127..=131 {
            let mut claim = Claim::new(chain, person(n), person(n));
            claim.pages = pages.clone();
            claim.send(chain).unwrap();
        }
    });
    assert_eq!(page(&chain, 0).unwrap().blocks.len(), 128);
    assert_eq!(page(&chain, 1).unwrap().blocks, [38_001; 3]);
    assert_eq!(page(&chain, 1).unwrap().page, 1);

    // The wrong page: refused, nothing changes, and the same claim with the right one works.
    let mut claim = Claim::new(&chain, person(132), person(132));
    for wrong in [vec![0], vec![2, 3], vec![]] {
        claim.pages = wrong;
        refused(&mut chain, &claim, "neither a declared public actor");
    }
    claim.pages = vec![1];
    claim.send(&mut chain).unwrap();
}

/// All of a collection the size of Skulls, through the program: numbers, blocks and rows.
#[test]
fn v6_all_1111_rows_come_out_once() {
    const COPIES: u64 = 1_111;
    let mut chain = started(&open(COPIES.into()));
    let (mut n, mut id) = (0, LAST_BLOCK);
    while n < COPIES {
        id += 1;
        // 0 to 20 claims in a block.
        let here = (id * 7 % 21).min(COPIES - n);
        block(&mut chain, id, |chain| {
            for _ in 0..here {
                n += 1;
                claim(chain, person(n)).unwrap();
            }
        });
    }
    let late = Claim::new(&chain, person(n + 1), person(n + 1));
    refused(&mut chain, &late, "sold out");

    let hash = |tag: &str, id: u64| mint_core::sha256_parts(&[tag.as_bytes(), &id.to_le_bytes()]);
    let claims: Vec<_> = (1..=COPIES)
        .map(|n| {
            assert_eq!(record(&chain, person(n)).unwrap().number, n);
            let p = page(&chain, draws_page_of(n)).unwrap();
            let id = p.blocks[((n - 1) % DRAWS_PER_PAGE) as usize];
            ClaimDraw {
                block_hash: hash("block", id),
                randomness: hash("drand", id),
            }
        })
        .collect();
    let dealt = rows(cfg().value(), COPIES as u32, &claims).unwrap();
    assert_eq!(
        dealt.iter().copied().collect::<BTreeSet<_>>(),
        (0..COPIES as u32).collect::<BTreeSet<_>>()
    );
    assert_eq!(dealt.len() as u64, COPIES);
    // A row never changes once later claims come in.
    for number in [1, 2, 128, 129, 700, COPIES] {
        let upto = &claims[..number as usize];
        let config = *cfg().value();
        assert_eq!(
            row(&config, COPIES as u32, number, upto),
            Some(dealt[number as usize - 1])
        );
    }
    assert_eq!(page(&chain, 8).unwrap().blocks.len(), 1_111 - 8 * 128);
    assert_eq!(page(&chain, 9), None);
}

/// Calls the handler directly, as messages that never come through a claim would.
fn call(
    receiver: AccountId,
    from: Option<Actor>,
    pre: Vec<u8>,
    message: Vec<u8>,
) -> Result<Response, String> {
    let input = ReceiveInput {
        receiver: mint_actor(receiver),
        from,
        grants: BTreeSet::from([Actor::native_balance(BUYER)]),
        pre_state: ActorState::from(pre),
        message,
    };
    std::panic::catch_unwind(|| mint_v6::handle_message(&input)).map_err(|e| {
        e.downcast_ref::<String>()
            .cloned()
            .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default()
    })
}

fn call_refused(result: Result<Response, String>, why: &str) {
    let Err(err) = result else {
        panic!("must be refused: {why}");
    };
    assert!(err.contains(why), "expected {why:?}, got: {err}");
}

#[test]
fn v6_a_claim_must_be_the_root_call() {
    let chain = started(&open(5));
    let config = chain.actor_state(cfg(), MINT_PROGRAM);
    let claim = borsh::to_vec(&MintMessageV6::Claim {
        payer: BUYER,
        to: BUYER,
        allowance: 0,
        proof: vec![],
    })
    .unwrap();
    assert!(call(cfg(), None, config.clone(), claim.clone()).is_ok());
    // From another program, whoever's account it runs on.
    for from in [
        Actor::new(ATTACKER, AccountId::new([0xEE; 32])),
        Actor::new(cfg(), NFT_PROGRAM),
        Actor::new(clock_actor().account_id, AccountId::new([0xEE; 32])),
    ] {
        call_refused(
            call(cfg(), Some(from), config.clone(), claim.clone()),
            "unexpected external message",
        );
    }
    // From the mint program itself it is not one of its internal messages.
    assert!(call(cfg(), Some(mint_actor(STAGING)), config, claim).is_err());
}

#[test]
fn v6_the_block_id_comes_only_from_the_clock() {
    let target = draws_pda(&MINT_PROGRAM, &cfg(), 0);
    let page = |blocks: Vec<u64>| {
        DrawsPage {
            version: 1,
            config: cfg(),
            page: 0,
            blocks,
        }
        .encode()
    };
    let reply = borsh::to_vec(&Reply::BlockId(41)).unwrap();
    let ok = call(target, Some(clock_actor()), page(vec![7]), reply.clone()).unwrap();
    assert_eq!(
        DrawsPage::decode(&ok.post_state.unwrap()).unwrap().blocks,
        [7, 42]
    );

    let fake_clock = [
        // The clock's account under another program, and its program on another account.
        Actor::new(clock_actor().account_id, AccountId::new([0xEE; 32])),
        Actor::new(ATTACKER, clock_actor().program_account_id),
        Actor::new(ATTACKER, NFT_PROGRAM),
    ];
    for from in fake_clock {
        call_refused(
            call(target, Some(from), page(vec![]), reply.clone()),
            "unexpected external message",
        );
    }
    assert!(call(target, Some(mint_actor(cfg())), page(vec![]), reply.clone()).is_err());
    assert!(call(target, None, page(vec![]), reply.clone()).is_err());
    // Not a time, not on another kind of account, not on a full page, not past the last id.
    let time = borsh::to_vec(&Reply::Timestamp(41)).unwrap();
    call_refused(
        call(target, Some(clock_actor()), page(vec![]), time),
        "must be a block id",
    );
    call_refused(
        call(target, Some(clock_actor()), vec![], reply.clone()),
        "only a draws page",
    );
    call_refused(
        call(target, Some(clock_actor()), page(vec![1; 128]), reply),
        "page is full",
    );
    let last = borsh::to_vec(&Reply::BlockId(u64::MAX)).unwrap();
    call_refused(
        call(target, Some(clock_actor()), page(vec![]), last),
        "block id overflows",
    );
}

#[test]
fn v6_internal_messages_go_only_where_they_belong() {
    let own = Some(mint_actor(cfg()));
    let msg = |m: &MintInternalV6| borsh::to_vec(m).unwrap();

    let draw = msg(&MintInternalV6::RecordDraw { number: 1 });
    let first = draws_pda(&MINT_PROGRAM, &cfg(), 0);
    assert!(call(first, own, vec![], draw.clone()).is_ok());
    let second = draws_pda(&MINT_PROGRAM, &cfg(), 1);
    call_refused(call(second, own, vec![], draw.clone()), "draws page PDA");
    // Another collection of the same program.
    let other = Some(mint_actor(person(1)));
    call_refused(call(first, other, vec![], draw), "draws page PDA");
    let skipped = msg(&MintInternalV6::RecordDraw { number: 2 });
    call_refused(call(first, own, vec![], skipped), "not the page's next one");

    let copy = msg(&MintInternalV6::RecordCopy {
        holding: BUYER,
        number: 1,
    });
    let target = copy_pda(&MINT_PROGRAM, &cfg(), &BUYER);
    assert!(call(target, own, vec![], copy.clone()).is_ok());
    call_refused(call(target, own, vec![1], copy.clone()), "already recorded");
    call_refused(call(person(2), own, vec![], copy.clone()), "copy PDA");
    call_refused(call(target, other, vec![], copy), "copy PDA");

    let count = msg(&MintInternalV6::CountClaim {
        wallet: BUYER,
        allowed: 1,
    });
    let target = wallet_pda(&MINT_PROGRAM, &cfg(), &BUYER);
    assert!(call(target, own, vec![], count.clone()).is_ok());
    call_refused(call(person(2), own, vec![], count.clone()), "wallet PDA");
    call_refused(call(target, other, vec![], count), "wallet PDA");

    let init = msg(&MintInternalV6::InitConfig {
        staging: STAGING,
        init: open(5),
    });
    let staging = Some(mint_actor(STAGING));
    assert!(call(cfg(), staging, vec![], init.clone()).is_ok());
    call_refused(
        call(cfg(), other, vec![], init.clone()),
        "from staging actor",
    );
    call_refused(call(person(2), staging, vec![], init), "config PDA");
}

#[test]
fn v6_speaks_the_clocks_own_bytes() {
    assert_eq!(clock_actor(), clock_core::clock_actor());
    assert_eq!(
        borsh::to_vec(&ClockMessage::ReadBlockId { granularity: 1 }).unwrap(),
        borsh::to_vec(&ClockTick::ReadBlockId { granularity: 1 }).unwrap()
    );
    assert_eq!(
        borsh::from_slice::<ClockReply>(&borsh::to_vec(&Reply::BlockId(5)).unwrap()).unwrap(),
        ClockReply::BlockId(5)
    );
}

#[test]
fn v6_wire_bytes_are_as_documented() {
    let claim = borsh::to_vec(&MintMessageV6::Claim {
        payer: BUYER,
        to: ATTACKER,
        allowance: 3,
        proof: vec![[7; 32]],
    })
    .unwrap();
    let expected = [
        &[1][..],
        BUYER.value(),
        ATTACKER.value(),
        &[3, 0, 0, 0],
        &[1, 0, 0, 0],
        &[7; 32],
    ]
    .concat();
    assert_eq!(claim, expected);

    let page = DrawsPage {
        version: 1,
        config: cfg(),
        page: 2,
        blocks: vec![10, 11],
    }
    .encode();
    assert_eq!(page[33..37], [2, 0, 0, 0]);
    assert_eq!(page[37..41], [2, 0, 0, 0]);
    assert_eq!(page[41 + 8..], 11_u64.to_le_bytes());
    assert_eq!(
        (draws_page_of(1), draws_page_of(128), draws_page_of(129)),
        (0, 0, 1)
    );
}

#[test]
fn the_draw_matches_the_fixed_vectors() {
    let file: serde_json::Value =
        serde_json::from_str(include_str!("../vectors/draw-v1.json")).unwrap();
    let bytes = |v: &serde_json::Value| -> Vec<u8> {
        let text = v.as_str().unwrap();
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    };
    let b32 = |v: &serde_json::Value| -> [u8; 32] { bytes(v).try_into().unwrap() };

    for r in file["rounds"].as_array().unwrap() {
        assert_eq!(
            drand_round(r["timestamp_ms"].as_u64().unwrap()),
            r["round"].as_u64()
        );
    }
    assert_eq!(drand_round(0), None);

    let cases = file["cases"].as_array().unwrap();
    assert!(cases.len() >= 3);
    for case in cases {
        let mut claims = Vec::new();
        for block in case["blocks"].as_array().unwrap() {
            assert_eq!(
                drand_round(block["timestamp_ms"].as_u64().unwrap()),
                block["round"].as_u64()
            );
            let randomness = b32(&block["randomness"]);
            let signature: [u8; 48] = bytes(&block["signature"]).try_into().unwrap();
            assert_eq!(drand_randomness(&signature), randomness);
            let claim = ClaimDraw {
                block_hash: b32(&block["hash"]),
                randomness,
            };
            claims.extend(vec![claim; block["claims"].as_u64().unwrap() as usize]);
        }
        let expected: Vec<u32> = case["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_u64().unwrap() as u32)
            .collect();
        let copies = case["copies"].as_u64().unwrap() as u32;
        let config = b32(&case["config"]);
        assert_eq!(
            rows(&config, copies, &claims).unwrap(),
            expected,
            "{}",
            case["name"]
        );
        let too_many = vec![claims[0]; copies as usize + 1];
        assert_eq!(rows(&config, copies, &too_many), None);
        assert_eq!(row(&config, copies, 0, &claims), None);
        assert_eq!(row(&config, copies, claims.len() as u64 + 1, &claims), None);
    }
}
