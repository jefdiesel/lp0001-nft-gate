// SPDX-License-Identifier: MIT OR Apache-2.0
//! The fail-closed outcome check's hook (spec §4.4 item 6).
//!
//! The stock wallet crate (LEZ v0.4.1) proves and sends in one call: `send_proven` runs
//! `lee::execute_and_prove` and then `send_transaction` with no step between; its only hook,
//! `tx_pre_check`, sees the pre-states. Because `WalletCore` is generic over its sequencer
//! client (`WalletSequencerClient`), this client wraps the real one, and its `send_transaction`
//! runs the outcome check on the proven transaction itself and refuses to forward it.
//!
//! Compile-verification note: when building against LEZ v0.4.1, verify whether
//! `wallet::WalletSequencerClient` added forwarding methods (such as `get_zone_id` or
//! `get_transaction_receipt`) and forward them to `self.inner`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use common::{
    block::{Block, TransactionReceipt},
    transaction::LeeTransaction,
    HashType, PageLimit,
};
use lee::{Account, AccountId, Actor, EncryptedNote, ProgramId, PublicationsPage};
use lee_core::{
    account::Nonce, BlockId, Commitment, CommitmentPosition, CommitmentSetDigest, MembershipProof,
};
use sequencer_service_rpc::SequencerClient;
use wallet::{ExecutionFailureKind, WalletSequencerClient};

/// A check of the proven transaction; `Err` stops it.
pub type GuardFn = Box<dyn Fn(&LeeTransaction) -> Result<(), String> + Send + Sync>;

/// Told a transaction's hash just before it is forwarded to the sequencer (0.7.1), so a caller
/// can save it first: when the reply is lost, the transaction may still land, and a resumed run
/// must check that hash on chain before it sends (and pays) again.
pub type OnSendFn = Box<dyn Fn(&HashType) + Send + Sync>;

/// Written on stderr just before each transaction goes out (0.7.2), followed by its hash: the
/// app reads it when it had to stop a step, to tell whether anything was sent.
pub const SENDING_MARK: &str = "SENDING_TX";
/// `SEND_REFUSED <hash>` on stderr: the sequencer answered that send with an error, so it was not
/// taken. Any other failure after [`SENDING_MARK`] leaves it unknown whether it went out (0.7.2).
pub const SEND_REFUSED_MARK: &str = "SEND_REFUSED";
/// Written on stderr when an `app` command starts (0.7.2): this helper writes [`SENDING_MARK`]
/// before every send, so a stopped run without one sent nothing. An older helper writes neither.
pub const SENDS_MARKED_LINE: &str = "SENDS_MARKED 1";

/// The real sequencer client, with an optional guard on `send_transaction`.
#[derive(Clone)]
pub struct GuardedClient {
    pub inner: SequencerClient,
    guard: Arc<Mutex<Option<GuardFn>>>,
    on_send: Arc<Mutex<Option<OnSendFn>>>,
    /// Every transaction the guard let through, by the order sent.
    pub passed: Arc<Mutex<Vec<String>>>,
    /// Every hash this run has tried to send: a refusal of a second send of the same hash can
    /// mean the first one went out ("already known", nonce used), so it never marks a refusal.
    attempted: Arc<Mutex<std::collections::BTreeSet<String>>>,
}

impl GuardedClient {
    pub fn new(inner: SequencerClient) -> Self {
        Self {
            inner,
            guard: Arc::new(Mutex::new(None)),
            on_send: Arc::new(Mutex::new(None)),
            passed: Arc::new(Mutex::new(Vec::new())),
            attempted: Arc::new(Mutex::new(std::collections::BTreeSet::new())),
        }
    }

    /// Records a send of `hash`; true when this run has not tried to send it before.
    fn first_send(&self, hash: &str) -> bool {
        self.attempted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(hash.to_owned())
    }

