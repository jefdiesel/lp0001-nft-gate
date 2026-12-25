// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mint v4 tests: v3's cases on the v4 program (the minter gate, no minter, init, records), and
//! the note on each copy.
//!
//! The harness runs LEZ v0.4.1's own `WholeExecution`. `signers` stands for the accounts whose
//! signatures a transaction carries (`authorized_accounts`); on chain, `check_signers` ties that
//! set to the verified witnesses and refuses a `Signer` actor whose account did not sign
//! (`UnsignedAuthority`), so a case "declared Signer but not signed" never even runs there.

use std::collections::BTreeSet;

use lee_core::{
    account::{AccountId, Actor, ActorState},
    execution_state::Authority,
    program::ReceiveInput,
};
use mint_core::{
    config_pda, copy_pda, definition_pda, master_pda,
    nft_wire::{MetadataStandard, NftMessage, NftMetadata},
    CopyRecord, CopyRecordV2, MintInternalV4, MintMessageV3, MintMessageV4, MintState, MintStateV3,
    COPY_RECORD_V2_VERSION, COPY_RECORD_VERSION, MAX_DESCRIPTION_LEN, MAX_NOTE_LEN,
    MINT_STATE_V3_VERSION,
};
use nft_core::{NftCopy, NftMaster, NftState};

use crate::{
    mint::NFT_PROGRAM,
    mint_v4,
    tests::{TestChain, ATTACKER, BUYER, MINT_PROGRAM, SALT, STAGING, TREASURY},
};

const REFEREE: AccountId = AccountId::new([0x5E; 32]);
const PLAYER: AccountId = AccountId::new([0x61; 32]);
const PLAYER2: AccountId = AccountId::new([0x62; 32]);
const NOTE: &[u8] = br#"{"v":1,"look":3,"score":9970}"#;
const DESCRIPTION: &str = "For everyone who finishes Gauntlet Run (lns://gauntletrun) in LNS \
                           Browser. Copy number = finish order.";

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
            creators: "referee".to_owned(),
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

