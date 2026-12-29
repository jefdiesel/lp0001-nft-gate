// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mint v5 tests: a copy for each prompt, one owner for the same words, and v4's rules still held.

use std::collections::BTreeSet;

use lee_core::{
    account::{AccountId, Actor, ActorState},
    execution_state::Authority,
    program::ReceiveInput,
};
use mint_core::{
    config_pda, copy_pda, definition_pda, master_pda, mintable_words,
    nft_wire::{MetadataStandard, NftMetadata},
    prompt_words, words_pda, CopyRecordV2, MintInternalV4, MintInternalV5, MintMessageV4,
    MintStateV3, WordsRecord,
};
use nft_core::{NftCopy, NftState};

use crate::{
    mint::NFT_PROGRAM,
    mint_v5,
    tests::{TestChain, ATTACKER, BUYER, MINT_PROGRAM, SALT, STAGING, TREASURY},
};

const REFEREE: AccountId = AccountId::new([0x5E; 32]);
const DESCRIPTION: &str = "Type a zombie, own it.";

fn cfg() -> AccountId {
    config_pda(&MINT_PROGRAM, &SALT, &STAGING)
}

fn def() -> AccountId {
    definition_pda(&MINT_PROGRAM, &SALT, &STAGING)
}

fn mstr() -> AccountId {
    master_pda(&MINT_PROGRAM, &SALT, &STAGING)
}

fn init_msg(
    supply: u128,
    price: u128,
    minter: Option<AccountId>,
    description: &str,
) -> MintMessageV4 {
    MintMessageV4::Init {
        salt: SALT,
        name: "Gauntlet Run Finishers".to_owned(),
        printable_supply: supply,
        metadata: NftMetadata {
            standard: MetadataStandard::Simple,
            uri: "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw".to_owned(),
            creators: "maker".to_owned(),
        },
        price,
        treasury: TREASURY,
        minter,
        description: description.to_owned(),
    }
}

fn init_as(
    chain: &mut TestChain,
    staging: AccountId,
    signers: Vec<AccountId>,
    msg: &MintMessageV4,
) -> Result<(), String> {
    let cfg = config_pda(&MINT_PROGRAM, &SALT, &staging);
    let def = definition_pda(&MINT_PROGRAM, &SALT, &staging);
    let mstr = master_pda(&MINT_PROGRAM, &SALT, &staging);
    chain.run_public_tx(
        Actor::new(staging, MINT_PROGRAM),
        msg,
        vec![
            (Actor::new(staging, MINT_PROGRAM), Authority::Signer),
            (Actor::new(staging, NFT_PROGRAM), Authority::Signer),
            (Actor::new(cfg, MINT_PROGRAM), Authority::None),
            (Actor::new(def, NFT_PROGRAM), Authority::None),
            (Actor::new(mstr, NFT_PROGRAM), Authority::None),
        ],
        signers,
    )
}

fn init(
    chain: &mut TestChain,
    supply: u128,
    price: u128,
    minter: Option<AccountId>,
) -> Result<(), String> {
    init_as(
        chain,
        STAGING,
        vec![STAGING],
        &init_msg(supply, price, minter, DESCRIPTION),
    )
}

fn state(chain: &TestChain) -> MintStateV3 {
    MintStateV3::decode(&chain.actor_state(cfg(), MINT_PROGRAM)).expect("v3 config")
}

fn holding(chain: &TestChain, who: AccountId) -> Option<NftState> {
    NftState::decode(&chain.actor_state(who, NFT_PROGRAM))
}

fn copy_record(chain: &TestChain, who: AccountId) -> Option<CopyRecordV2> {
    CopyRecordV2::decode(&chain.actor_state(copy_pda(&MINT_PROGRAM, &cfg(), &who), MINT_PROGRAM))
}

fn words_record(chain: &TestChain, words: &str) -> Option<WordsRecord> {
    let account = words_pda(&MINT_PROGRAM, &cfg(), words.as_bytes());
    WordsRecord::decode(&chain.actor_state(account, MINT_PROGRAM))
}

fn person(n: u8) -> AccountId {
    AccountId::new([n; 32])
}

