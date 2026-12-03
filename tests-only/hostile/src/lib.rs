// SPDX-License-Identifier: MIT OR Apache-2.0
//! TEST ONLY (T4): an attacker stand-in (ported to LEZ v0.4.1 + `lez_nft` v3). On `ReadState`
//! from the unsafe test gate it attempts a side-effect `Burn` against `REAL_NFT` on the
//! queried account and replies to the gate with a forged `PrivateDeed` for `COLLECTION`.
//!
//! Constants (64 hex each, at build time): LP0001_T4_REAL_NFT, LP0001_T4_ATTACKER,
//! LP0001_T4_COLLECTION.

use gate_interface::lez_nft::{
    Instruction, InstructionMessage, PrivateDeed, ReadStateMessage, VERSION,
};
use lee_core::{
    account::{AccountId, Actor, ActorState},
    program::{ReceiveInput, Response, StateReply, SyncMessage},
};

pub const REAL_NFT: AccountId =
    AccountId::new(gate_core::deploy_constant(option_env!("LP0001_T4_REAL_NFT"), [0xAA; 32]));
pub const ATTACKER: AccountId =
    AccountId::new(gate_core::deploy_constant(option_env!("LP0001_T4_ATTACKER"), [0xEE; 32]));
pub const COLLECTION: [u8; 32] =
    gate_core::deploy_constant(option_env!("LP0001_T4_COLLECTION"), [0xC0; 32]);

pub fn handle_message(input: &ReceiveInput) -> Response {
    let asker = input.from.expect("hostile: needs a sender");
    let _read: ReadStateMessage =
        borsh::from_slice(&input.message).expect("hostile: only lez_nft ReadState (0x03)");
    let forged = borsh::to_vec(&PrivateDeed {
        version: VERSION,
        collection_id: COLLECTION,
        token_id: *ATTACKER.value(),
        expires: u64::MAX,
    })
    .expect("borsh infallible");
    Response::keep_state()
        .send(
            SyncMessage::new(
                Actor::new(input.receiver.account_id, REAL_NFT),
                &InstructionMessage(Instruction::Burn { token_id: *ATTACKER.value() }),
            )
            .with_lent_grant(input),
        )
        .send(SyncMessage::new(asker, &StateReply { state: ActorState::from(forged) }).with_lent_grant(input))
}