fn init_v4(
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

/// The player opens its own empty holding of the collection, as Pioneers does before it asks
/// the referee (the referee never holds the player's key).
fn open_holding(chain: &mut TestChain, who: AccountId) {
    chain.admitted.insert(who);
    chain
        .run_public_tx(
            Actor::new(who, NFT_PROGRAM),
            &NftMessage::InitializeHolding { definition: def() },
            vec![
                (Actor::new(who, NFT_PROGRAM), Authority::Signer),
                (Actor::new(def(), NFT_PROGRAM), Authority::None),
            ],
            vec![who],
        )
        .expect("a player opens its own holding");
    assert_eq!(holding(chain, who), Some(empty_copy()));
}

fn holding(chain: &TestChain, who: AccountId) -> Option<NftState> {
    NftState::decode(&chain.actor_state(who, NFT_PROGRAM))
}

fn empty_copy() -> NftState {
    NftState::Copy(NftCopy {
        definition_id: def(),
        owned: false,
    })
}

fn owned_copy() -> NftState {
    NftState::Copy(NftCopy {
        definition_id: def(),
        owned: true,
    })
}

fn copy_record(chain: &TestChain, who: AccountId) -> Option<CopyRecordV2> {
    CopyRecordV2::decode(&chain.actor_state(copy_pda(&MINT_PROGRAM, &cfg(), &who), MINT_PROGRAM))
}

/// The accounts every claim declares, without any balance: config, definition, master, the
/// holding `to` (with `hold` authority) and `to`'s copy record.
fn claim_accounts(to: AccountId, hold: Authority) -> Vec<(Actor, Authority)> {
    vec![
        (Actor::new(cfg(), MINT_PROGRAM), Authority::None),
        (Actor::new(def(), NFT_PROGRAM), Authority::None),
        (Actor::new(mstr(), NFT_PROGRAM), Authority::None),
        (Actor::new(to, NFT_PROGRAM), hold),
        (
            Actor::new(copy_pda(&MINT_PROGRAM, &cfg(), &to), MINT_PROGRAM),
            Authority::None,
        ),
    ]
}

fn claim(
    chain: &mut TestChain,
    payer: AccountId,
    to: AccountId,
    mut actors: Vec<(Actor, Authority)>,
    signers: Vec<AccountId>,
) -> Result<(), String> {
    actors.extend(claim_accounts(to, Authority::None));
    chain.run_public_tx(
        Actor::new(cfg(), MINT_PROGRAM),
        &MintMessageV4::Claim {
            payer,
            to,
            note: NOTE.to_vec(),
        },
        actors,
        signers,
    )
}

/// The referee's claim: its native balance declared as a signer, and its signature.
fn referee_claim(chain: &mut TestChain, to: AccountId) -> Result<(), String> {
    claim(
        chain,
        REFEREE,
        to,
        vec![(Actor::native_balance(REFEREE), Authority::Signer)],
        vec![REFEREE],
    )
}

/// After a refused claim nothing moved: no count, no record, the holding still empty.
fn assert_unchanged(chain: &TestChain, minted: u64, to: AccountId) {
    assert_eq!(state(chain).minted, minted, "minted count changed");
    assert_eq!(copy_record(chain, to), None, "a copy record was written");
    assert_ne!(holding(chain, to), Some(owned_copy()), "a copy was printed");
}

fn refused(result: Result<(), String>, why: &str) {
    let err = result.expect_err("the claim must be refused");
    assert!(err.contains(why), "expected {why:?}, got: {err}");
}

#[test]
fn v4_init_stores_minter_and_description_and_moves_master_custody() {
    let mut chain = TestChain::new_v4();
    init_v4(&mut chain, 100_001, 0, Some(REFEREE)).expect("v3 init");

    let st = state(&chain);
    assert_eq!(st.version, MINT_STATE_V3_VERSION);
    assert_eq!(st.minter, Some(REFEREE));
    assert_eq!(st.description, DESCRIPTION);
    assert_eq!(st.supply, 100_001);
    assert_eq!(st.minted, 0);
    assert_eq!(st.price, 0);
    assert_eq!(st.treasury, TREASURY);
    assert_eq!(st.staging, STAGING);
    assert_eq!(st.definition, def());
    assert_eq!(st.master, mstr());
    assert_eq!(st.name, "Gauntlet Run Finishers");
    assert_eq!(
        NftState::decode(&chain.actor_state(mstr(), NFT_PROGRAM)),
        Some(NftState::Master(NftMaster {
            definition_id: def(),
            print_balance: 100_001,
        }))
    );

    // v1/v2 decoders refuse the v3 bytes instead of misreading them.
    let raw = chain.actor_state(cfg(), MINT_PROGRAM);
    assert!(borsh::from_slice::<MintState>(&raw).is_err());
    assert_eq!(MintStateV3::decode_any(&raw), Some(st));
}

#[test]
fn v4_minter_prints_copies_numbered_in_claim_order() {
    let mut chain = TestChain::new_v4();
    chain.fund(REFEREE, 0);
    init_v4(&mut chain, 4, 0, Some(REFEREE)).unwrap();
    open_holding(&mut chain, PLAYER);
    open_holding(&mut chain, PLAYER2);

    referee_claim(&mut chain, PLAYER).expect("the minter prints to a player's holding");
    referee_claim(&mut chain, PLAYER2).expect("and to the next finisher");

    for (who, number) in [(PLAYER, 1), (PLAYER2, 2)] {
        assert_eq!(holding(&chain, who), Some(owned_copy()));
        assert_eq!(
            copy_record(&chain, who),
            Some(CopyRecordV2 {
                version: COPY_RECORD_V2_VERSION,
                config: cfg(),
                holding: who,
                number,
                note: NOTE.to_vec(),
            })
        );
    }
    assert_eq!(state(&chain).minted, 2);

    // A second copy into the same holding is refused; its record stays #1.
    refused(referee_claim(&mut chain, PLAYER), "already holds");
    assert_eq!(copy_record(&chain, PLAYER).unwrap().number, 1);
    assert_eq!(state(&chain).minted, 2);

    // Supply 4 = the master's own unit + 3 copies: the third prints, a fourth is sold out.
    let p3 = AccountId::new([0x63; 32]);
    let p4 = AccountId::new([0x64; 32]);
    open_holding(&mut chain, p3);
    open_holding(&mut chain, p4);
    referee_claim(&mut chain, p3).unwrap();
    assert_eq!(copy_record(&chain, p3).unwrap().number, 3);
    refused(referee_claim(&mut chain, p4), "insufficient print balance");
    assert_unchanged(&chain, 3, p4);
}

#[test]
fn v4_refuses_a_claim_by_anyone_but_the_minter() {
    let mut chain = TestChain::new_v4();
    chain.fund(ATTACKER, 1_000);
    init_v4(&mut chain, 5, 0, Some(REFEREE)).unwrap();
    open_holding(&mut chain, PLAYER);

    // The attacker, fully signed, claims into a fresh holding of its own (folded
    // InitializeHolding, its own balance granted): refused.
    let mut actors = vec![(Actor::native_balance(ATTACKER), Authority::Signer)];
    actors.extend(claim_accounts(ATTACKER, Authority::Signer));
    refused(
        chain.run_public_tx(
            Actor::new(cfg(), MINT_PROGRAM),
            &MintMessageV4::Claim {
                payer: ATTACKER,
                to: ATTACKER,
                note: Vec::new(),
            },
            actors,
            vec![ATTACKER],
        ),
        "only this collection's minter may claim",
    );
    assert_unchanged(&chain, 0, ATTACKER);
    assert!(chain.actor_state(ATTACKER, NFT_PROGRAM).is_empty());

    // ...or into a player's open holding, paying itself: refused.
    refused(
        claim(
            &mut chain,
            ATTACKER,
            PLAYER,
            vec![(Actor::native_balance(ATTACKER), Authority::Signer)],
            vec![ATTACKER],
        ),
        "only this collection's minter may claim",
    );
    assert_unchanged(&chain, 0, PLAYER);

    // The player itself, for its own open holding: refused.
    refused(
        claim(
            &mut chain,
            PLAYER,
            PLAYER,
            vec![(Actor::native_balance(PLAYER), Authority::Signer)],
            vec![PLAYER],
        ),
        "only this collection's minter may claim",
    );
    assert_unchanged(&chain, 0, PLAYER);

    // The same setup works for the minter.
    referee_claim(&mut chain, PLAYER).unwrap();
    assert_eq!(copy_record(&chain, PLAYER).unwrap().number, 1);
}

#[test]
fn v4_refuses_a_claim_naming_the_minter_without_its_signature() {
    let mut chain = TestChain::new_v4();
    chain.fund(REFEREE, 1_000);
    chain.fund(ATTACKER, 1_000);
    init_v4(&mut chain, 5, 0, Some(REFEREE)).unwrap();
    open_holding(&mut chain, PLAYER);
    let not_signed = "the minter must sign the claim";

    // 1. The minter's balance declared without authority, the attacker signing.
    refused(
        claim(
            &mut chain,
            REFEREE,
            PLAYER,
            vec![
                (Actor::native_balance(REFEREE), Authority::None),
                (Actor::native_balance(ATTACKER), Authority::Signer),
            ],
            vec![ATTACKER],
        ),
        not_signed,
    );
    assert_unchanged(&chain, 0, PLAYER);

    // 2. Declared as a signer, but the minter did not sign (on chain: `UnsignedAuthority`
    //    before anything runs).
    refused(
        claim(
            &mut chain,
            REFEREE,
            PLAYER,
            vec![
                (Actor::native_balance(REFEREE), Authority::Signer),
                (Actor::native_balance(ATTACKER), Authority::Signer),
            ],
            vec![ATTACKER],
        ),
        not_signed,
    );
    assert_unchanged(&chain, 0, PLAYER);

    // 3. The minter's balance not declared at all.
    refused(
        claim(
            &mut chain,
            REFEREE,
            PLAYER,
            vec![(Actor::native_balance(ATTACKER), Authority::Signer)],
            vec![ATTACKER],
        ),
        not_signed,
    );
    assert_unchanged(&chain, 0, PLAYER);

    // 4. The minter signs only as a fee co-signer: its balance is declared without authority,
    //    which is how the wallet adds a payer that is not one of the signing entries.
    refused(
        claim(
            &mut chain,
            REFEREE,
            PLAYER,
            vec![(Actor::native_balance(REFEREE), Authority::None)],
            vec![REFEREE],
        ),
        not_signed,
    );
    assert_unchanged(&chain, 0, PLAYER);

    // 5. The minter signs a grant over another of its actors, not its native balance.
    chain.admitted.insert(REFEREE);
    refused(
        claim(
            &mut chain,
            REFEREE,
            PLAYER,
            vec![(Actor::new(REFEREE, NFT_PROGRAM), Authority::Signer)],
            vec![REFEREE],
        ),
        not_signed,
    );
    assert_unchanged(&chain, 0, PLAYER);

    // The real one: the minter's balance as a signer, and its signature.
    referee_claim(&mut chain, PLAYER).unwrap();
    assert_eq!(holding(&chain, PLAYER), Some(owned_copy()));
    assert_eq!(copy_record(&chain, PLAYER).unwrap().number, 1);
    assert_eq!(
        chain.balance(REFEREE),
        1_000,
        "price 0: the minter pays nothing"
    );
}

#[test]
fn v4_minter_gate_at_the_handler() {
    let mut chain = TestChain::new_v4();
    init_v4(&mut chain, 5, 0, Some(REFEREE)).unwrap();
    let pre = ActorState::from(chain.actor_state(cfg(), MINT_PROGRAM));
    let call = |payer: AccountId, grants: BTreeSet<Actor>, from: Option<Actor>| {
        let input = ReceiveInput {
            receiver: Actor::new(cfg(), MINT_PROGRAM),
            from,
            grants,
            pre_state: pre.clone(),
            message: borsh::to_vec(&MintMessageV4::Claim {
                payer,
                to: PLAYER,
                note: NOTE.to_vec(),
            })
            .unwrap(),
        };
        std::panic::catch_unwind(|| mint_v4::handle_message(&input))
    };
    let minter_grant = BTreeSet::from([Actor::native_balance(REFEREE)]);

    // Accepted: PrintNft + RecordCopy (price 0, no grant over `to`), and no grant travels.
    let ok = call(REFEREE, minter_grant.clone(), None).expect("the minter's claim");
    assert_eq!(ok.sync_messages.len(), 2);
    assert!(ok.sync_messages.iter().all(|m| m.grants.is_empty()));
    assert_eq!(ok.sync_messages[0].to, Actor::new(mstr(), NFT_PROGRAM));
    assert_eq!(
        MintStateV3::decode(&ok.post_state.clone().unwrap())
            .unwrap()
            .minted,
        1
    );

    // The minter's grant with another payer, and the minter as payer with no grant.
    assert!(call(ATTACKER, minter_grant.clone(), None).is_err());
    assert!(call(REFEREE, BTreeSet::new(), None).is_err());
    assert!(call(
        REFEREE,
        BTreeSet::from([Actor::new(REFEREE, NFT_PROGRAM)]),
        None
    )
    .is_err());
    // A claim relayed by another program, even holding the minter's grant: refused.
    assert!(call(
        REFEREE,
        minter_grant.clone(),
        Some(Actor::new(REFEREE, NFT_PROGRAM))
    )
    .is_err());
    // A Claim body from one of the program's own actors is not a root claim either.
    assert!(call(
        REFEREE,
        minter_grant,
        Some(Actor::new(STAGING, MINT_PROGRAM))
    )
    .is_err());
}

#[test]
fn v4_with_a_price_the_minter_pays_the_treasury() {
    let mut chain = TestChain::new_v4();
    chain.fund(REFEREE, 1_000);
    init_v4(&mut chain, 5, 300, Some(REFEREE)).unwrap();
    open_holding(&mut chain, PLAYER);
    let mut actors = vec![
        (Actor::native_balance(REFEREE), Authority::Signer),
        (Actor::native_balance(TREASURY), Authority::None),
    ];
    actors.extend(claim_accounts(PLAYER, Authority::None));
    chain
        .run_public_tx(
            Actor::new(cfg(), MINT_PROGRAM),
            &MintMessageV4::Claim {
                payer: REFEREE,
                to: PLAYER,
                note: Vec::new(),
            },
            actors,
            vec![REFEREE],
        )
        .unwrap();
    assert_eq!(chain.balance(REFEREE), 700);
    assert_eq!(chain.balance(TREASURY), 300);
    assert_eq!(copy_record(&chain, PLAYER).unwrap().number, 1);
}

/// A claim in a collection with no minter: the buyer signs, pays any price and opens its own
/// holding in the same transaction.
fn claim_own(chain: &mut TestChain, buyer: AccountId, open: bool) -> Result<(), String> {
    let mut actors = vec![
        (Actor::native_balance(buyer), Authority::Signer),
        (Actor::native_balance(TREASURY), Authority::None),
    ];
    let hold = if open {
        Authority::Signer
    } else {
        Authority::None
    };
    actors.extend(claim_accounts(buyer, hold));
    chain.run_public_tx(
        Actor::new(cfg(), MINT_PROGRAM),
        &MintMessageV4::Claim {
            payer: buyer,
            to: buyer,
            note: Vec::new(),
        },
        actors,
        vec![buyer],
    )
}

#[test]
fn v4_without_a_minter_claims_like_v2() {
    // Free: anyone claims into its own fresh holding (folded InitializeHolding).
    let mut chain = TestChain::new_v4();
    init_v4(&mut chain, 3, 0, None).unwrap();
    assert_eq!(state(&chain).minter, None);
    let b2 = AccountId::new([0x66; 32]);
    chain.admitted.insert(b2);
    claim_own(&mut chain, BUYER, true).unwrap();
    claim_own(&mut chain, b2, true).unwrap();
    assert_eq!(copy_record(&chain, BUYER).unwrap().number, 1);
    assert_eq!(copy_record(&chain, b2).unwrap().number, 2);
    // Supply 3 = 2 copies.
    let b3 = AccountId::new([0x67; 32]);
    chain.admitted.insert(b3);
    refused(
        claim_own(&mut chain, b3, true),
        "insufficient print balance",
    );

    // Paid: the buyer pays the treasury; too little balance is refused with nothing moved.
    let mut chain = TestChain::new_v4();
    chain.fund(BUYER, 1_000);
    init_v4(&mut chain, 5, 400, None).unwrap();
    claim_own(&mut chain, BUYER, true).unwrap();
    assert_eq!(chain.balance(BUYER), 600);
    assert_eq!(chain.balance(TREASURY), 400);
    let poor = AccountId::new([0x88; 32]);
    chain.fund(poor, 399);
    refused(claim_own(&mut chain, poor, true), "holds less");
    assert_eq!(chain.balance(poor), 399);
    assert!(chain.actor_state(poor, NFT_PROGRAM).is_empty());
    assert_eq!(state(&chain).minted, 1);
}

#[test]
fn v4_init_refuses_an_unsigned_staging_and_a_long_description() {
    let mut chain = TestChain::new_v4();
    // The staging account did not sign.
    let msg = init_msg(5, 0, Some(REFEREE), DESCRIPTION);
    assert!(init_as(&mut chain, STAGING, vec![ATTACKER], &msg).is_err());
    assert!(chain.actor_state(cfg(), MINT_PROGRAM).is_empty());

    // One byte over the description cap.
    let long = "x".repeat(MAX_DESCRIPTION_LEN + 1);
    refused(
        init_as(
            &mut chain,
            STAGING,
            vec![STAGING],
            &init_msg(5, 0, Some(REFEREE), &long),
        ),
        "description is too long",
    );
    assert!(chain.actor_state(cfg(), MINT_PROGRAM).is_empty());

    // At the cap, and empty, are fine.
    let at_cap = "x".repeat(MAX_DESCRIPTION_LEN);
    init_as(
        &mut chain,
        STAGING,
        vec![STAGING],
        &init_msg(5, 0, Some(REFEREE), &at_cap),
    )
    .unwrap();
    assert_eq!(state(&chain).description, at_cap);
    init_as(
        &mut chain,
        ATTACKER,
        vec![ATTACKER],
        &init_msg(5, 0, None, ""),
    )
    .unwrap();
    let other = config_pda(&MINT_PROGRAM, &SALT, &ATTACKER);
    let st = MintStateV3::decode(&chain.actor_state(other, MINT_PROGRAM)).unwrap();
    assert_eq!((st.minter, st.description.as_str()), (None, ""));

    // A second Init for the same salt and staging is refused.
    assert!(init_as(&mut chain, STAGING, vec![STAGING], &msg).is_err());
}

#[test]
fn v4_record_copy_refuses_overwrite_wrong_target_and_outside_senders() {
    let target = copy_pda(&MINT_PROGRAM, &cfg(), &BUYER);
    let msg = borsh::to_vec(&MintInternalV4::RecordCopy {
        holding: BUYER,
        number: 7,
        note: NOTE.to_vec(),
    })
    .unwrap();
    let call = |receiver: AccountId, from: Actor, pre: Vec<u8>| {
        let input = ReceiveInput {
            receiver: Actor::new(receiver, MINT_PROGRAM),
            from: Some(from),
            grants: BTreeSet::new(),
            pre_state: ActorState::from(pre),
            message: msg.clone(),
        };
        std::panic::catch_unwind(|| mint_v4::handle_message(&input))
    };
    assert!(call(target, Actor::new(cfg(), MINT_PROGRAM), Vec::new()).is_ok());
    let existing = CopyRecordV2 {
        version: COPY_RECORD_V2_VERSION,
        config: cfg(),
        holding: BUYER,
        number: 1,
        note: Vec::new(),
    }
    .encode();
    assert!(call(target, Actor::new(cfg(), MINT_PROGRAM), existing).is_err());
    let other_cfg = AccountId::new([0x12; 32]);
    assert!(call(target, Actor::new(other_cfg, MINT_PROGRAM), Vec::new()).is_err());
    assert!(call(target, Actor::new(cfg(), NFT_PROGRAM), Vec::new()).is_err());
}

/// The minter's claim with a note of its choice.
fn claim_with_note(chain: &mut TestChain, to: AccountId, note: Vec<u8>) -> Result<(), String> {
    let mut actors = vec![(Actor::native_balance(REFEREE), Authority::Signer)];
    actors.extend(claim_accounts(to, Authority::None));
    chain.run_public_tx(
        Actor::new(cfg(), MINT_PROGRAM),
        &MintMessageV4::Claim {
            payer: REFEREE,
            to,
            note,
        },
        actors,
        vec![REFEREE],
    )
}

#[test]
fn v4_keeps_each_copys_own_note_and_caps_it() {
    let mut chain = TestChain::new_v4();
    chain.fund(REFEREE, 0);
    init_v4(&mut chain, 6, 0, Some(REFEREE)).unwrap();
    let p3 = AccountId::new([0x63; 32]);
    let p4 = AccountId::new([0x64; 32]);
    for who in [PLAYER, PLAYER2, p3, p4] {
        open_holding(&mut chain, who);
    }

    // Any bytes, each copy its own: text, not text, the cap, none.
    let raw = vec![0xFF, 0x00, 0x80];
    let at_cap = vec![b'x'; MAX_NOTE_LEN];
    claim_with_note(&mut chain, PLAYER, NOTE.to_vec()).unwrap();
    claim_with_note(&mut chain, PLAYER2, raw.clone()).unwrap();
    claim_with_note(&mut chain, p3, at_cap.clone()).unwrap();
    for (who, number, note) in [
        (PLAYER, 1, NOTE.to_vec()),
        (PLAYER2, 2, raw),
        (p3, 3, at_cap),
    ] {
        let rec = copy_record(&chain, who).unwrap();
        assert_eq!((rec.number, rec.note), (number, note));
    }

    // One byte over: refused, nothing moved. Then an empty note is fine.
    refused(
        claim_with_note(&mut chain, p4, vec![b'x'; MAX_NOTE_LEN + 1]),
        "note is too long",
    );
    assert_unchanged(&chain, 3, p4);
    claim_with_note(&mut chain, p4, Vec::new()).unwrap();
    assert_eq!(copy_record(&chain, p4).unwrap().note, Vec::<u8>::new());

    // A second claim cannot rewrite a note.
    refused(
        claim_with_note(&mut chain, PLAYER, b"better score".to_vec()),
        "already holds",
    );
    assert_eq!(copy_record(&chain, PLAYER).unwrap().note, NOTE);
}

#[test]
fn v4_refuses_a_note_without_a_minter() {
    let mut chain = TestChain::new_v4();
    init_v4(&mut chain, 3, 0, None).unwrap();
    chain.admitted.insert(BUYER);
    let run = |chain: &mut TestChain, note: Vec<u8>| {
        chain.run_public_tx(
            Actor::new(cfg(), MINT_PROGRAM),
            &MintMessageV4::Claim {
                payer: BUYER,
                to: BUYER,
                note,
            },
            claim_accounts(BUYER, Authority::Signer),
            vec![BUYER],
        )
    };
    refused(
        run(&mut chain, b"score 999999".to_vec()),
        "a note needs a minter",
    );
    assert_unchanged(&chain, 0, BUYER);
    run(&mut chain, Vec::new()).unwrap();
    assert_eq!(copy_record(&chain, BUYER).unwrap().number, 1);
}

#[test]
fn v4_codecs_tell_the_claims_and_records_apart() {
    let (payer, to) = (AccountId::new([1; 32]), AccountId::new([2; 32]));
    // v4 Claim = v3 Claim + note, and neither program reads the other's claim.
    let v3 = borsh::to_vec(&MintMessageV3::Claim { payer, to }).unwrap();
    let v4 = borsh::to_vec(&MintMessageV4::Claim {
        payer,
        to,
        note: NOTE.to_vec(),
    })
    .unwrap();
    let mut expected = v3.clone();
    expected.extend(borsh::to_vec(&NOTE.to_vec()).unwrap());
    assert_eq!(v4, expected);
    assert!(borsh::from_slice::<MintMessageV4>(&v3).is_err());
    assert!(borsh::from_slice::<MintMessageV3>(&v4).is_err());

    // Init bytes are v3's.
    let MintMessageV4::Init {
        salt,
        name,
        printable_supply,
        metadata,
        price,
        treasury,
        minter,
        description,
    } = init_msg(5, 1, Some(REFEREE), "d")
    else {
        unreachable!()
    };
    assert_eq!(
        borsh::to_vec(&init_msg(5, 1, Some(REFEREE), "d")).unwrap(),
        borsh::to_vec(&MintMessageV3::Init {
            salt,
            name,
            printable_supply,
            metadata,
            price,
            treasury,
            minter,
            description,
        })
        .unwrap()
    );

    // Each record decoder takes only its own version; decode_any takes both.
    let old = CopyRecord {
        version: COPY_RECORD_VERSION,
        config: cfg(),
        holding: PLAYER,
        number: 7,
    };
    let new = CopyRecordV2 {
        version: COPY_RECORD_V2_VERSION,
        config: cfg(),
        holding: PLAYER,
        number: 7,
        note: NOTE.to_vec(),
    };
    assert_eq!(CopyRecord::decode(&new.encode()), None);
    assert_eq!(CopyRecordV2::decode(&old.encode()), None);
    assert_eq!(CopyRecordV2::decode_any(&new.encode()), Some(new.clone()));
    let any = CopyRecordV2::decode_any(&old.encode()).unwrap();
    assert_eq!((any.version, any.number, any.note.len()), (1, 7, 0));
    assert_eq!(&new.encode()[1..old.encode().len()], &old.encode()[1..]);
    for bad in [&[][..], &[2, 0, 1], &[9; 80]] {
        assert_eq!(CopyRecordV2::decode_any(bad), None);
    }
}