/// `to` signs, opens its holding and claims `prompt`, declaring the account of `words`.
fn claim_as(
    chain: &mut TestChain,
    payer: AccountId,
    to: AccountId,
    prompt: &[u8],
    words: &[u8],
) -> Result<(), String> {
    chain.admitted.insert(to);
    chain.run_public_tx(
        Actor::new(cfg(), MINT_PROGRAM),
        &MintMessageV4::Claim {
            payer,
            to,
            note: prompt.to_vec(),
        },
        vec![
            (Actor::native_balance(payer), Authority::Signer),
            (Actor::native_balance(TREASURY), Authority::None),
            (Actor::new(cfg(), MINT_PROGRAM), Authority::None),
            (Actor::new(def(), NFT_PROGRAM), Authority::None),
            (Actor::new(mstr(), NFT_PROGRAM), Authority::None),
            (Actor::new(to, NFT_PROGRAM), Authority::Signer),
            (
                Actor::new(copy_pda(&MINT_PROGRAM, &cfg(), &to), MINT_PROGRAM),
                Authority::None,
            ),
            (
                Actor::new(words_pda(&MINT_PROGRAM, &cfg(), words), MINT_PROGRAM),
                Authority::None,
            ),
        ],
        vec![payer, to],
    )
}

fn claim(chain: &mut TestChain, to: AccountId, prompt: &str) -> Result<(), String> {
    claim_as(
        chain,
        to,
        to,
        prompt.as_bytes(),
        &prompt_words(prompt.as_bytes()),
    )
}

fn refused(result: Result<(), String>, why: &str) {
    let err = result.expect_err("the claim must be refused");
    assert!(err.contains(why), "expected {why:?}, got: {err}");
}

fn owns(chain: &TestChain, who: AccountId) -> bool {
    holding(chain, who)
        == Some(NftState::Copy(NftCopy {
            definition_id: def(),
            owned: true,
        }))
}

#[test]
fn v5_keeps_the_prompt_and_gives_its_words_to_one_person() {
    let mut chain = TestChain::new_v5();
    init(&mut chain, 10, 0, None).unwrap();
    let (a, b) = (person(0x61), person(0x62));
    claim(&mut chain, a, "Pink mohawk, 3D glasses!").unwrap();
    assert!(owns(&chain, a));
    let rec = copy_record(&chain, a).unwrap();
    assert_eq!(rec.note, b"Pink mohawk, 3D glasses!");
    let words = words_record(&chain, "pink mohawk threed glasses").unwrap();
    assert_eq!((words.holding, words.number, rec.number), (a, 1, 1));

    // The same words written otherwise are taken; nothing of the refused claim stays.
    for same in [
        "pink mohawk 3d glasses",
        "  PINK mohawk 3-D glasses",
        "pink mohawk threed glasses",
    ] {
        refused(claim(&mut chain, b, same), "these words are taken");
    }
    assert_eq!(state(&chain).minted, 1);
    assert_eq!((copy_record(&chain, b), holding(&chain, b)), (None, None));
    assert_eq!(
        words_record(&chain, "pink mohawk threed glasses")
            .unwrap()
            .holding,
        a
    );

    // Other words, also the same ones in another order, are free.
    claim(&mut chain, b, "3d glasses pink mohawk").unwrap();
    assert_eq!(copy_record(&chain, b).unwrap().number, 2);
    // One account holds one copy: a second claim is refused and its words stay free.
    refused(claim(&mut chain, a, "skeleton king"), "already");
    assert_eq!(words_record(&chain, "skeleton king"), None);
    claim(&mut chain, person(0x63), "skeleton king").unwrap();
}

#[test]
fn v5_checks_the_words_itself() {
    let mut chain = TestChain::new_v5();
    init(&mut chain, 10, 0, None).unwrap();
    claim(&mut chain, person(0x61), "skeleton king").unwrap();
    // Declaring the account of other words does not get around the check.
    let b = person(0x62);
    assert!(claim_as(&mut chain, b, b, b"skeleton king", b"skeleton queen").is_err());
    assert_eq!(state(&chain).minted, 1);
    assert_eq!(
        (
            words_record(&chain, "skeleton queen"),
            copy_record(&chain, b)
        ),
        (None, None)
    );
    for bad in [
        &b""[..],
        b"  ",
        b"?!",
        b"789",
        b"caf\xc3\xa9",
        b"a\nb",
        &[b'a'; 121],
    ] {
        assert_eq!(mintable_words(bad), None);
        refused(
            claim_as(&mut chain, b, b, bad, &prompt_words(bad)),
            "a prompt is 1 to 120",
        );
    }
    claim_as(&mut chain, b, b, &[b'3'; 120], &prompt_words(&[b'3'; 120])).unwrap();
    assert_eq!(state(&chain).minted, 2);
}

