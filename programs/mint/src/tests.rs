// SPDX-License-Identifier: MIT OR Apache-2.0
use std::collections::{BTreeMap, BTreeSet};

use lee_core::{
    account::{AccountData, AccountId, Actor, ActorState},
    execution_state::{
        Authority, ExecutionEnvironment, ExecutionError, PublicExecutionContext, TransactionEntry,
        TransitionView, WholeExecution,
    },
    native_token::{self, NATIVE_TOKEN_PROGRAM_ID},
    program::{ReceiveInput, Response, SyncMessage, Transition},
    RootCall,
};
use mint_core::{
    check_claim_open,
    clock_wire::{self, ClockMessage, ClockReply},
    config_pda, definition_pda, master_pda,
    nft_wire::{MetadataStandard, NftMessage, NftMetadata},
    CloseReason, MintMessage, MintState, DEFAULT_MIN_AFTER_CUTOFF, DEFAULT_MIN_TOTAL,
    DEFAULT_OPEN_PERIOD_MS, MINT_STATE_VERSION, PIONEERS_ART_URI,
};
use nft_core::{NftCopy, NftDefinition, NftMaster, NftState};
use room_core::{room_state_pda, RoomMessage};

use crate::mint;

const MINT_PROGRAM: AccountId = AccountId::new([0x11; 32]);
const ROOM_PROGRAM: AccountId = AccountId::new([0x22; 32]);
const STAGING: AccountId = AccountId::new([0x33; 32]);
const ATTACKER: AccountId = AccountId::new([0x3A; 32]);
const TREASURY: AccountId = AccountId::new([0x44; 32]);
const BUYER: AccountId = AccountId::new([0x55; 32]);
const SALT: [u8; 32] = [0x77; 32];

struct TestChain {
    accounts: BTreeMap<AccountId, AccountData>,
    admitted: BTreeSet<AccountId>,
    now_ms: u64,
    block_id: u64,
}

impl TestChain {
    fn new(now_ms: u64) -> Self {
        let mut accounts: BTreeMap<AccountId, AccountData> = BTreeMap::new();
        let mut admitted = BTreeSet::new();

        let clock = clock_wire::clock_actor();
        let clock_state = clock_core::ClockAccountData {
            block_id: 1,
            timestamp: now_ms,
        }
        .to_bytes();
        accounts
            .entry(clock.account_id)
            .or_default()
            .set_actor_state(clock.program_account_id, clock_state.into());
        admitted.insert(clock.account_id);

        for acct in [STAGING, ATTACKER, TREASURY, BUYER] {
            admitted.insert(acct);
        }

        Self {
            accounts,
            admitted,
            now_ms,
            block_id: 1,
        }
    }

    fn set_time(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        self.block_id += 1;
        let clock = clock_wire::clock_actor();
        let clock_state = clock_core::ClockAccountData {
            block_id: self.block_id,
            timestamp: now_ms,
        }
        .to_bytes();
        self.accounts
            .entry(clock.account_id)
            .or_default()
            .set_actor_state(clock.program_account_id, clock_state.into());
    }

    fn fund(&mut self, account: AccountId, amount: u128) {
        self.accounts.entry(account).or_default().set_actor_state(
            NATIVE_TOKEN_PROGRAM_ID,
            native_token::encode_balance(amount),
        );
        self.admitted.insert(account);
    }

    fn balance(&self, account: AccountId) -> u128 {
        self.accounts
            .get(&account)
            .and_then(|d| d.native_balance().ok())
            .unwrap_or(0)
    }

    fn actor_state(&self, account: AccountId, program: AccountId) -> Vec<u8> {
        self.accounts
            .get(&account)
            .map(|d| d.actor_state(program).to_vec())
            .unwrap_or_default()
    }

    fn set_room_counters(&mut self, total: u64, after_cutoff: u64) {
        let mut rs = room_program::initial_room_state();
        rs.total = total;
        rs.after_cutoff = after_cutoff;
        let pda = room_state_pda(&ROOM_PROGRAM);
        self.accounts
            .entry(pda)
            .or_default()
            .set_actor_state(ROOM_PROGRAM, rs.encode().into());
        self.admitted.insert(pda);
    }

    fn run_public_tx<M: borsh::BorshSerialize>(
        &mut self,
        root_to: Actor,
        message: &M,
        actors: Vec<(Actor, Authority)>,
        signers: Vec<AccountId>,
    ) -> Result<(), String> {
        let ctx = PublicExecutionContext::new(actors, signers);
        let entry = TransactionEntry::Sync(RootCall {
            to: root_to,
            message: borsh::to_vec(message).unwrap(),
        });
        let exec =
            WholeExecution::new(ctx, entry, Vec::new(), None, &[]).map_err(|e| format!("{e:?}"))?;

        struct Env<'a> {
            chain: &'a TestChain,
        }
        #[derive(Debug)]
        enum EnvErr {
            Exec(ExecutionError),
            Program(String),
        }
        impl From<ExecutionError> for EnvErr {
            fn from(e: ExecutionError) -> Self {
                Self::Exec(e)
            }
        }
        impl ExecutionEnvironment for Env<'_> {
            type Error = EnvErr;

