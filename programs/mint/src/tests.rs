// SPDX-License-Identifier: MIT OR Apache-2.0
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    clock_wire::{self, ClockMessage, ClockReply},
    config_pda, definition_pda, master_pda, master_seed,
    nft_wire::{MetadataStandard, NftMessage, NftMetadata},
    ClosePolicy, CloseReason, MintMessage, MintState, RoomMessage, RoomState,
    DEFAULT_CLOCK_GRANULARITY_MS, DEFAULT_MIN_AFTER_CUTOFF, DEFAULT_MIN_TOTAL,
    DEFAULT_OPEN_PERIOD_MS,
};
use nft_core::{NftCopy, NftMaster, NftState};

use crate::{mint, room};

const MINT_PROGRAM: AccountId = AccountId::new([0x11; 32]);
const ROOM_PROGRAM: AccountId = AccountId::new([0x22; 32]);
const STAGING: AccountId = AccountId::new([0x33; 32]);
const TREASURY: AccountId = AccountId::new([0x44; 32]);
const BUYER: AccountId = AccountId::new([0x55; 32]);
const ROOM_ACCT: AccountId = AccountId::new([0x66; 32]);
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

        for acct in [STAGING, TREASURY, BUYER, ROOM_ACCT] {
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
        self.accounts
            .entry(account)
            .or_default()
            .set_actor_state(NATIVE_TOKEN_PROGRAM_ID, native_token::encode_balance(amount));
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
        let exec = WholeExecution::new(ctx, entry, Vec::new(), None, &[])
            .map_err(|e| format!("{e:?}"))?;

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
                        other => return Err(EnvErr::Program(format!("unsupported clock {other:?}"))),
                    };
                    return Ok(resp.into_transition(input.clone()));
                }

                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if p == MINT_PROGRAM {
                        mint::handle_message(input)
                    } else if p == ROOM_PROGRAM {
                        room::handle_message(input)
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

    fn init_mint(
        &mut self,
        supply: u128,
        price: u128,
        opening_time_ms: u64,
        direct_master_pda: bool,
    ) -> Result<(), String> {
        let cfg = config_pda(&MINT_PROGRAM, &SALT);
        let def = definition_pda(&MINT_PROGRAM, &SALT);
        let mstr = master_pda(&MINT_PROGRAM, &SALT);
        let msg = MintMessage::Init {
            salt: SALT,
            name: "S1 Spike".to_owned(),
            printable_supply: supply,
            metadata: NftMetadata {
                standard: MetadataStandard::Simple,
                uri: "https://example.invalid/s1.json".to_owned(),
                creators: "lp0001".to_owned(),
            },
            price,
            treasury: TREASURY,
            room_actor: Actor::new(ROOM_ACCT, ROOM_PROGRAM),
            opening_time_ms,
            direct_master_pda,
        };
        self.run_public_tx(
            Actor::new(STAGING, MINT_PROGRAM),
            &msg,
            vec![
                (Actor::new(STAGING, MINT_PROGRAM), Authority::Signer),
                (Actor::new(STAGING, mint::NFT_PROGRAM), Authority::Signer),
                (Actor::new(cfg, MINT_PROGRAM), Authority::None),
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
            ],
            vec![STAGING],
        )
    }

    fn init_buyer_holding(&mut self, buyer: AccountId) -> Result<(), String> {
        let def = definition_pda(&MINT_PROGRAM, &SALT);
        self.run_public_tx(
            Actor::new(buyer, mint::NFT_PROGRAM),
            &NftMessage::InitializeHolding { definition: def },
            vec![
                (Actor::new(buyer, mint::NFT_PROGRAM), Authority::Signer),
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
            ],
            vec![buyer],
        )
    }

    fn bump_room(&mut self, count: u64, cutoff_ms: u64) -> Result<(), String> {
        self.run_public_tx(
            Actor::new(ROOM_ACCT, ROOM_PROGRAM),
            &RoomMessage::Bump { count, cutoff_ms },
            vec![
                (Actor::new(ROOM_ACCT, ROOM_PROGRAM), Authority::Signer),
                (clock_wire::clock_actor(), Authority::None),
            ],
            vec![ROOM_ACCT],
        )
    }

    fn claim(&mut self, buyer: AccountId) -> Result<(), String> {
        let cfg = config_pda(&MINT_PROGRAM, &SALT);
        let mstr = master_pda(&MINT_PROGRAM, &SALT);
        self.run_public_tx(
            Actor::new(cfg, MINT_PROGRAM),
            &MintMessage::Claim {
                payer: buyer,
                to: buyer,
            },
            vec![
                (Actor::new(cfg, MINT_PROGRAM), Authority::None),
                (clock_wire::clock_actor(), Authority::None),
                (Actor::new(ROOM_ACCT, ROOM_PROGRAM), Authority::None),
                (Actor::native_balance(buyer), Authority::Signer),
                (Actor::native_balance(TREASURY), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(buyer, mint::NFT_PROGRAM), Authority::None),
            ],
            vec![buyer],
        )
    }
}