#[test]
fn v5_supply_price_and_minter_are_still_held() {
    let mut chain = TestChain::new_v5();
    init(&mut chain, 3, 0, None).unwrap();
    claim(&mut chain, person(1), "a").unwrap();
    claim(&mut chain, person(2), "b").unwrap();
    refused(
        claim(&mut chain, person(3), "c"),
        "insufficient print balance",
    );
    assert_eq!(words_record(&chain, "c"), None);

    let mut chain = TestChain::new_v5();
    chain.fund(BUYER, 1_000);
    init(&mut chain, 5, 400, None).unwrap();
    claim(&mut chain, BUYER, "a").unwrap();
    assert_eq!((chain.balance(BUYER), chain.balance(TREASURY)), (600, 400));
    let poor = person(0x88);
    chain.fund(poor, 399);
    refused(claim(&mut chain, poor, "b"), "holds less");
    assert_eq!(
        (words_record(&chain, "b"), chain.balance(poor)),
        (None, 399)
    );

    let mut chain = TestChain::new_v5();
    init(&mut chain, 5, 0, Some(REFEREE)).unwrap();
    refused(
        claim(&mut chain, ATTACKER, "a"),
        "only this collection's minter",
    );
    claim_as(&mut chain, REFEREE, person(9), b"a", b"a").unwrap();
}

#[test]
fn v5_words_are_taken_only_by_the_programs_own_claim() {
    let target = words_pda(&MINT_PROGRAM, &cfg(), b"king");
    let msg = borsh::to_vec(&MintInternalV5::TakeWords {
        holding: BUYER,
        number: 7,
        words: b"king".to_vec(),
    })
    .unwrap();
    // Told apart from v4's internal messages by its first byte.
    assert_eq!(msg[0], 2);
    assert!(borsh::from_slice::<MintInternalV4>(&msg).is_err());
    let call = |receiver: AccountId, from: Option<Actor>, pre: Vec<u8>| {
        let input = ReceiveInput {
            receiver: Actor::new(receiver, MINT_PROGRAM),
            from,
            grants: BTreeSet::new(),
            pre_state: ActorState::from(pre),
            message: msg.clone(),
        };
        std::panic::catch_unwind(|| mint_v5::handle_message(&input))
    };
    let own = Some(Actor::new(cfg(), MINT_PROGRAM));
    assert!(call(target, own, Vec::new()).is_ok());
    assert!(call(target, own, vec![1]).is_err());
    assert!(call(
        target,
        Some(Actor::new(person(0x12), MINT_PROGRAM)),
        Vec::new()
    )
    .is_err());
    assert!(call(target, Some(Actor::new(cfg(), NFT_PROGRAM)), Vec::new()).is_err());
    assert!(call(target, None, Vec::new()).is_err());
    assert!(call(person(0x13), own, Vec::new()).is_err());
}

/// The same cases are in the Zombies app (`draw.rs`): a prompt has the same words in both.
#[test]
fn prompts_have_the_words_the_font_reads() {
    for (prompt, words) in [
        (
            "One BIG eye, 2 horns & a hat",
            "one big eye two horns a hat",
        ),
        ("Don't 0 arms!  3D", "dont no arms threed"),
        (
            "3 d 3-d 3 -d 3d_ 13d a3d 3dx",
            "threed threed threed three d one three d a three d three dx",
        ),
        ("3 dogs, 4 cats, 10", "three dogs cats one no"),
        ("a_b~c", "a b c"),
    ] {
        assert_eq!(
            prompt_words(prompt.as_bytes()),
            words.as_bytes(),
            "{prompt}"
        );
    }
}

/// 200,000 made-up prompts: the mint program and the Zombies app must reach the same number.
#[test]
fn made_up_prompts_have_the_same_words_in_the_app_and_the_program() {
    const PIECES: &[u8] = b"3d-_ '0123DdAaz9b~!";
    let (mut seed, mut sum) = (0x5eed_u64, 0xcbf2_9ce4_8422_2325_u64);
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    for _ in 0..200_000 {
        let length = next() % 121;
        let any = next() % 2 == 0;
        let prompt: Vec<u8> = (0..length)
            .map(|_| {
                if any {
                    b' ' + (next() % 95) as u8
                } else {
                    PIECES[next() % PIECES.len()]
                }
            })
            .collect();
        for b in prompt_words(&prompt).iter().chain(b"\n") {
            sum = (sum ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(sum, 12_916_928_278_140_373_366);
}