            fn handle_message(
                &mut self,
                input: &ReceiveInput,
                _view: &TransitionView<'_>,
            ) -> Result<Transition, Self::Error> {
                let p = input.receiver.program_account_id;
                if p == NATIVE_TOKEN_PROGRAM_ID {
                    return native_token::handle_message(input)
                        .map_err(|e| EnvErr::Program(e.to_string()));
                }
                if p == clock_wire::clock_program_id() {
                    let msg: clock_core::Message = borsh::from_slice(&input.message)
                        .map_err(|e| EnvErr::Program(e.to_string()))?;
                    let data = clock_core::ClockAccountData::from_bytes(&input.pre_state);
                    let resp = match msg {
                        clock_core::Message::ReadTimestamp { granularity } => {
                            let rounded = data.timestamp - data.timestamp % granularity;
                            let sender = input.from.expect("clock read needs sender");
                            Response::keep_state().send(
                                SyncMessage::new(sender, &clock_core::Reply::Timestamp(rounded))
                                    .with_lent_grant(input),
                            )
                        }
                        other => {
                            return Err(EnvErr::Program(format!("unsupported clock {other:?}")))
                        }
                    };
                    return Ok(resp.into_transition(input.clone()));
                }

                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if p == MINT_PROGRAM {
                        mint::handle_message(input)
                    } else if p == ROOM_PROGRAM {
                        room_program::handle_message(input)
                    } else if p == mint::NFT_PROGRAM {
                        nft_program::handle_message(input)
                    } else {
                        panic!("unknown test program {p}");
                    }
                }));
                match res {
                    Ok(response) => Ok(response.into_transition(input.clone())),
                    Err(payload) => {
                        let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                            (*s).to_owned()
                        } else if let Some(s) = payload.downcast_ref::<String>() {
                            s.clone()
                        } else {
                            "program panicked".to_owned()
                        };
                        Err(EnvErr::Program(msg))
                    }
                }
            }

            fn public_actor_state(&mut self, actor: Actor) -> Result<ActorState, Self::Error> {
                Ok(self
                    .chain
                    .accounts
                    .get(&actor.account_id)
                    .map(|d| d.actor_state(actor.program_account_id).clone())
                    .unwrap_or_else(ActorState::empty))
            }

            fn admits(&mut self, account_id: AccountId) -> Result<bool, Self::Error> {
                Ok(self.chain.admitted.contains(&account_id))
            }
        }

        let mut env = Env { chain: self };
        let outcome = exec.execute(&mut env).map_err(|e| match e {
            EnvErr::Exec(err) => format!("{err}"),
            EnvErr::Program(msg) => msg,
        })?;
        for (acct, data) in &outcome.public.accounts {
            self.accounts.entry(*acct).or_default().update(data);
            self.admitted.insert(*acct);
        }
        Ok(())
    }

    fn init_room(&mut self) -> Result<(), String> {
        let state_pda = room_state_pda(&ROOM_PROGRAM);
        self.run_public_tx(
            Actor::new(STAGING, ROOM_PROGRAM),
            &RoomMessage::Init,
            vec![
                (Actor::new(STAGING, ROOM_PROGRAM), Authority::None),
                (Actor::new(state_pda, ROOM_PROGRAM), Authority::None),
            ],
            Vec::new(),
        )
    }

    fn init_mint_as(
        &mut self,
        staging: AccountId,
        supply: u128,
        price: u128,
        treasury: AccountId,
    ) -> Result<(), String> {
        let cfg = config_pda(&MINT_PROGRAM, &SALT, &staging);
        let def = definition_pda(&MINT_PROGRAM, &SALT, &staging);
        let mstr = master_pda(&MINT_PROGRAM, &SALT, &staging);
        let msg = MintMessage::Init {
            salt: SALT,
            name: "Logos Pioneers".to_owned(),
            printable_supply: supply,
            metadata: NftMetadata {
                standard: MetadataStandard::Simple,
                uri: PIONEERS_ART_URI.to_owned(),
                creators: "Logos Pioneers".to_owned(),
            },
            price,
            treasury,
            room_program: ROOM_PROGRAM,
            room_state: room_state_pda(&ROOM_PROGRAM),
        };
        self.run_public_tx(
            Actor::new(staging, MINT_PROGRAM),
            &msg,
            vec![
                (Actor::new(staging, MINT_PROGRAM), Authority::Signer),
                (Actor::new(staging, mint::NFT_PROGRAM), Authority::Signer),
                (Actor::new(cfg, MINT_PROGRAM), Authority::None),
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
            ],
            vec![staging],
        )
    }

    fn init_mint(&mut self, supply: u128, price: u128) -> Result<(), String> {
        self.init_mint_as(STAGING, supply, price, TREASURY)
    }

    fn claim_with_options(
        &mut self,
        buyer: AccountId,
        authorize_holding: bool,
    ) -> Result<(), String> {
        let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
        let def = definition_pda(&MINT_PROGRAM, &SALT, &STAGING);
        let mstr = master_pda(&MINT_PROGRAM, &SALT, &STAGING);
        let hold_auth = if authorize_holding {
            Authority::Signer
        } else {
            Authority::None
        };
        self.run_public_tx(
            Actor::new(cfg, MINT_PROGRAM),
            &MintMessage::Claim {
                payer: buyer,
                to: buyer,
            },
            vec![
                (Actor::new(cfg, MINT_PROGRAM), Authority::None),
                (clock_wire::clock_actor(), Authority::None),
                (
                    Actor::new(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM),
                    Authority::None,
                ),
                (Actor::native_balance(buyer), Authority::Signer),
                (Actor::native_balance(TREASURY), Authority::None),
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(buyer, mint::NFT_PROGRAM), hold_auth),
            ],
            vec![buyer],
        )
    }
}

