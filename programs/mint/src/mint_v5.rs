// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers mint program v5: each copy is made from a prompt its claimer typed, and no two
//! copies of a collection have the same words.
//!
//! A separate program build (guest bin `lp0001-mint-v5`); the earlier ones are unchanged. `Init`,
//! the config and the copy record are v4's, handled by v4's own code. `Claim` has v4's bytes and
//! its `note` is the prompt, kept as typed in the copy's record. The program works out the
//! prompt's words itself (`mintable_words`) and takes `words_pda(config, words)`; when that is
//! taken already the whole claim is refused, so nothing is printed, counted or paid.
//!
//! - The prompt is the claimer's own, so it needs no minter. A collection may still name one:
//!   then only the minter claims, as in v3 and v4.
//! - Readers must treat the prompt as someone else's text.

use borsh::BorshDeserialize as _;
use lee_core::{
    account::{AccountId, Actor},
    native_token,
    program::{ReceiveInput, Response, SyncMessage},
};
use mint_core::{
    copy_pda, copy_seed, master_seed, mintable_words, nft_wire::NftMessage, words_pda, words_seed,
    MintInternalV4, MintInternalV5, MintMessageV4, MintStateV3, WordsRecord, WORDS_RECORD_VERSION,
};

use crate::{mint::NFT_PROGRAM, mint_v4};

/// Guest entry point for the mint v5 program.
pub fn handle_message(input: &ReceiveInput) -> Response {
    if input.from.is_none() {
        if let Ok(MintMessageV4::Claim { payer, to, note }) =
            MintMessageV4::try_from_slice(&input.message)
        {
            return claim_root(input, payer, to, note);
        }
    } else if input.from_own_program() {
        if let Ok(MintInternalV5::TakeWords {
            holding,
            number,
            words,
        }) = MintInternalV5::try_from_slice(&input.message)
        {
            return take_words(input, holding, number, &words);
        }
    }
    // Init, InitConfig, RecordCopy and every refusal of an unknown message or sender: v4's.
    mint_v4::handle_message(input)
}

fn take_words(input: &ReceiveInput, holding: AccountId, number: u64, words: &[u8]) -> Response {
    assert!(input.pre_state.is_empty(), "mint: these words are taken");
    let mint_program = input.receiver.program_account_id;
    let from = input.from.expect("mint: TakeWords needs a sender");
    assert_eq!(
        from.program_account_id, mint_program,
        "mint: TakeWords must come from the mint program"
    );
    let config = from.account_id;
    assert_eq!(
        input.receiver.account_id,
        words_pda(&mint_program, &config, words),
        "mint: TakeWords must target the words PDA"
    );
    Response::set_state(
        WordsRecord {
            version: WORDS_RECORD_VERSION,
            config,
            holding,
            number,
        }
        .encode(),
    )
}

fn claim_root(input: &ReceiveInput, payer: AccountId, to: AccountId, prompt: Vec<u8>) -> Response {
    let words = mintable_words(&prompt)
        .expect("mint: a prompt is 1 to 120 plain characters with a word in it");
    let mut state = MintStateV3::decode(&input.pre_state).expect("mint: config not initialized");

    // The minter gate, as in v3 and v4.
    if let Some(minter) = state.minter {
        assert!(
            payer == minter,
            "mint: only this collection's minter may claim"
        );
        assert!(
            input.grants.contains(&Actor::native_balance(minter)),
            "mint: the minter must sign the claim"
        );
    }

    state.minted = state
        .minted
        .checked_add(1)
        .expect("mint: minted count overflows");

    let holding_actor = Actor::new(to, NFT_PROGRAM);
    let config = input.receiver.account_id;
    let mint_program = input.receiver.program_account_id;

    // TakeWords, then v4's order: Transfer (price > 0) -> optional folded InitializeHolding ->
    // PrintNft -> RecordCopy. Any refusal reverts the whole transaction, `minted` included.
    let mut response = Response::set_state(state.encode()).send(
        SyncMessage::new(
            Actor::new(words_pda(&mint_program, &config, &words), mint_program),
            &MintInternalV5::TakeWords {
                holding: to,
                number: state.minted,
                words: words.clone(),
            },
        )
        .with_pda_seeds([words_seed(&config, &words)]),
    );

    if state.price > 0 {
        response = response.send(
            SyncMessage::new(
                Actor::native_balance(payer),
                &native_token::Message::Transfer {
                    to: state.treasury,
                    amount: state.price,
                },
            )
            .with_lent_grant(input),
        );
    }

    if input.grants.contains(&holding_actor) {
        response = response.send(
            SyncMessage::new(
                holding_actor,
                &NftMessage::InitializeHolding {
                    definition: state.definition,
                },
            )
            .with_lent_grant(input),
        );
    }

    response
        .send(
            SyncMessage::new(
                Actor::new(state.master, NFT_PROGRAM),
                &NftMessage::PrintNft { to },
            )
            .with_pda_seeds([master_seed(&state.salt, &state.staging)]),
        )
        .send(
            SyncMessage::new(
                Actor::new(copy_pda(&mint_program, &config, &to), mint_program),
                &MintInternalV4::RecordCopy {
                    holding: to,
                    number: state.minted,
                    note: prompt,
                },
            )
            .with_pda_seeds([copy_seed(&config, &to)]),
        )
}