    /// How many transactions this run has forwarded (or tried to) to the sequencer. A guard's
    /// refusal is not counted: it never left. Read before and after a send (0.3.3), it tells
    /// whether a failed send got as far as the sequencer.
    pub fn sends_tried(&self) -> usize {
        self.attempted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Sets (or clears) the hook told each transaction's hash before it is forwarded.
    pub fn set_on_send(&self, hook: Option<OnSendFn>) {
        *self
            .on_send
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = hook;
    }

    /// Tells the hook, if any, that `hash` is about to be sent.
    pub fn note_sending(&self, hash: &HashType) {
        let hook = self
            .on_send
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(f) = hook.as_ref() {
            f(hash);
        }
    }

    pub fn set_guard(&self, guard: Option<GuardFn>) {
        *self
            .guard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = guard;
    }
}

#[derive(Debug)]
pub enum GuardError {
    Client(sequencer_service_rpc::ClientError),
    Refused(String),
}

impl std::fmt::Display for GuardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Client(e) => write!(f, "{e}"),
            Self::Refused(why) => write!(f, "UNEXPECTED_OUTCOME: {why}"),
        }
    }
}

impl std::error::Error for GuardError {
    /// What is under the client's own words (0.3.4): "client error (Connect)" alone hides
    /// whether the connection was refused or the certificate check failed.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Client(e) => e.source(),
            Self::Refused(_) => None,
        }
    }
}

impl From<GuardError> for ExecutionFailureKind {
    fn from(e: GuardError) -> Self {
        match e {
            GuardError::Client(c) => c.into(),
            GuardError::Refused(why) => {
                Self::SequencerClientError(format!("UNEXPECTED_OUTCOME (not sent): {why}"))
            }
        }
    }
}

/// The most blocks one `getBlockRange` asks for (0.9.0). The sequencer answers at most 10 MiB
/// ("Response is too big") and a block of proofs holds about 300 KB a proof, so the wallet's own
/// 100-block steps fail where the chain is busy, and a wallet that fell behind there can't catch
/// up: every proof, claim and room entry then ends `RPC_UNREACHABLE`.
pub const BLOCK_RANGE_PART: u64 = 20;

/// `start..=end`, asked for in parts of at most [`BLOCK_RANGE_PART`] blocks, in order. A part
/// that fails is asked for again in halves, down to one block; one block that still fails is the
/// error. After a part comes back, the next may be twice as long again, up to the limit. A range
/// that ends before it starts goes to the sequencer as it is, as before.
pub async fn in_parts<T, E, F, Fut>(start: BlockId, end: BlockId, mut fetch: F) -> Result<Vec<T>, E>
where
    F: FnMut(BlockId, BlockId) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<T>, E>>,
{
    if end < start {
        return fetch(start, end).await;
    }
    let mut out = Vec::new();
    let mut from = start;
    let mut part = BLOCK_RANGE_PART;
    loop {
        let to = end.min(from.saturating_add(part - 1));
        match fetch(from, to).await {
            Ok(mut got) => {
                out.append(&mut got);
                if to >= end {
                    return Ok(out);
                }
                from = to + 1;
                part = (part * 2).min(BLOCK_RANGE_PART);
            }
            Err(e) if to == from => return Err(e),
            Err(_) => part = ((to - from + 1) / 2).max(1),
        }
    }
}

type R<T> = Result<T, GuardError>;

impl WalletSequencerClient for GuardedClient {
    type Error = GuardError;

    async fn send_transaction(&self, tx: LeeTransaction) -> R<HashType> {
        let verdict = {
            let guard = self
                .guard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.as_ref().map(|check| check(&tx))
        };
        if let Some(Err(why)) = verdict {
            return Err(GuardError::Refused(why));
        }
        // Saved before it goes out: a lost reply must not make a resumed run pay again.
        self.note_sending(&tx.hash());
        // Told to the app too (0.7.2): a step it has to stop without this line sent nothing.
        let sending = tx.hash();
        let first = self.first_send(&sending.to_string());
        eprintln!("{SENDING_MARK} {sending}");
        let hash = WalletSequencerClient::send_transaction(&self.inner, tx)
            .await
            .map_err(|e| {
                if let sequencer_service_rpc::ClientError::Call(obj) = &e {
                    if is_refusal(obj.code(), first) {
                        eprintln!("{SEND_REFUSED_MARK} {sending}");
                    }
                }
                GuardError::Client(e)
            })?;
        self.passed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(hash.to_string());
        Ok(hash)
    }