#[test]
fn wire_codecs_and_chunktech_cid_fit_upstream_nft_and_clock_limits() {
    assert!(
        PIONEERS_ART_URI.len() <= nft_core::MAX_URI_LEN,
        "art URI {} bytes exceeds MAX_URI_LEN {}",
        PIONEERS_ART_URI.len(),
        nft_core::MAX_URI_LEN
    );
    assert_eq!(PIONEERS_ART_URI.len(), 59);

    let def = AccountId::new([1; 32]);
    let master = AccountId::new([2; 32]);
    let to = AccountId::new([3; 32]);

    assert_eq!(
        borsh::to_vec(&NftMessage::NewDefinition {
            name: "Logos Pioneers".to_owned(),
            printable_supply: 42,
            metadata: NftMetadata {
                standard: MetadataStandard::Simple,
                uri: PIONEERS_ART_URI.to_owned(),
                creators: "Logos Pioneers".to_owned(),
            },
            master,
        })
        .unwrap(),
        borsh::to_vec(&nft_core::Message::NewDefinition {
            name: "Logos Pioneers".to_owned(),
            printable_supply: 42,
            metadata: nft_core::NftMetadata {
                standard: nft_core::MetadataStandard::Simple,
                uri: PIONEERS_ART_URI.to_owned(),
                creators: "Logos Pioneers".to_owned(),
            },
            master,
        })
        .unwrap()
    );
    assert_eq!(
        borsh::to_vec(&NftMessage::InitializeHolding { definition: def }).unwrap(),
        borsh::to_vec(&nft_core::Message::InitializeHolding { definition: def }).unwrap()
    );
    assert_eq!(
        borsh::to_vec(&NftMessage::Transfer { to }).unwrap(),
        borsh::to_vec(&nft_core::Message::Transfer { to }).unwrap()
    );
    assert_eq!(
        borsh::to_vec(&NftMessage::PrintNft { to }).unwrap(),
        borsh::to_vec(&nft_core::Message::PrintNft { to }).unwrap()
    );
    assert_eq!(
        borsh::to_vec(&NftMessage::Burn { amount: 1 }).unwrap(),
        borsh::to_vec(&nft_core::Message::Burn { amount: 1 }).unwrap()
    );
    assert_eq!(
        borsh::to_vec(&NftMessage::ReadState).unwrap(),
        borsh::to_vec(&nft_core::Message::ReadState).unwrap()
    );

    assert_eq!(clock_wire::clock_actor(), clock_core::clock_actor());
    assert_eq!(
        borsh::to_vec(&ClockMessage::ReadTimestamp { granularity: 1_000 }).unwrap(),
        borsh::to_vec(&clock_core::Message::ReadTimestamp { granularity: 1_000 }).unwrap()
    );
    assert_eq!(
        borsh::to_vec(&ClockReply::Timestamp(1_700_000_000_000)).unwrap(),
        borsh::to_vec(&clock_core::Reply::Timestamp(1_700_000_000_000)).unwrap()
    );
}

