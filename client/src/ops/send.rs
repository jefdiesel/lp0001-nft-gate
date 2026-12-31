// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sending a public copy to another public account (helper 0.6.0): the NFT program's `Transfer`,
//! a public send with a pinned gas limit and fee cap ([`pinned`]), so it needs no proving tools.
//!
//! The receiving account is declared in the transaction. LEZ then runs the program's credit to it
//! inside the same transaction, so an account that can't take the copy reverts the whole send and
//! nothing moves. Left undeclared, the credit would become a message on its own: the sender's
//! copy would be gone at once and could wait undelivered.
//!
//! What a simulation would refuse is read from the chain first: who holds the copy, whether the
//! receiving account is open for this collection and empty, and the balance.

use anyhow::{anyhow, bail, Result};
use lee_core::account::AccountId;
use nft_core::{Message as NftMessage, NftState};
use serde::{Deserialize, Serialize};
use wallet::{AccountIdentity, ExecutionFailureKind, FeeParams};

use super::{
    holding_state, holds_public_key, measured, nothing_sent_words, pinned::PinnedSend,
    public_actor_state, read_balance, wait_landed, GuardedClient, GuardedWallet, HoldingState,
    MeasuredSend, PinnedPlan,
};

pub const NOT_YOURS: &str = "This wallet has no key for the account that holds this NFT.";
pub const NOT_HELD: &str = "This account doesn't hold that NFT any more.";
pub const OWN_ACCOUNT: &str = "That account is in this wallet. Paste someone else's account.";
pub const NOT_READY: &str = "That account isn't ready for this collection yet.";
pub const ALREADY_FULL: &str =
    "That account already holds an NFT. One account holds one NFT, so it needs a new account.";
pub const OTHER_COLLECTION: &str =
    "That account was made ready for another collection, so it needs a new account.";

#[derive(Debug, Clone)]
pub struct NftSendParams {
    pub nft_program: AccountId,
    pub definition: AccountId,
    /// The account of this wallet that holds the copy.
    pub from: AccountId,
    pub to: AccountId,
    pub payer: AccountId,
    /// Test only: simulate the send, report what it measured and send nothing.
    pub measure: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NftSendResult {
    pub from: String,
    pub to: String,
    pub definition: String,
    pub tx: String,
    pub block: u64,
    pub fee_paid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<serde_json::Value>,
}

/// Why a receiving account whose NFT state is `raw` can't take a copy of `definition`; None when
/// it can.
#[must_use]
pub fn receiver_refusal(raw: &[u8], definition: &AccountId) -> Option<&'static str> {
    match holding_state(raw, definition) {
        HoldingState::Open => None,
        HoldingState::Empty => Some(NOT_READY),
        HoldingState::Owns => Some(ALREADY_FULL),
        HoldingState::Other => match borsh::from_slice::<NftState>(raw) {
            Ok(NftState::Copy(c)) if !c.owned => Some(OTHER_COLLECTION),
            _ => Some(ALREADY_FULL),
        },
    }
}

/// The transfer's instruction (its size is the same for any account).
pub fn transfer_instruction(to: AccountId) -> Result<Vec<u8>> {
    Ok(borsh::to_vec(&NftMessage::Transfer { to })?)
}

pub async fn send_copy(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: NftSendParams,
) -> Result<NftSendResult> {
    let (from, to, nft) = (params.from, params.to, params.nft_program);
    let unread = |e: anyhow::Error| anyhow!("{}", nothing_sent_words(&e.to_string()));
    if !holds_public_key(wallet, from) {
        bail!("{NOT_YOURS}");
    }
    if from == to || holds_public_key(wallet, to) || wallet.resolve_private_account(to).is_some() {
        bail!("{OWN_ACCOUNT}");
    }
    let mine = public_actor_state(wallet, from, nft)
        .await
        .map_err(unread)?;
    if holding_state(&mine, &params.definition) != HoldingState::Owns {
        bail!("{NOT_HELD}");
    }
    let theirs = public_actor_state(wallet, to, nft).await.map_err(unread)?;
    if let Some(words) = receiver_refusal(&theirs, &params.definition) {
        bail!("{words}");
    }

    let accounts = vec![
        AccountIdentity::Public(from).select_program_actor_state(nft),
        AccountIdentity::PublicNoSign(to)
            .select_program_actor_state(nft)
            .without_authorization(),
    ];
    let bytes = transfer_instruction(to)?;
    let mut done = NftSendResult {
        from: from.to_string(),
        to: to.to_string(),
        definition: params.definition.to_string(),
        fee_paid: "0".to_owned(),
        ..Default::default()
    };

    if params.measure {
        wallet.set_dry_run(true);
        let length = bytes.len();
        let sim = wallet
            .send_pub_tx_paid_by(accounts, 0, bytes, Some(params.payer))
            .await;
        wallet.set_dry_run(false);
        let m: MeasuredSend = measured("nft send", length, 0, sim);
        done.measured = Some(serde_json::to_value(m)?);
        return Ok(done);
    }

    let plan = PinnedPlan::read(wallet, client).await?;
    let send = PinnedSend::nft_transfer(bytes.len());
    let before = plan.check_balance(wallet, params.payer, &[send]).await?;
    let tried = client.sends_tried();
    wallet.set_fee_params(plan.fee_params(client, &send).await);
    let sent = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(params.payer))
        .await;
    wallet.set_fee_params(FeeParams::default());
    let hash = sent.map_err(|e: ExecutionFailureKind| {
        if client.sends_tried() == tried {
            anyhow!("The NFT could not be sent, and nothing went out: {e}")
        } else {
            anyhow!("NFT send failed: {e}")
        }
    })?;
    match wait_landed(wallet, client, hash).await? {
        (block, true) => bail!("{hash} included in block {block} but REVERTED"),
        (block, false) => done.block = block,
    }
    done.tx = hash.to_string();
    done.fee_paid = match read_balance(wallet, params.payer).await {
        Ok(left) => before.saturating_sub(left).to_string(),
        Err(_) => String::new(),
    };
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nft_core::NftCopy;

    fn id(n: u8) -> AccountId {
        AccountId::new([n; 32])
    }

    fn copy(definition: AccountId, owned: bool) -> Vec<u8> {
        borsh::to_vec(&NftState::Copy(NftCopy {
            definition_id: definition,
            owned,
        }))
        .unwrap()
    }

    #[test]
    fn only_an_open_empty_account_of_the_collection_takes_a_copy() {
        assert_eq!(receiver_refusal(&copy(id(1), false), &id(1)), None);
        assert_eq!(receiver_refusal(&[], &id(1)), Some(NOT_READY));
        assert_eq!(
            receiver_refusal(&copy(id(1), true), &id(1)),
            Some(ALREADY_FULL)
        );
        assert_eq!(
            receiver_refusal(&copy(id(2), false), &id(1)),
            Some(OTHER_COLLECTION)
        );
        assert_eq!(
            receiver_refusal(&copy(id(2), true), &id(1)),
            Some(ALREADY_FULL)
        );
        // Something unreadable is never sent to.
        assert!(receiver_refusal(&[9, 9], &id(1)).is_some());
    }

    #[test]
    fn a_refusal_never_reads_as_a_network_failure() {
        for w in [
            NOT_YOURS,
            NOT_HELD,
            OWN_ACCOUNT,
            NOT_READY,
            ALREADY_FULL,
            OTHER_COLLECTION,
        ] {
            assert!(!w.to_ascii_lowercase().contains("nothing was sent"), "{w}");
        }
    }
}