#[test]
fn wire_codecs_match_upstream_nft_and_clock_crates_byte_for_byte() {
    let def = AccountId::new([1; 32]);
    let master = AccountId::new([2; 32]);
    let to = AccountId::new([3; 32]);

    assert_eq!(
        borsh::to_vec(&NftMessage::NewDefinition {
            name: "Demo".to_owned(),
            printable_supply: 42,
            metadata: NftMetadata {
                standard: MetadataStandard::Expanded,
                uri: "ipfs://cid".to_owned(),
                creators: "alice".to_owned(),
            },
            master,
        })
        .unwrap(),
        borsh::to_vec(&nft_core::Message::NewDefinition {
            name: "Demo".to_owned(),
            printable_supply: 42,
            metadata: nft_core::NftMetadata {
                standard: nft_core::MetadataStandard::Expanded,
                uri: "ipfs://cid".to_owned(),
                creators: "alice".to_owned(),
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
fn close_policy_enforces_open_period_and_dual_post_period_thresholds() {
    let opening = 1_000_000;
    let period = DEFAULT_OPEN_PERIOD_MS;
    let cutoff = opening + period;
    let policy = ClosePolicy {
        opening_time_ms: opening,
        open_period_ms: period,
        min_after_cutoff: DEFAULT_MIN_AFTER_CUTOFF,
        min_total: DEFAULT_MIN_TOTAL,
        clock_granularity_ms: DEFAULT_CLOCK_GRANULARITY_MS,
    };

    // Before opening time: closed.
    assert_eq!(
        policy.check_claim_open(opening - 1, 0, 0),
        Err(CloseReason::NotYetOpen)
    );
    // During first 31 days: always open, even if counters exceed thresholds.
    assert_eq!(policy.check_claim_open(opening, 200, 50), Ok(()));
    assert_eq!(policy.check_claim_open(cutoff - 1, 200, 50), Ok(()));
    // At/after day 31: still open unless BOTH total >= 100 AND after_cutoff >= 20.
    assert_eq!(policy.check_claim_open(cutoff, 100, 19), Ok(()));
    assert_eq!(policy.check_claim_open(cutoff, 99, 20), Ok(()));
    assert_eq!(policy.check_claim_open(cutoff, 50, 0), Ok(()));
    // Both thresholds met at/after cutoff: closed.
    assert_eq!(
        policy.check_claim_open(cutoff, 100, 20),
        Err(CloseReason::ClosedAfterPeriod)
    );
    assert_eq!(
        policy.check_claim_open(cutoff + 10_000, 150, 25),
        Err(CloseReason::ClosedAfterPeriod)
    );
}

#[test]
fn q1_direct_new_definition_with_master_pda_fails_admission_and_master_authorization() {
    // Case A: brand-new (unadmitted) master_pda fails admission when nft calls InitMaster.
    let mut chain = TestChain::new(10_000);
    let err = chain
        .init_mint(10, 500, 10_000, true)
        .expect_err("direct NewDefinition { master: master_pda } must fail on unadmitted PDA");
    assert!(
        err.contains("declared public but not admitted"),
        "unexpected error: {err}"
    );
    let cfg = config_pda(&MINT_PROGRAM, &SALT);
    assert!(chain.actor_state(cfg, MINT_PROGRAM).is_empty());

    // Case B: even if master_pda is already admitted on-chain, init_master panics because
    // NewDefinition never received a grant over Actor(master_pda, NFT_PROGRAM) to lend.
    let mstr = master_pda(&MINT_PROGRAM, &SALT);
    chain.admitted.insert(mstr);
    let err = chain
        .init_mint(10, 500, 10_000, true)
        .expect_err("direct NewDefinition { master: master_pda } must fail authorization");
    assert!(
        err.contains("master account must authorize its creation"),
        "unexpected error: {err}"
    );
    assert!(chain.actor_state(cfg, MINT_PROGRAM).is_empty());
}

#[test]
fn q1_staging_init_gives_master_pda_ownership_in_one_tx_and_allows_print() {
    let mut chain = TestChain::new(10_000);
    chain.fund(BUYER, 1_000);
    chain
        .init_mint(5, 300, 10_000, false)
        .expect("1-tx staging init must succeed");

    let cfg = config_pda(&MINT_PROGRAM, &SALT);
    let def = definition_pda(&MINT_PROGRAM, &SALT);
    let mstr = master_pda(&MINT_PROGRAM, &SALT);

    let mint_state = MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM)).unwrap();
    assert_eq!(mint_state.definition, def);
    assert_eq!(mint_state.master, mstr);
    assert_eq!(mint_state.minted, 0);

    let mstr_nft = NftState::decode(&chain.actor_state(mstr, mint::NFT_PROGRAM)).unwrap();
    assert_eq!(
        mstr_nft,
        NftState::Master(NftMaster {
            definition_id: def,
            print_balance: 5,
        })
    );
    let staging_nft = NftState::decode(&chain.actor_state(STAGING, mint::NFT_PROGRAM)).unwrap();
    assert_eq!(
        staging_nft,
        NftState::Master(NftMaster {
            definition_id: def,
            print_balance: 0,
        })
    );

    // Initialize buyer holding and claim one copy.
    chain.init_buyer_holding(BUYER).unwrap();
    chain.claim(BUYER).expect("public claim must succeed");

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
fn q2_claim_is_atomic_when_payment_or_print_fails() {
    let mut chain = TestChain::new(10_000);
    let def = definition_pda(&MINT_PROGRAM, &SALT);
    let mstr = master_pda(&MINT_PROGRAM, &SALT);

    // Supply 2 => only 1 printable copy (master keeps its own unit of 1).
    chain.init_mint(2, 500, 10_000, false).unwrap();

    // Case 1: Print fails (buyer holding not initialized) => payment does not happen.
    chain.fund(BUYER, 1_000);
    let err = chain
        .claim(BUYER)
        .expect_err("claim to uninitialized holding must fail");
    assert!(
        err.contains("recipient has no NFT holding"),
        "unexpected error: {err}"
    );
    assert_eq!(chain.balance(BUYER), 1_000);
    assert_eq!(chain.balance(TREASURY), 0);
    assert_eq!(
        NftState::decode(&chain.actor_state(mstr, mint::NFT_PROGRAM)),
        Some(NftState::Master(NftMaster {
            definition_id: def,
            print_balance: 2,
        }))
    );

    // Case 2: Payment fails (insufficient balance) => print does not happen.
    let poor_buyer = AccountId::new([0x88; 32]);
    chain.fund(poor_buyer, 499);
    chain.init_buyer_holding(poor_buyer).unwrap();
    let err = chain
        .claim(poor_buyer)
        .expect_err("claim with insufficient balance must fail");
    assert!(err.contains("holds less"), "unexpected error: {err}");
    assert_eq!(chain.balance(poor_buyer), 499);
    assert_eq!(chain.balance(TREASURY), 0);
    assert_eq!(
        NftState::decode(&chain.actor_state(poor_buyer, mint::NFT_PROGRAM)),
        Some(NftState::Copy(NftCopy {
            definition_id: def,
            owned: false,
        }))
    );
    assert_eq!(
        NftState::decode(&chain.actor_state(mstr, mint::NFT_PROGRAM)),
        Some(NftState::Master(NftMaster {
            definition_id: def,
            print_balance: 2,
        }))
    );

    // Case 3: Successful claim exhausts printable supply (print_balance 2 -> 1).
    chain.init_buyer_holding(BUYER).unwrap();
    chain.claim(BUYER).unwrap();
    assert_eq!(chain.balance(BUYER), 500);
    assert_eq!(chain.balance(TREASURY), 500);

    // Case 4: Print fails (sold out, print_balance == 1) => payment does not happen.
    let buyer2 = AccountId::new([0x99; 32]);
    chain.fund(buyer2, 1_000);
    chain.init_buyer_holding(buyer2).unwrap();
    let err = chain.claim(buyer2).expect_err("sold-out claim must fail");
    assert!(
        err.contains("insufficient print balance"),
        "unexpected error: {err}"
    );
    assert_eq!(chain.balance(buyer2), 1_000);
    assert_eq!(chain.balance(TREASURY), 500);
}

#[test]
fn q4_room_counters_and_clock_drive_close_switch() {
    let opening = 10_000;
    let cutoff = opening + DEFAULT_OPEN_PERIOD_MS;
    let mut chain = TestChain::new(opening);
    chain.init_mint(10, 100, opening, false).unwrap();

    // Bump 81 entries before day 31: total = 81, after_cutoff = 0.
    chain.bump_room(81, cutoff).unwrap();
    let rs = RoomState::decode(&chain.actor_state(ROOM_ACCT, ROOM_PROGRAM));
    assert_eq!((rs.total, rs.after_cutoff), (81, 0));

    // Claim before cutoff succeeds.
    let b1 = AccountId::new([0xA1; 32]);
    chain.fund(b1, 500);
    chain.init_buyer_holding(b1).unwrap();
    chain.claim(b1).unwrap();

    // Advance past day 31; bump 19 entries => total = 100, after_cutoff = 19 (< 20): STILL OPEN.
    chain.set_time(cutoff + 1_000);
    chain.bump_room(19, cutoff).unwrap();
    let rs = RoomState::decode(&chain.actor_state(ROOM_ACCT, ROOM_PROGRAM));
    assert_eq!((rs.total, rs.after_cutoff), (100, 19));

    let b2 = AccountId::new([0xA2; 32]);
    chain.fund(b2, 500);
    chain.init_buyer_holding(b2).unwrap();
    chain
        .claim(b2)
        .expect("claim must stay open while after_cutoff < 20");
    assert_eq!(chain.balance(b2), 400);

    // Bump 1 more entry => total = 101 (>= 100), after_cutoff = 20 (>= 20): CLOSED!
    chain.bump_room(1, cutoff).unwrap();
    let rs = RoomState::decode(&chain.actor_state(ROOM_ACCT, ROOM_PROGRAM));
    assert_eq!((rs.total, rs.after_cutoff), (101, 20));

    let b3 = AccountId::new([0xA3; 32]);
    chain.fund(b3, 500);
    chain.init_buyer_holding(b3).unwrap();
    let err = chain
        .claim(b3)
        .expect_err("claim must refuse once closed after period");
    assert!(err.contains("mint: closed"), "unexpected error: {err}");
    // Buyer was not charged.
    assert_eq!(chain.balance(b3), 500);
}

#[test]
fn q4_before_opening_refuses_and_after_cutoff_below_total_stays_open() {
    let opening = 50_000;
    let cutoff = opening + DEFAULT_OPEN_PERIOD_MS;
    let mut chain = TestChain::new(opening - 1);
    chain.init_mint(5, 100, opening, false).unwrap();

    // Before opening_time_ms: Claim refuses (`mint: not yet open`).
    chain.fund(BUYER, 500);
    chain.init_buyer_holding(BUYER).unwrap();
    let err = chain
        .claim(BUYER)
        .expect_err("claim before opening_time_ms must fail");
    assert!(
        err.contains("mint: not yet open"),
        "unexpected error: {err}"
    );
    assert_eq!(chain.balance(BUYER), 500);

    // After cutoff with after_cutoff=25 (>= 20) but total=25 (< 100): STILL OPEN.
    chain.set_time(cutoff + 5_000);
    chain.bump_room(25, cutoff).unwrap();
    let rs = RoomState::decode(&chain.actor_state(ROOM_ACCT, ROOM_PROGRAM));
    assert_eq!((rs.total, rs.after_cutoff), (25, 25));
    chain
        .claim(BUYER)
        .expect("claim must stay open while total < 100 even when after_cutoff >= 20");
    assert_eq!(chain.balance(BUYER), 400);
}

#[test]
fn unauthorized_init_and_room_bump_are_refused() {
    let mut chain = TestChain::new(10_000);
    let cfg = config_pda(&MINT_PROGRAM, &SALT);
    let def = definition_pda(&MINT_PROGRAM, &SALT);
    let mstr = master_pda(&MINT_PROGRAM, &SALT);
    let msg = MintMessage::Init {
        salt: SALT,
        name: "Unauthorized".to_owned(),
        printable_supply: 5,
        metadata: NftMetadata {
            standard: MetadataStandard::Simple,
            uri: String::new(),
            creators: String::new(),
        },
        price: 100,
        treasury: TREASURY,
        room_actor: Actor::new(ROOM_ACCT, ROOM_PROGRAM),
        opening_time_ms: 10_000,
        direct_master_pda: false,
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
        .expect_err("unauthorized Init must fail");
    assert!(
        err.contains("Init root must be authorized"),
        "unexpected error: {err}"
    );

    let err = chain
        .run_public_tx(
            Actor::new(ROOM_ACCT, ROOM_PROGRAM),
            &RoomMessage::Bump {
                count: 1,
                cutoff_ms: 20_000,
            },
            vec![
                (Actor::new(ROOM_ACCT, ROOM_PROGRAM), Authority::None),
                (clock_wire::clock_actor(), Authority::None),
            ],
            Vec::new(),
        )
        .expect_err("unauthorized room Bump must fail");
    assert!(
        err.contains("bump must be authorized"),
        "unexpected error: {err}"
    );
}

#[test]
fn q1_attaching_unheld_master_pda_grant_is_rejected_by_executor() {
    // Demonstrates the second half of Q1: a program cannot attach `.with_grants([nft(master_pda)])`
    // because the executor rejects any grant not already in `input.grants` with `UnheldGrant`.
    let mstr = master_pda(&MINT_PROGRAM, &SALT);
    let def = definition_pda(&MINT_PROGRAM, &SALT);
    let cfg = config_pda(&MINT_PROGRAM, &SALT);
    let mstr_nft = Actor::new(mstr, mint::NFT_PROGRAM);
    let def_nft = Actor::new(def, mint::NFT_PROGRAM);
    let cfg_actor = Actor::new(cfg, MINT_PROGRAM);

    let ctx = PublicExecutionContext::new(
        vec![
            (cfg_actor, Authority::None),
            (def_nft, Authority::None),
            (mstr_nft, Authority::None),
        ],
        Vec::new(),
    );
    let entry = TransactionEntry::Sync(RootCall {
        to: cfg_actor,
        message: Vec::new(),
    });
    let exec = WholeExecution::new(ctx, entry, Vec::new(), None, &[]).unwrap();

    struct ForgerEnv {
        def_nft: Actor,
        mstr_nft: Actor,
    }
    impl ExecutionEnvironment for ForgerEnv {
        type Error = ExecutionError;
        fn handle_message(
            &mut self,
            input: &ReceiveInput,
            _view: &TransitionView<'_>,
        ) -> Result<Transition, Self::Error> {
            let msg = SyncMessage::new(self.def_nft, &0u8)
                .with_pda_seeds([master_seed(&SALT)])
                .with_grants([self.mstr_nft]);
            Ok(Response::keep_state().send(msg).into_transition(input.clone()))
        }
        fn public_actor_state(&mut self, _actor: Actor) -> Result<ActorState, Self::Error> {
            Ok(ActorState::empty())
        }
        fn admits(&mut self, _account_id: AccountId) -> Result<bool, Self::Error> {
            Ok(true)
        }
    }

    let mut env = ForgerEnv { def_nft, mstr_nft };
    let err = exec.execute(&mut env).err().expect("must reject unheld grant");
    assert!(
        matches!(err, ExecutionError::UnheldGrant { actor } if actor == mstr_nft),
        "expected UnheldGrant({mstr_nft:?}), got {err:?}"
    );
    let _ = HashMap::<AccountId, ActorState>::new();
}