#[test]
fn close_policy_truth_table_all_branches() {
    let opening = 1_000_000;
    let cutoff = opening + DEFAULT_OPEN_PERIOD_MS;

    // Before opening -> NotYetOpen.
    assert_eq!(
        check_claim_open(
            opening - 1,
            opening,
            cutoff,
            0,
            0,
            DEFAULT_MIN_TOTAL,
            DEFAULT_MIN_AFTER_CUTOFF
        ),
        Err(CloseReason::NotYetOpen)
    );
    // During first 31 days -> always open, even if counters exceed thresholds.
    assert_eq!(
        check_claim_open(
            opening,
            opening,
            cutoff,
            200,
            50,
            DEFAULT_MIN_TOTAL,
            DEFAULT_MIN_AFTER_CUTOFF
        ),
        Ok(())
    );
    assert_eq!(
        check_claim_open(
            cutoff - 1,
            opening,
            cutoff,
            200,
            50,
            DEFAULT_MIN_TOTAL,
            DEFAULT_MIN_AFTER_CUTOFF
        ),
        Ok(())
    );
    // At/after cutoff with total >= 100 and after_cutoff < 20 -> still open.
    assert_eq!(
        check_claim_open(
            cutoff,
            opening,
            cutoff,
            100,
            19,
            DEFAULT_MIN_TOTAL,
            DEFAULT_MIN_AFTER_CUTOFF
        ),
        Ok(())
    );
    // At/after cutoff with total < 100 and after_cutoff >= 20 -> still open.
    assert_eq!(
        check_claim_open(
            cutoff,
            opening,
            cutoff,
            99,
            20,
            DEFAULT_MIN_TOTAL,
            DEFAULT_MIN_AFTER_CUTOFF
        ),
        Ok(())
    );
    // At/after cutoff with both < thresholds -> still open.
    assert_eq!(
        check_claim_open(
            cutoff,
            opening,
            cutoff,
            50,
            0,
            DEFAULT_MIN_TOTAL,
            DEFAULT_MIN_AFTER_CUTOFF
        ),
        Ok(())
    );
    // At/after cutoff with total >= 100 AND after_cutoff >= 20 -> CLOSED.
    assert_eq!(
        check_claim_open(
            cutoff,
            opening,
            cutoff,
            100,
            20,
            DEFAULT_MIN_TOTAL,
            DEFAULT_MIN_AFTER_CUTOFF
        ),
        Err(CloseReason::ClosedAfterPeriod)
    );
    assert_eq!(
        check_claim_open(
            cutoff + 10_000,
            opening,
            cutoff,
            150,
            25,
            DEFAULT_MIN_TOTAL,
            DEFAULT_MIN_AFTER_CUTOFF
        ),
        Err(CloseReason::ClosedAfterPeriod)
    );
}

#[test]
fn staging_init_stores_config_with_chunktech_cid_and_folds_initialize_holding_on_claim() {
    let mut chain = TestChain::new(room_program::OPENING_TIME_MS);
    chain.init_room().unwrap();
    chain.fund(BUYER, 1_000);
    chain
        .init_mint(5, 300)
        .expect("1-tx staging init must succeed");

    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let def = definition_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let mstr = master_pda(&MINT_PROGRAM, &SALT, &STAGING);

    let mint_state = MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM)).unwrap();
    assert_eq!(mint_state.version, MINT_STATE_VERSION);
    assert_eq!(mint_state.staging, STAGING);
    assert_eq!(mint_state.definition, def);
    assert_eq!(mint_state.master, mstr);
    assert_eq!(mint_state.price, 300);
    assert_eq!(mint_state.treasury, TREASURY);
    assert_eq!(mint_state.room_program, ROOM_PROGRAM);
    assert_eq!(mint_state.room_state, room_state_pda(&ROOM_PROGRAM));
    assert_eq!(mint_state.name, "Logos Pioneers");
    assert_eq!(mint_state.uri, PIONEERS_ART_URI);
    assert_eq!(mint_state.supply, 5);
    assert_eq!(mint_state.minted, 0);

    // Check NFT Definition stored the ChunkTech CID URI on-chain.
    let def_nft = NftState::decode(&chain.actor_state(def, mint::NFT_PROGRAM)).unwrap();
    assert_eq!(
        def_nft,
        NftState::Definition(NftDefinition {
            name: "Logos Pioneers".to_owned(),
            printable_supply: 5,
            metadata: nft_core::NftMetadata {
                standard: nft_core::MetadataStandard::Simple,
                uri: PIONEERS_ART_URI.to_owned(),
                creators: "Logos Pioneers".to_owned(),
            },
        })
    );
    assert_eq!(
        NftState::decode(&chain.actor_state(mstr, mint::NFT_PROGRAM)),
        Some(NftState::Master(NftMaster {
            definition_id: def,
            print_balance: 5,
        }))
    );

    // Brand-new buyer (NO prior InitializeHolding tx!) claims in ONE transaction!
    assert!(chain.actor_state(BUYER, mint::NFT_PROGRAM).is_empty());
    chain
        .claim_with_options(BUYER, true)
        .expect("1-tx claim with folded InitializeHolding must succeed");

    assert_eq!(chain.balance(BUYER), 700);
    assert_eq!(chain.balance(TREASURY), 300);
    assert_eq!(
        NftState::decode(&chain.actor_state(BUYER, mint::NFT_PROGRAM)),
        Some(NftState::Copy(NftCopy {
            definition_id: def,
            owned: true,
        }))
    );
    assert_eq!(
        NftState::decode(&chain.actor_state(mstr, mint::NFT_PROGRAM)),
        Some(NftState::Master(NftMaster {
            definition_id: def,
            print_balance: 4,
        }))
    );
    let mint_state = MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM)).unwrap();
    assert_eq!(mint_state.minted, 1);
    assert!(mint_state.pending_check.is_none());
}

