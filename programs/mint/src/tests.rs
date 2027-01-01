// SPDX-License-Identifier: MIT OR Apache-2.0
use std::collections::{BTreeMap, BTreeSet};

use lee_core::{
    account::{AccountData, AccountId, Actor, ActorState},
    execution_state::{
        Authority, ExecutionEnvironment, ExecutionError, PublicExecutionContext, TransactionEntry,
        TransitionView, WholeExecution,
    },
    native_token::{self, NATIVE_TOKEN_PROGRAM_ID},
    program::{ReceiveInput, Response, Transition},
    RootCall,
};
use mint_core::{
    config_pda, copy_pda, definition_pda, master_pda,
    nft_wire::{MetadataStandard, NftMessage, NftMetadata},
    CopyRecord, MintInternal, MintMessage, MintState, COPY_RECORD_VERSION, DEFAULT_PIONEERS_COPIES,
    DEFAULT_PIONEERS_SUPPLY, MINT_STATE_VERSION, PIONEERS_ART_URI,
};
use nft_core::{NftCopy, NftDefinition, NftMaster, NftState};
use room_core::RoomMessage;

use crate::mint;

pub(crate) const MINT_PROGRAM: AccountId = AccountId::new([0x11; 32]);
pub(crate) const STAGING: AccountId = AccountId::new([0x33; 32]);
pub(crate) const ATTACKER: AccountId = AccountId::new([0x3A; 32]);
pub(crate) const TREASURY: AccountId = AccountId::new([0x44; 32]);
pub(crate) const BUYER: AccountId = AccountId::new([0x55; 32]);
pub(crate) const SALT: [u8; 32] = [0x77; 32];

pub(crate) struct TestChain {
    pub(crate) accounts: BTreeMap<AccountId, AccountData>,
    pub(crate) admitted: BTreeSet<AccountId>,
    /// The mint program's handler: v1/v2 (`mint`), v3 (`mint_v3`) or v4 (`mint_v4`).
    mint_handler: fn(&ReceiveInput) -> Response,
}

impl TestChain {
    pub(crate) fn new() -> Self {
        Self::with_handler(mint::handle_message)
    }

    /// A chain whose `MINT_PROGRAM` runs the mint v3 handler.
    pub(crate) fn new_v3() -> Self {
        Self::with_handler(crate::mint_v3::handle_message)
    }

    /// A chain whose `MINT_PROGRAM` runs the mint v4 handler.
    pub(crate) fn new_v4() -> Self {
        Self::with_handler(crate::mint_v4::handle_message)
    }

    /// A chain whose `MINT_PROGRAM` runs the mint v5 handler.
    pub(crate) fn new_v5() -> Self {
        Self::with_handler(crate::mint_v5::handle_message)
    }

    /// A chain whose `MINT_PROGRAM` runs the mint v6 handler.
    pub(crate) fn new_v6() -> Self {
        Self::with_handler(crate::mint_v6::handle_message)
    }

    pub(crate) fn with_handler(mint_handler: fn(&ReceiveInput) -> Response) -> Self {
        let mut admitted = BTreeSet::new();
        for acct in [STAGING, ATTACKER, TREASURY, BUYER] {
            admitted.insert(acct);
        }
        Self {
            accounts: BTreeMap::new(),
            admitted,
            mint_handler,
        }
    }

    pub(crate) fn fund(&mut self, account: AccountId, amount: u128) {
        self.accounts.entry(account).or_default().set_actor_state(
            NATIVE_TOKEN_PROGRAM_ID,
            native_token::encode_balance(amount),
        );
        self.admitted.insert(account);
    }

    pub(crate) fn balance(&self, account: AccountId) -> u128 {
        self.accounts
            .get(&account)
            .and_then(|d| d.native_balance().ok())
            .unwrap_or(0)
    }

    pub(crate) fn actor_state(&self, account: AccountId, program: AccountId) -> Vec<u8> {
        self.accounts
            .get(&account)
            .map(|d| d.actor_state(program).to_vec())
            .unwrap_or_default()
    }

    /// Runs one public transaction. `signers` stands for the accounts whose signatures the
    /// transaction carries (`authorized_accounts`, which LEZ ties to the verified witnesses).
    pub(crate) fn run_public_tx<M: borsh::BorshSerialize>(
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
            mint_handler: fn(&ReceiveInput) -> Response,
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

                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if p == MINT_PROGRAM {
                        (self.mint_handler)(input)
                    } else if p == mint::NFT_PROGRAM {
                        nft_program::handle_message(input)
                    } else if p == clock_core::clock_account_id() {
                        crate::tests_v6::clock_program(input)
                    } else {
                        panic!("unknown test program {p}");
                    }
                }));
                match res {
                    Ok(response) => {
                        let transition = response.into_transition(input.clone());
                        crate::tests_v6::save_for_measuring(&transition);
                        Ok(transition)
                    }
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

        let mint_handler = self.mint_handler;
        let mut env = Env {
            chain: self,
            mint_handler,
        };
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

    pub(crate) fn claim_with_options(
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
                (Actor::native_balance(buyer), Authority::Signer),
                (Actor::native_balance(TREASURY), Authority::None),
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(buyer, mint::NFT_PROGRAM), hold_auth),
                (
                    Actor::new(copy_pda(&MINT_PROGRAM, &cfg, &buyer), MINT_PROGRAM),
                    Authority::None,
                ),
            ],
            vec![buyer],
        )
    }
}

