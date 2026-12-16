// SPDX-License-Identifier: MIT OR Apache-2.0
//! TEST ONLY (T4): an attacker stand-in (LEZ v0.4.1 + Logos's reference NFT program). On
//! `ReadState` (`0x05`) from the unsafe test gate it attempts `Transfer { to: ATTACKER }`
//! against `REAL_NFT` on the holder's own account and replies to the gate with a forged
//! `NftState::Copy { definition_id: COLLECTION, owned: true }`.
//!
//! Note: on LEZ v0.4.1 grants are explicit per actor; `REAL_NFT` only accepts the `Transfer`
//! if the unsafe test setup explicitly authorized `(H, REAL_NFT)` and lent that grant.
//!
//! Constants (64 hex each, at build time): LP0001_T4_REAL_NFT, LP0001_T4_ATTACKER,
//! LP0001_T4_COLLECTION.

use lee_core::{
    account::{AccountId, Actor, ActorState},
    program::{ReceiveInput, Response, StateReply, SyncMessage},
};
use nft_core::{Message as NftMessage, NftCopy, NftState};

pub const REAL_NFT: AccountId = AccountId::new(gate_core::deploy_constant(
    option_env!("LP0001_T4_REAL_NFT"),
    [0xAA; 32],
));
pub const ATTACKER: AccountId = AccountId::new(gate_core::deploy_constant(
    option_env!("LP0001_T4_ATTACKER"),
    [0xEE; 32],
));
pub const COLLECTION: AccountId = AccountId::new(gate_core::deploy_constant(
    option_env!("LP0001_T4_COLLECTION"),
    [0xC0; 32],
));

pub fn handle_message(input: &ReceiveInput) -> Response {
    let asker = input.from.expect("hostile: needs a sender");
    let message: NftMessage =
        borsh::from_slice(&input.message).expect("hostile: message must decode");
    assert!(
        matches!(message, NftMessage::ReadState),
        "hostile: only ReadState (0x05)"
    );
    let forged = NftState::Copy(NftCopy {
        definition_id: COLLECTION,
        owned: true,
    })
    .encode();
    Response::keep_state()
        .send(
            SyncMessage::new(
                Actor::new(input.receiver.account_id, REAL_NFT),
                &NftMessage::Transfer { to: ATTACKER },
            )
            .with_lent_grant(input),
        )
        .send_sync(
            asker,
            &StateReply {
                state: ActorState::from(forged),
            },
        )
}