#[test]
fn init_front_run_with_another_signer_cannot_hijack_our_salt() {
    let mut chain = TestChain::new(room_program::OPENING_TIME_MS);
    chain.init_room().unwrap();

    // Attacker tries to front-run Init with the SAME SALT using ATTACKER as signer and their
    // own treasury. Because config/definition/master seeds bind `staging`, this lands on
    // ATTACKER's PDAs and leaves STAGING's PDAs completely untouched.
    chain
        .init_mint_as(ATTACKER, 10, 999_999, ATTACKER)
        .expect("attacker init targets attacker's own PDA");

    assert_ne!(
        config_pda(&MINT_PROGRAM, &SALT, &ATTACKER),
        config_pda(&MINT_PROGRAM, &SALT, &STAGING)
    );
    assert_ne!(
        definition_pda(&MINT_PROGRAM, &SALT, &ATTACKER),
        definition_pda(&MINT_PROGRAM, &SALT, &STAGING)
    );
    assert_ne!(
        master_pda(&MINT_PROGRAM, &SALT, &ATTACKER),
        master_pda(&MINT_PROGRAM, &SALT, &STAGING)
    );
    assert!(chain
        .actor_state(config_pda(&MINT_PROGRAM, &SALT, &STAGING), MINT_PROGRAM)
        .is_empty());

    // Our legitimate STAGING account still initializes its exact expected PDAs with our terms.
    chain
        .init_mint_as(STAGING, 50, 300, TREASURY)
        .expect("legitimate staging Init must still succeed after attacker front-run");

    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let state = MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM)).unwrap();
    assert_eq!(state.staging, STAGING);
    assert_eq!(state.price, 300);
    assert_eq!(state.treasury, TREASURY);

    // Re-initializing the same (SALT, STAGING) is refused.
    let err = chain
        .init_mint_as(STAGING, 50, 300, TREASURY)
        .expect_err("duplicate Init must fail");
    assert!(
        err.contains("mint: config already initialized"),
        "unexpected error: {err}"
    );
}