#[test]
fn wire_codecs_and_chunktech_cid_fit_upstream_nft_limits() {
    assert_eq!(DEFAULT_PIONEERS_SUPPLY, 11_112);
    assert_eq!(DEFAULT_PIONEERS_COPIES, 11_111);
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
            printable_supply: DEFAULT_PIONEERS_SUPPLY,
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
            printable_supply: DEFAULT_PIONEERS_SUPPLY,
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
}

#[test]
fn staging_init_stores_config_with_chunktech_cid_and_folds_initialize_holding_on_claim() {
    let mut chain = TestChain::new();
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
}

#[test]
fn init_front_run_with_another_signer_cannot_hijack_our_salt() {
    let mut chain = TestChain::new();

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
        .init_mint_as(STAGING, DEFAULT_PIONEERS_SUPPLY, 0, TREASURY)
        .expect("legitimate staging Init must still succeed after attacker front-run");

    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let state = MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM)).unwrap();
    assert_eq!(state.staging, STAGING);
    assert_eq!(state.price, 0);
    assert_eq!(state.supply, DEFAULT_PIONEERS_SUPPLY);
    assert_eq!(state.treasury, TREASURY);

    // Re-initializing the same (SALT, STAGING) is refused.
    let err = chain
        .init_mint_as(STAGING, DEFAULT_PIONEERS_SUPPLY, 0, TREASURY)
        .expect_err("duplicate Init must fail");
    assert!(
        err.contains("mint: config already initialized"),
        "unexpected error: {err}"
    );
}

#[test]
fn unauthorized_init_is_refused() {
    let mut chain = TestChain::new();
    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let def = definition_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let mstr = master_pda(&MINT_PROGRAM, &SALT, &STAGING);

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
}

#[test]
fn claim_refuses_already_holding_sold_out_uninit_without_grant_and_insufficient_balance() {
    let mut chain = TestChain::new();
    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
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
    assert_eq!(
        MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM))
            .unwrap()
            .minted,
        0
    );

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
    assert_eq!(
        MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM))
            .unwrap()
            .minted,
        1
    );

    // Case 4: Sold out (print_balance == 1) -> NFT program refuses atomically, buyer2 NOT charged,
    // and minted count stays 1!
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
    assert_eq!(
        MintState::decode(&chain.actor_state(cfg, MINT_PROGRAM))
            .unwrap()
            .minted,
        1
    );

    // Case 5: Already holding (increase print_balance temporarily to isolate already-holding check).
    let m_state = NftMaster {
        definition_id: def,
        print_balance: 3,
    };
    chain
        .accounts
        .entry(mstr)
        .or_default()
        .set_actor_state(mint::NFT_PROGRAM, NftState::Master(m_state).encode().into());
    let err = chain
        .claim_with_options(BUYER, true)
        .expect_err("claim when already holding must fail");
    assert!(
        err.contains("recipient already holds an NFT"),
        "unexpected error: {err}"
    );
    assert_eq!(chain.balance(BUYER), 1_000);
    assert_eq!(chain.balance(TREASURY), 500);
}

#[test]
fn claim_emits_only_payment_holding_and_print_with_minimal_grants() {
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
        name: "Logos Pioneers".to_owned(),
        uri: PIONEERS_ART_URI.to_owned(),
        supply: 100,
        minted: 0,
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
    // 4 siblings (no clock, no room, no VerifyOpen): Transfer, InitializeHolding, PrintNft,
    // RecordCopy (v2).
    assert_eq!(resp.sync_messages.len(), 4);
    assert_eq!(
        resp.sync_messages[0].grants,
        BTreeSet::from([Actor::native_balance(BUYER)]),
        "native transfer gets only payer balance grant"
    );
    assert_eq!(
        resp.sync_messages[1].grants,
        BTreeSet::from([Actor::new(BUYER, mint::NFT_PROGRAM)]),
        "InitializeHolding gets only buyer NFT grant"
    );
    assert!(
        resp.sync_messages[2].grants.is_empty(),
        "PrintNft uses master PDA seed, 0 user grants"
    );
    assert!(
        resp.sync_messages[3].grants.is_empty(),
        "RecordCopy uses the copy PDA seed, 0 user grants"
    );
    assert_eq!(
        resp.sync_messages[3].to,
        Actor::new(copy_pda(&MINT_PROGRAM, &cfg, &BUYER), MINT_PROGRAM)
    );
}