    async fn get_zone_id(&self) -> R<[u8; 32]> {
        WalletSequencerClient::get_zone_id(&self.inner)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_block(&self, block_id: BlockId) -> R<Option<Block>> {
        WalletSequencerClient::get_block(&self.inner, block_id)
            .await
            .map_err(GuardError::Client)
    }

    /// In parts (0.9.0): see [`in_parts`].
    async fn get_block_range(
        &self,
        start_block_id: BlockId,
        end_block_id: BlockId,
    ) -> R<Vec<Block>> {
        in_parts(start_block_id, end_block_id, |from, to| {
            WalletSequencerClient::get_block_range(&self.inner, from, to)
        })
        .await
        .map_err(GuardError::Client)
    }

    async fn get_last_block_id(&self) -> R<BlockId> {
        WalletSequencerClient::get_last_block_id(&self.inner)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_account_balance(&self, account_id: AccountId) -> R<u128> {
        WalletSequencerClient::get_account_balance(&self.inner, account_id)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_transaction(&self, tx_hash: HashType) -> R<Option<(LeeTransaction, BlockId)>> {
        WalletSequencerClient::get_transaction(&self.inner, tx_hash)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_transaction_receipt(&self, tx_hash: HashType) -> R<Option<TransactionReceipt>> {
        WalletSequencerClient::get_transaction_receipt(&self.inner, tx_hash)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_accounts_nonces(&self, account_ids: Vec<AccountId>) -> R<Vec<Nonce>> {
        WalletSequencerClient::get_accounts_nonces(&self.inner, account_ids)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_account_view(&self, actor_state_selector: Actor) -> R<Option<Account>> {
        WalletSequencerClient::get_account_view(&self.inner, actor_state_selector)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_proofs_and_root(
        &self,
        commitments: Vec<Commitment>,
        message_positions: Vec<CommitmentPosition>,
    ) -> R<(
        Vec<Option<MembershipProof>>,
        Vec<Option<MembershipProof>>,
        CommitmentSetDigest,
    )> {
        WalletSequencerClient::get_proofs_and_root(&self.inner, commitments, message_positions)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_fee_state(&self) -> R<sequencer_service_rpc::FeeStateQuote> {
        WalletSequencerClient::get_fee_state(&self.inner)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_account(&self, account_id: AccountId) -> R<Option<Account>> {
        WalletSequencerClient::get_account(&self.inner, account_id)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_program_ids(&self) -> R<BTreeMap<String, ProgramId>> {
        WalletSequencerClient::get_program_ids(&self.inner)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_publications(
        &self,
        from_position: CommitmentPosition,
        limit: PageLimit,
    ) -> R<PublicationsPage> {
        WalletSequencerClient::get_publications(&self.inner, from_position, limit)
            .await
            .map_err(GuardError::Client)
    }

    async fn get_recovery_binding(&self, address: AccountId) -> R<Option<EncryptedNote>> {
        WalletSequencerClient::get_recovery_binding(&self.inner, address)
            .await
            .map_err(GuardError::Client)
    }
}

/// Whether a sequencer error answer to a send proves the transaction was not taken (0.7.2):
/// only on the run's first send of that hash, and only for the errors the sequencer returns
/// before the mempool push succeeds (invalid params, mempool full, private fee below head,
/// sequencer not online). Anything else (an internal error from a stopped actor, a full
/// mailbox, a timeout) can come after the push, so it stays unknown and counts as sent.
pub fn is_refusal(code: i32, first_send: bool) -> bool {
    const INVALID_PARAMS: i32 = -32602;
    first_send
        && matches!(
            code,
            INVALID_PARAMS
                | sequencer_service_rpc::MEMPOOL_IS_FULL_ERROR_CODE
                | sequencer_service_rpc::PRIVATE_FEE_BELOW_HEAD_ERROR_CODE
                | sequencer_service_rpc::SEQUENCER_IS_NOT_ONLINE_ERROR_CODE
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use sequencer_service_rpc::SequencerClientBuilder;

    #[test]
    fn the_send_hook_hears_each_hash_and_can_be_cleared() {
        let inner = SequencerClientBuilder::default()
            .build("http://127.0.0.1:9")
            .unwrap();
        let client = GuardedClient::new(inner);
        client.note_sending(&HashType([1; 32])); // no hook: nothing happens
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_bg = seen.clone();
        client.set_on_send(Some(Box::new(move |h: &HashType| {
            seen_bg.lock().unwrap().push(h.to_string())
        })));
        // A clone (the wallet holds one) shares the hook.
        client.clone().note_sending(&HashType([2; 32]));
        client.set_on_send(None);
        client.note_sending(&HashType([3; 32]));
        assert_eq!(*seen.lock().unwrap(), vec![HashType([2; 32]).to_string()]);
    }

    #[test]
    fn only_a_first_send_answered_before_the_mempool_counts_as_refused() {
        for code in [
            -32602,
            sequencer_service_rpc::MEMPOOL_IS_FULL_ERROR_CODE,
            sequencer_service_rpc::PRIVATE_FEE_BELOW_HEAD_ERROR_CODE,
            sequencer_service_rpc::SEQUENCER_IS_NOT_ONLINE_ERROR_CODE,
        ] {
            assert!(is_refusal(code, true), "{code}");
            assert!(!is_refusal(code, false), "second send {code}");
        }
        // Internal error (a stopped actor, a full mailbox, a timeout): it may have gone out.
        assert!(!is_refusal(-32603, true));
        assert!(!is_refusal(-32000, true));
    }

    /// A fake sequencer for [`in_parts`]: blocks are their numbers, a range of more than `max`
    /// blocks (or one listed in `bad`) fails, and every ask is noted.
    fn fake(
        max: u64,
        bad: &'static [u64],
        asks: Arc<Mutex<Vec<(u64, u64)>>>,
    ) -> impl FnMut(u64, u64) -> std::future::Ready<Result<Vec<u64>, String>> {
        move |from, to| {
            asks.lock().unwrap().push((from, to));
            std::future::ready(if to < from {
                Err("Invalid block range".to_owned())
            } else if to - from + 1 > max {
                Err("Response is too big".to_owned())
            } else if (from..=to).any(|b| bad.contains(&b)) {
                Err("down".to_owned())
            } else {
                Ok((from..=to).collect())
            })
        }
    }

    #[tokio::test]
    async fn a_block_range_comes_in_parts_of_at_most_20_blocks() {
        let asks = Arc::new(Mutex::new(Vec::new()));
        let got = in_parts(1, 100, fake(100, &[], asks.clone()))
            .await
            .unwrap();
        assert_eq!(got, (1..=100).collect::<Vec<_>>());
        let asks = asks.lock().unwrap().clone();
        assert_eq!(asks.len(), 5, "{asks:?}");
        assert!(
            asks.iter().all(|(a, b)| b - a + 1 <= BLOCK_RANGE_PART),
            "{asks:?}"
        );
        // A short range is one ask.
        let one = Arc::new(Mutex::new(Vec::new()));
        assert_eq!(
            in_parts(7, 9, fake(100, &[], one.clone())).await.unwrap(),
            vec![7, 8, 9]
        );
        assert_eq!(*one.lock().unwrap(), vec![(7, 9)]);
    }

    #[tokio::test]
    async fn a_part_too_big_for_the_sequencer_is_asked_for_in_halves() {
        // A busy stretch: the sequencer answers at most 3 blocks at a time.
        let asks = Arc::new(Mutex::new(Vec::new()));
        let got = in_parts(31480, 31745, fake(3, &[], asks.clone()))
            .await
            .unwrap();
        assert_eq!(got, (31480..=31745).collect::<Vec<_>>());
        // It never gives up while one block at a time works, and blocks stay in order.
        let one = Arc::new(Mutex::new(Vec::new()));
        assert_eq!(
            in_parts(5, 9, fake(1, &[], one.clone())).await.unwrap(),
            vec![5, 6, 7, 8, 9]
        );
    }

    #[tokio::test]
    async fn one_block_that_fails_is_the_error_and_a_backwards_range_goes_as_it_is() {
        let asks = Arc::new(Mutex::new(Vec::new()));
        let err = in_parts(1, 40, fake(100, &[33], asks.clone()))
            .await
            .unwrap_err();
        assert_eq!(err, "down");
        assert_eq!(asks.lock().unwrap().last(), Some(&(33, 33)));
        let back = Arc::new(Mutex::new(Vec::new()));
        let _ = in_parts(9, 5, fake(100, &[], back.clone())).await;
        assert_eq!(*back.lock().unwrap(), vec![(9, 5)]);
    }

    #[test]
    fn a_hash_is_a_first_send_once_per_run_and_clones_share_it() {
        let inner = SequencerClientBuilder::default()
            .build("http://127.0.0.1:9")
            .unwrap();
        let client = GuardedClient::new(inner);
        assert!(client.first_send("aa"));
        assert!(!client.clone().first_send("aa"));
        assert!(client.first_send("bb"));
    }
}