#[test]
fn unauthorized_init_and_wrong_room_state_pda_are_refused() {
    let mut chain = TestChain::new(room_program::OPENING_TIME_MS);
    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let def = definition_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let mstr = master_pda(&MINT_PROGRAM, &SALT, &STAGING);

    // Unsigned Init root -> refused.
    let msg = MintMessage::Init {
        salt: SALT,
        name: "Unauthorized".to_owned(),
        printable_supply: 5,
        metadata: NftMetadata {
            standard: MetadataStandard::Simple,
            uri: PIONEERS_ART_URI.to_owned(),
            creators: String::new(),
        },
        price: 100,
        treasury: TREASURY,
        room_program: ROOM_PROGRAM,
        room_state: room_state_pda(&ROOM_PROGRAM),
    };
    let err = chain
        .run_public_tx(
            Actor::new(STAGING, MINT_PROGRAM),
            &msg,
            vec![
                (Actor::new(STAGING, MINT_PROGRAM), Authority::None),
                (Actor::new(STAGING, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(cfg, MINT_PROGRAM), Authority::None),
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
            ],
            Vec::new(),
        )
        .expect_err("unsigned Init must fail");
    assert!(
        err.contains("Init root must be authorized"),
        "unexpected error: {err}"
    );

    // Wrong room_state PDA -> refused.
    let bad_room_msg = MintMessage::Init {
        salt: SALT,
        name: "Unauthorized".to_owned(),
        printable_supply: 5,
        metadata: NftMetadata {
            standard: MetadataStandard::Simple,
            uri: PIONEERS_ART_URI.to_owned(),
            creators: String::new(),
        },
        price: 100,
        treasury: TREASURY,
        room_program: ROOM_PROGRAM,
        room_state: AccountId::new([0xEE; 32]),
    };
    let err = chain
        .run_public_tx(
            Actor::new(STAGING, MINT_PROGRAM),
            &bad_room_msg,
            vec![
                (Actor::new(STAGING, MINT_PROGRAM), Authority::Signer),
                (Actor::new(STAGING, mint::NFT_PROGRAM), Authority::Signer),
                (Actor::new(cfg, MINT_PROGRAM), Authority::None),
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
            ],
            vec![STAGING],
        )
        .expect_err("wrong room_state PDA must fail");
    assert!(
        err.contains("room_state must be room_state_pda"),
        "unexpected error: {err}"
    );
}

#[test]
fn claim_refuses_already_holding_sold_out_uninit_without_grant_and_insufficient_balance() {
    let mut chain = TestChain::new(room_program::OPENING_TIME_MS);
    chain.init_room().unwrap();
    let def = definition_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let mstr = master_pda(&MINT_PROGRAM, &SALT, &STAGING);

    // Supply 2 => 1 printable copy (master keeps its own unit of 1).
    chain.init_mint(2, 500).unwrap();

    // Case 1: Fresh buyer WITHOUT holding grant -> PrintNft fails ("no NFT holding"), no charge.
    chain.fund(BUYER, 1_500);
    let err = chain
        .claim_with_options(BUYER, false)
        .expect_err("uninitialized holding without grant must fail");
    assert!(
        err.contains("recipient has no NFT holding"),
        "unexpected error: {err}"
    );
    assert_eq!(chain.balance(BUYER), 1_500);
    assert_eq!(chain.balance(TREASURY), 0);

    // Case 2: Insufficient balance -> payment fails, holding stays empty, master stays at 2.
    let poor = AccountId::new([0x88; 32]);
    chain.fund(poor, 499);
    let err = chain
        .claim_with_options(poor, true)
        .expect_err("insufficient balance must fail");
    assert!(err.contains("holds less"), "unexpected error: {err}");
    assert_eq!(chain.balance(poor), 499);
    assert_eq!(chain.balance(TREASURY), 0);
    assert!(chain.actor_state(poor, mint::NFT_PROGRAM).is_empty());

    // Case 3: Successful 1-tx claim by BUYER (supply 2 -> 1).
    chain.claim_with_options(BUYER, true).unwrap();
    assert_eq!(chain.balance(BUYER), 1_000);
    assert_eq!(chain.balance(TREASURY), 500);

    // Case 4: Already holding (increase print_balance temporarily to isolate already-holding check).
    let mut m_state = NftMaster {
        definition_id: def,
        print_balance: 3,
    };
    chain.accounts.entry(mstr).or_default().set_actor_state(
        mint::NFT_PROGRAM,
        NftState::Master(m_state.clone()).encode().into(),
    );
    let err = chain
        .claim_with_options(BUYER, true)
        .expect_err("claim when already holding must fail");
    assert!(
        err.contains("recipient already holds an NFT"),
        "unexpected error: {err}"
    );
    assert_eq!(chain.balance(BUYER), 1_000);
    assert_eq!(chain.balance(TREASURY), 500);

    // Case 5: Sold out (print_balance == 1) -> fails atomically, buyer2 NOT charged.
    m_state.print_balance = 1;
    chain
        .accounts
        .entry(mstr)
        .or_default()
        .set_actor_state(mint::NFT_PROGRAM, NftState::Master(m_state).encode().into());
    let buyer2 = AccountId::new([0x99; 32]);
    chain.fund(buyer2, 1_000);
    let err = chain
        .claim_with_options(buyer2, true)
        .expect_err("sold out must fail");
    assert!(
        err.contains("insufficient print balance"),
        "unexpected error: {err}"
    );
    assert_eq!(chain.balance(buyer2), 1_000);
    assert_eq!(chain.balance(TREASURY), 500);
}

#[test]
fn claim_enforces_all_close_branches_via_real_room_program_read_state() {
    let opening = room_program::OPENING_TIME_MS;
    let cutoff = room_program::CUTOFF_MS;

    // Start BEFORE opening time.
    let mut chain = TestChain::new(opening - 1);
    chain.init_room().unwrap();
    chain.init_mint(10, 100).unwrap();

    // Branch 0: before opening_time_ms -> refused ("mint: not yet open"), buyer NOT charged.
    let b0 = AccountId::new([0xB0; 32]);
    chain.fund(b0, 500);
    let err = chain
        .claim_with_options(b0, true)
        .expect_err("claim before opening must fail");
    assert!(
        err.contains("mint: not yet open"),
        "unexpected error: {err}"
    );
    assert_eq!(chain.balance(b0), 500);

    // Branch 1: during 31-day open period (now < cutoff), even if room has (100, 20) -> OPEN!
    chain.set_time(cutoff - 1);
    chain.set_room_counters(100, 20);
    chain
        .claim_with_options(b0, true)
        .expect("claim during open period must stay open");
    assert_eq!(chain.balance(b0), 400);

    // Branch 2: at/after cutoff, total >= 100 AND after_cutoff < 20 -> STILL OPEN!
    chain.set_time(cutoff);
    chain.set_room_counters(100, 19);
    let b1 = AccountId::new([0xB1; 32]);
    chain.fund(b1, 500);
    chain
        .claim_with_options(b1, true)
        .expect("claim with after_cutoff < 20 must stay open");
    assert_eq!(chain.balance(b1), 400);

    // Branch 3: at/after cutoff, total < 100 AND after_cutoff >= 20 -> STILL OPEN!
    chain.set_room_counters(99, 20);
    let b2 = AccountId::new([0xB2; 32]);
    chain.fund(b2, 500);
    chain
        .claim_with_options(b2, true)
        .expect("claim with total < 100 must stay open");
    assert_eq!(chain.balance(b2), 400);

    // Branch 4: at/after cutoff, total >= 100 AND after_cutoff >= 20 -> CLOSED!
    chain.set_room_counters(100, 20);
    let b3 = AccountId::new([0xB3; 32]);
    chain.fund(b3, 500);
    let err = chain
        .claim_with_options(b3, true)
        .expect_err("claim once closed must fail");
    assert!(err.contains("mint: closed"), "unexpected error: {err}");
    assert_eq!(chain.balance(b3), 500);
}

#[test]
fn claim_lends_zero_grants_to_clock_and_room() {
    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let def = definition_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let mstr = master_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let state = MintState {
        version: MINT_STATE_VERSION,
        salt: SALT,
        staging: STAGING,
        definition: def,
        master: mstr,
        price: 500,
        treasury: TREASURY,
        room_program: ROOM_PROGRAM,
        room_state: room_state_pda(&ROOM_PROGRAM),
        name: "Logos Pioneers".to_owned(),
        uri: PIONEERS_ART_URI.to_owned(),
        supply: 100,
        minted: 0,
        pending_check: None,
    };

    let mut grants = BTreeSet::new();
    grants.insert(Actor::native_balance(BUYER));
    grants.insert(Actor::new(BUYER, mint::NFT_PROGRAM));

    let input = ReceiveInput {
        receiver: Actor::new(cfg, MINT_PROGRAM),
        from: None,
        grants,
        pre_state: ActorState::from(state.encode()),
        message: borsh::to_vec(&MintMessage::Claim {
            payer: BUYER,
            to: BUYER,
        })
        .unwrap(),
    };
    let resp = mint::handle_message(&input);
    // 6 siblings: clock, room, VerifyOpen, Transfer, InitializeHolding, PrintNft.
    assert_eq!(resp.sync_messages.len(), 6);
    assert!(
        resp.sync_messages[0].grants.is_empty(),
        "clock gets 0 grants"
    );
    assert!(
        resp.sync_messages[1].grants.is_empty(),
        "room gets 0 grants"
    );
    assert!(
        resp.sync_messages[2].grants.is_empty(),
        "VerifyOpen gets 0 grants"
    );
    assert_eq!(
        resp.sync_messages[3].grants,
        BTreeSet::from([Actor::native_balance(BUYER)]),
        "native transfer gets only payer balance grant"
    );
    assert_eq!(
        resp.sync_messages[4].grants,
        BTreeSet::from([Actor::new(BUYER, mint::NFT_PROGRAM)]),
        "InitializeHolding gets only buyer NFT grant"
    );
    assert!(
        resp.sync_messages[5].grants.is_empty(),
        "PrintNft uses master PDA seed, 0 user grants"
    );
}

#[test]
fn claim_with_zero_price_skips_native_transfer_and_prints_without_balance_grant() {
    let mut chain = TestChain::new(room_program::OPENING_TIME_MS);
    chain.init_room().unwrap();
    chain.init_mint(5, 0).expect("price-0 init must succeed");

    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let def = definition_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let mstr = master_pda(&MINT_PROGRAM, &SALT, &STAGING);

    // 1. Direct handler check: price == 0 emits 5 siblings (NO native_token::Transfer).
    let cfg_state = MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM)).unwrap();
    assert_eq!(cfg_state.price, 0);
    let mut grants = BTreeSet::new();
    grants.insert(Actor::new(BUYER, mint::NFT_PROGRAM));
    let resp = mint::handle_message(&ReceiveInput {
        receiver: Actor::new(cfg, MINT_PROGRAM),
        from: None,
        grants,
        pre_state: ActorState::from(cfg_state.encode()),
        message: borsh::to_vec(&MintMessage::Claim {
            payer: BUYER,
            to: BUYER,
        })
        .unwrap(),
    });
    assert_eq!(resp.sync_messages.len(), 5);
    assert!(resp
        .sync_messages
        .iter()
        .all(|m| m.to.program_account_id != NATIVE_TOKEN_PROGRAM_ID));

    // 2. End-to-end execution: buyer has 0 balance, NO native balance grant, and treasury is
    //    NOT even declared in the transaction — claim still initializes holding & prints in 1 tx!
    assert_eq!(chain.balance(BUYER), 0);
    chain
        .run_public_tx(
            Actor::new(cfg, MINT_PROGRAM),
            &MintMessage::Claim {
                payer: BUYER,
                to: BUYER,
            },
            vec![
                (Actor::new(cfg, MINT_PROGRAM), Authority::None),
                (clock_wire::clock_actor(), Authority::None),
                (
                    Actor::new(room_state_pda(&ROOM_PROGRAM), ROOM_PROGRAM),
                    Authority::None,
                ),
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(BUYER, mint::NFT_PROGRAM), Authority::Signer),
            ],
            vec![BUYER],
        )
        .expect("price-0 claim must succeed without native transfer");

    assert_eq!(chain.balance(BUYER), 0);
    assert_eq!(chain.balance(TREASURY), 0);
    assert_eq!(
        NftState::decode(&chain.actor_state(BUYER, mint::NFT_PROGRAM)),
        Some(NftState::Copy(NftCopy {
            definition_id: def,
            owned: true,
        }))
    );

    // 3. Confirm upstream native_token accepts 0-amount Transfer only with sender auth and emits
    //    a redundant Credit(0) async message — which is why skipping it for price == 0 is cleaner
    //    and cheaper (no native grant, no treasury declaration, no wasted async message).
    let zero_transfer_input = ReceiveInput {
        receiver: Actor::native_balance(BUYER),
        from: None,
        grants: BTreeSet::from([Actor::native_balance(BUYER)]),
        pre_state: ActorState::empty(),
        message: borsh::to_vec(&native_token::Message::Transfer {
            to: TREASURY,
            amount: 0,
        })
        .unwrap(),
    };
    let zero_tr = native_token::handle_message(&zero_transfer_input).unwrap();
    assert_eq!(zero_tr.response.async_messages.len(), 1);
}