#[test]
fn claim_with_zero_price_skips_native_transfer_and_prints_without_balance_grant() {
    let mut chain = TestChain::new();
    chain.init_mint(5, 0).expect("price-0 init must succeed");

    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let def = definition_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let mstr = master_pda(&MINT_PROGRAM, &SALT, &STAGING);

    // 1. Direct handler check: price == 0 emits 3 siblings (InitializeHolding + PrintNft +
    //    RecordCopy).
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
    assert_eq!(resp.sync_messages.len(), 3);
    assert!(resp
        .sync_messages
        .iter()
        .all(|m| m.to.program_account_id != NATIVE_TOKEN_PROGRAM_ID));

    // 2. End-to-end execution: buyer has 0 balance, NO native balance grant, and NO clock/room/treasury
    //    declared in the transaction — claim still initializes holding & prints in 1 tx!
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
                (Actor::new(def, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(mstr, mint::NFT_PROGRAM), Authority::None),
                (Actor::new(BUYER, mint::NFT_PROGRAM), Authority::Signer),
                (
                    Actor::new(copy_pda(&MINT_PROGRAM, &cfg, &BUYER), MINT_PROGRAM),
                    Authority::None,
                ),
            ],
            vec![BUYER],
        )
        .expect("price-0 claim must succeed without native transfer, clock, or room");

    assert_eq!(chain.balance(BUYER), 0);
    assert_eq!(chain.balance(TREASURY), 0);
    assert_eq!(
        NftState::decode(&chain.actor_state(BUYER, mint::NFT_PROGRAM)),
        Some(NftState::Copy(NftCopy {
            definition_id: def,
            owned: true,
        }))
    );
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

    // Verify RoomMessage::Act (empty + ASCII + 140-byte multi-byte UTF-8).
    let act_empty: RoomMessage =
        RoomMessage::try_from_slice(&to_bytes(&v["messages"]["room_act_empty"]["borsh_bytes"]))
            .unwrap();
    let RoomMessage::Act {
        message: empty_msg, ..
    } = act_empty
    else {
        panic!("expected Act");
    };
    assert!(empty_msg.is_empty());
    room_core::validate_message(&empty_msg).expect("empty note vector must validate");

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

    // Verify MintState, RoomState, EntryRecord (empty, ASCII, 140B), RoomReadReply, RoomGated.
    let ms = MintState::decode(&to_bytes(&v["states"]["mint_state"]["borsh_bytes"])).unwrap();
    assert_eq!(ms.uri, PIONEERS_ART_URI);
    assert_eq!(ms.supply, DEFAULT_PIONEERS_SUPPLY);
    assert_eq!(ms.minted, 12);

    let rs =
        room_core::RoomState::decode(&to_bytes(&v["states"]["room_state_active"]["borsh_bytes"]))
            .unwrap();
    assert_eq!((rs.total, rs.cap, rs.first_line), (42, 1_111, 111));

    let er_empty = room_core::EntryRecord::decode(&to_bytes(
        &v["states"]["entry_record_empty"]["borsh_bytes"],
    ))
    .unwrap();
    assert_eq!(er_empty.number, 3);
    assert_eq!(er_empty.block_id, 20_414);
    assert!(er_empty.message.is_empty());

    let er = room_core::EntryRecord::decode(&to_bytes(
        &v["states"]["entry_record_utf8_140"]["borsh_bytes"],
    ))
    .unwrap();
    assert_eq!(er.number, 2);
    assert_eq!(er.block_id, 20_413);
    assert_eq!(er.message.len(), 140);

    let rr = room_core::RoomReadReply::try_from_slice(&to_bytes(
        &v["states"]["room_read_reply"]["borsh_bytes"],
    ))
    .unwrap();
    assert_eq!((rr.total, rr.cap, rr.first_line), (42, 1_111, 111));

    let ev = room_core::RoomGated::try_from_slice(&to_bytes(
        &v["events"]["room_gated_utf8_140"]["data_bytes"],
    ))
    .unwrap();
    assert_eq!(ev.number, 2);
    assert_eq!(ev.message.len(), 140);
}

#[test]
fn faucet_pda_and_state_vectors_match_rust() {
    let v: serde_json::Value =
        serde_json::from_str(include_str!("../../../vectors/pioneers-vectors.json")).unwrap();
    let from_hex32 = |s: &str| -> [u8; 32] {
        assert_eq!(s.len(), 64);
        let mut out = [0_u8; 32];
        for i in 0..32 {
            out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap();
        }
        out
    };
    let inp = &v["pdas"]["inputs"];
    let mint_prog = AccountId::new(from_hex32(inp["mint_program_hex"].as_str().unwrap()));
    let room_prog = AccountId::new(from_hex32(inp["room_program_hex"].as_str().unwrap()));
    let salt = from_hex32(inp["salt_hex"].as_str().unwrap());
    let staging = AccountId::new(from_hex32(inp["staging_hex"].as_str().unwrap()));
    let actor = AccountId::new(from_hex32(inp["actor_hex"].as_str().unwrap()));

    let mint_v = &v["pdas"]["mint"];
    assert_eq!(
        config_pda(&mint_prog, &salt, &staging).to_string(),
        mint_v["config_pda_b58"].as_str().unwrap()
    );
    assert_eq!(
        definition_pda(&mint_prog, &salt, &staging).to_string(),
        mint_v["definition_pda_b58"].as_str().unwrap()
    );
    assert_eq!(
        master_pda(&mint_prog, &salt, &staging).to_string(),
        mint_v["master_pda_b58"].as_str().unwrap()
    );

    let room_v = &v["pdas"]["room"];
    assert_eq!(
        room_core::actor_marker_pda(&room_prog, &actor).to_string(),
        room_v["actor_marker_pda_b58"].as_str().unwrap()
    );
    assert_eq!(
        room_core::room_state_pda(&room_prog).to_string(),
        room_v["room_state_pda_b58"].as_str().unwrap()
    );

    // Pin MintState Borsh roundtrip and ActorMarker fixed 41-byte Borsh layout.
    let ms_bytes: Vec<u8> = v["states"]["mint_state"]["borsh_bytes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_u64().unwrap() as u8)
        .collect();
    let ms = MintState::decode(&ms_bytes).unwrap();
    assert_eq!(ms.encode(), ms_bytes);

    let marker = room_core::ActorMarker {
        version: room_core::MARKER_VERSION,
        slot: [0x51; 32],
        block_time_ms: 1_797_500_012_345,
    };
    let marker_bytes = marker.encode();
    assert_eq!(marker_bytes.len(), 41);
    assert_eq!(marker_bytes[0], 1);
    assert_eq!(&marker_bytes[1..33], &[0x51; 32]);
    assert_eq!(
        u64::from_le_bytes(marker_bytes[33..41].try_into().unwrap()),
        1_797_500_012_345
    );
}

#[test]
fn each_claim_records_its_copy_number_once() {
    let mut chain = TestChain::new();
    chain.init_mint(4, 0).unwrap();
    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let b2 = AccountId::new([0x66; 32]);
    chain.admitted.insert(b2);

    chain.claim_with_options(BUYER, true).unwrap();
    chain.claim_with_options(b2, true).unwrap();
    for (holding, number) in [(BUYER, 1), (b2, 2)] {
        let rec = CopyRecord::decode(
            &chain.actor_state(copy_pda(&MINT_PROGRAM, &cfg, &holding), MINT_PROGRAM),
        )
        .expect("copy record");
        assert_eq!(
            rec,
            CopyRecord {
                version: COPY_RECORD_VERSION,
                config: cfg,
                holding,
                number,
            }
        );
    }

    // A second claim into a holding that has a copy is refused; its record stays #1.
    let err = chain.claim_with_options(BUYER, true).unwrap_err();
    assert!(err.contains("already holds"), "unexpected error: {err}");
    let rec =
        CopyRecord::decode(&chain.actor_state(copy_pda(&MINT_PROGRAM, &cfg, &BUYER), MINT_PROGRAM))
            .unwrap();
    assert_eq!(rec.number, 1);
}

#[test]
fn record_copy_refuses_overwrite_wrong_target_and_outside_senders() {
    let cfg = config_pda(&MINT_PROGRAM, &SALT, &STAGING);
    let target = copy_pda(&MINT_PROGRAM, &cfg, &BUYER);
    let msg = borsh::to_vec(&MintInternal::RecordCopy {
        holding: BUYER,
        number: 7,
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
        std::panic::catch_unwind(|| mint::handle_message(&input))
    };
    // OK from the config actor to the right PDA.
    assert!(call(target, Actor::new(cfg, MINT_PROGRAM), Vec::new()).is_ok());
    // Never overwrites.
    let existing = CopyRecord {
        version: COPY_RECORD_VERSION,
        config: cfg,
        holding: BUYER,
        number: 1,
    }
    .encode();
    assert!(call(target, Actor::new(cfg, MINT_PROGRAM), existing).is_err());
    // Wrong target account (not this config's copy PDA for the holding).
    let other_cfg = AccountId::new([0x12; 32]);
    assert!(call(target, Actor::new(other_cfg, MINT_PROGRAM), Vec::new()).is_err());
    // From another program: refused before decoding.
    assert!(call(target, Actor::new(cfg, mint::NFT_PROGRAM), Vec::new()).is_err());
}