#[test]
fn committed_pioneers_vectors_match_rust_codecs() {
    use borsh::BorshDeserialize as _;
    let v: serde_json::Value =
        serde_json::from_str(include_str!("../../../vectors/pioneers-vectors.json")).unwrap();
    let to_bytes = |arr: &serde_json::Value| -> Vec<u8> {
        arr.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_u64().unwrap() as u8)
            .collect()
    };

    // Verify MintMessage::Claim (public + private) and MintMessage::Init.
    let claim_pub: MintMessage = MintMessage::try_from_slice(&to_bytes(
        &v["messages"]["mint_claim_public"]["borsh_bytes"],
    ))
    .unwrap();
    assert!(matches!(claim_pub, MintMessage::Claim { .. }));
    let claim_priv: MintMessage = MintMessage::try_from_slice(&to_bytes(
        &v["messages"]["mint_claim_private"]["borsh_bytes"],
    ))
    .unwrap();
    assert!(matches!(claim_priv, MintMessage::Claim { .. }));
    let init_msg: MintMessage =
        MintMessage::try_from_slice(&to_bytes(&v["messages"]["mint_init"]["borsh_bytes"])).unwrap();
    assert!(matches!(init_msg, MintMessage::Init { .. }));

    // Verify RoomMessage::Act (ASCII + 140-byte multi-byte UTF-8).
    let act_ascii: RoomMessage =
        RoomMessage::try_from_slice(&to_bytes(&v["messages"]["room_act_ascii"]["borsh_bytes"]))
            .unwrap();
    assert!(matches!(act_ascii, RoomMessage::Act { .. }));
    let act_utf8: RoomMessage = RoomMessage::try_from_slice(&to_bytes(
        &v["messages"]["room_act_utf8_140"]["borsh_bytes"],
    ))
    .unwrap();
    let RoomMessage::Act { message, .. } = act_utf8 else {
        panic!("expected Act");
    };
    assert_eq!(message.len(), 140);
    room_core::validate_message(&message).expect("140-byte UTF-8 vector must validate");

    // Verify MintState, RoomState, EntryRecord, RoomReadReply, RoomGated.
    let ms = MintState::decode(&to_bytes(&v["states"]["mint_state"]["borsh_bytes"])).unwrap();
    assert_eq!(ms.uri, PIONEERS_ART_URI);
    assert_eq!(ms.minted, 12);

    let rs =
        room_core::RoomState::decode(&to_bytes(&v["states"]["room_state_active"]["borsh_bytes"]))
            .unwrap();
    assert_eq!((rs.total, rs.after_cutoff), (42, 7));

    let er = room_core::EntryRecord::decode(&to_bytes(
        &v["states"]["entry_record_utf8_140"]["borsh_bytes"],
    ))
    .unwrap();
    assert_eq!(er.number, 2);
    assert_eq!(er.message.len(), 140);

    let rr = room_core::RoomReadReply::try_from_slice(&to_bytes(
        &v["states"]["room_read_reply"]["borsh_bytes"],
    ))
    .unwrap();
    assert_eq!((rr.total, rr.after_cutoff), (42, 7));

    let ev = room_core::RoomGated::try_from_slice(&to_bytes(
        &v["events"]["room_gated_utf8_140"]["data_bytes"],
    ))
    .unwrap();
    assert_eq!(ev.number, 2);
    assert_eq!(ev.message.len(), 140);
}
