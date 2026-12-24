// SPDX-License-Identifier: MIT OR Apache-2.0
//! Post-submission transaction inclusion wait for `gate-cli`.
//!
//! Once a transaction has been accepted by the sequencer (`send_transaction` returned a hash),
//! it must NEVER be reported as a refusal/failure just because `wallet.poll_transaction` gave up
//! early or an RPC poll hiccupped — doing so tempts callers/scripts into resending a second
//! transaction.
//!
//! After `wallet.poll_transaction` gives up, `wait_for_inclusion` keeps polling `getTransaction`
//! every 15 seconds up to a total wait budget of `GATE_CLI_WAIT_MS` (default 45 minutes). If the
//! transaction lands, execution continues identically to `poll_transaction` succeeding. If it
//! still has not landed by the deadline (including if RPC checks failed), it returns
//! [`NotSeenYet`], which `main()` reports on one plain line with exit code `3`.

use std::fmt;
use std::future::Future;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use common::HashType;

/// Process exit code when a submitted transaction has not landed within the wait budget.
/// Distinct from `1` (refusal/error) and `2` (verification outcome != OK).
pub const EXIT_NOT_SEEN_YET: i32 = 3;

/// Default total wait budget across wallet poll + `getTransaction` fallback: 45 minutes.
pub const DEFAULT_WAIT_MS: u64 = 45 * 60 * 1000;

/// Interval between fallback `getTransaction` checks after `wallet.poll_transaction` gives up.
pub const DEFAULT_POLL_INTERVAL_MS: u64 = 15_000;

/// Environment variable overriding the total wait budget in milliseconds.
pub const WAIT_MS_ENV: &str = "GATE_CLI_WAIT_MS";

/// Returned when a submitted transaction was not observed in a block before the wait budget
/// elapsed. Never means the transaction failed — callers must not resend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotSeenYet {
    pub hash: HashType,
    pub last_rpc_error: Option<String>,
}

impl fmt::Display for NotSeenYet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "NOT_SEEN_YET {h}: sent, not in a block yet. Do not resend. Check later with: gate-cli decode-tx --hash {h}",
            h = self.hash
        )
    }
}

impl std::error::Error for NotSeenYet {}

/// Reads the total wait budget from `GATE_CLI_WAIT_MS` (default: 45 minutes).
pub fn wait_budget_from_env() -> Result<Duration> {
    let raw = std::env::var(WAIT_MS_ENV).ok();
    parse_wait_ms(raw.as_deref())
}

/// Parses an optional `GATE_CLI_WAIT_MS` value into a [`Duration`].
pub fn parse_wait_ms(raw: Option<&str>) -> Result<Duration> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(Duration::from_millis(DEFAULT_WAIT_MS)),
        Some(s) => s
            .parse::<u64>()
            .map(Duration::from_millis)
            .map_err(|e| anyhow!("{WAIT_MS_ENV}='{s}': expected integer milliseconds ({e})")),
    }
}

/// Extracts [`NotSeenYet`] from anywhere in an `anyhow::Error` chain.
pub fn find_not_seen_yet(err: &anyhow::Error) -> Option<&NotSeenYet> {
    err.chain()
        .find_map(|cause| cause.downcast_ref::<NotSeenYet>())
}

/// Waits for `hash` to appear in a block:
/// 1. Runs the wallet's own `poll_tx` future first, for at most `total_wait` (0.7.2: the wallet's
///    poller alone can take about 12 minutes, or hours against a sequencer that answers each
///    check only at the request limit, so it is never awaited unbounded).
/// 2. If `poll_tx` gives up (timeout or transient error), keeps checking `get_tx(hash)` every
///    `poll_interval` up to a total elapsed time of `total_wait` (measured from the start of this
///    call, with at least one `get_tx` check after `poll_tx` gives up).
/// 3. Transient `get_tx` RPC errors are retried until `total_wait` elapses; if `hash` is still
///    unseen when the budget expires, returns `Err(NotSeenYet { hash, last_rpc_error })`.
pub async fn wait_for_inclusion<T, E1, E2, PollFut, GetFn, GetFut>(
    hash: HashType,
    poll_tx: PollFut,
    mut get_tx: GetFn,
    total_wait: Duration,
    poll_interval: Duration,
) -> std::result::Result<(T, u64), NotSeenYet>
where
    E1: fmt::Display,
    E2: fmt::Display,
    PollFut: Future<Output = std::result::Result<(T, u64), E1>>,
    GetFn: FnMut(HashType) -> GetFut,
    GetFut: Future<Output = std::result::Result<Option<(T, u64)>, E2>>,
{
    let started = Instant::now();
    if let Ok(Ok(found)) = tokio::time::timeout(total_wait, poll_tx).await {
        return Ok(found);
    }

    loop {
        let last_rpc_error = match get_tx(hash).await {
            Ok(Some(found)) => return Ok(found),
            Ok(None) => None,
            Err(err) => Some(err.to_string()),
        };
        let elapsed = started.elapsed();
        if elapsed >= total_wait {
            return Err(NotSeenYet {
                hash,
                last_rpc_error,
            });
        }
        let remaining = total_wait.saturating_sub(elapsed);
        tokio::time::sleep(poll_interval.min(remaining)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    fn sample_hash() -> HashType {
        HashType([0xab; 32])
    }

    /// Scripted fake `getTransaction` RPC for unit tests.
    struct FakeRpc {
        replies: Mutex<VecDeque<std::result::Result<Option<(&'static str, u64)>, &'static str>>>,
        calls: Mutex<Vec<HashType>>,
    }

    impl FakeRpc {
        fn new(
            replies: impl IntoIterator<
                Item = std::result::Result<Option<(&'static str, u64)>, &'static str>,
            >,
        ) -> Arc<Self> {
            Arc::new(Self {
                replies: Mutex::new(replies.into_iter().collect()),
                calls: Mutex::new(Vec::new()),
            })
        }

        fn call(
            self: &Arc<Self>,
            hash: HashType,
        ) -> std::result::Result<Option<(&'static str, u64)>, &'static str> {
            self.calls.lock().unwrap().push(hash);
            let mut q = self.replies.lock().unwrap();
            if q.len() > 1 {
                q.pop_front().unwrap()
            } else {
                q.front().cloned().unwrap_or(Ok(None))
            }
        }

        fn call_count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    #[tokio::test]
    async fn landed_on_wallet_poll_skips_fallback_rpc() {
        let hash = sample_hash();
        let rpc = FakeRpc::new([Ok(None)]);
        let rpc_ref = Arc::clone(&rpc);
        let res = wait_for_inclusion(
            hash,
            async { Ok::<_, &str>(("tx-body", 42)) },
            move |h| {
                let r = Arc::clone(&rpc_ref);
                async move { r.call(h) }
            },
            Duration::from_millis(50),
            Duration::from_millis(1),
        )
        .await;
        assert_eq!(res, Ok(("tx-body", 42)));
        assert_eq!(rpc.call_count(), 0);
    }

    #[tokio::test]
    async fn a_wallet_poll_that_never_ends_is_cut_at_the_budget() {
        // 0.7.2: the wallet's own poller kept a helper waiting for 15 minutes; it is now bounded
        // by the same total budget as the fallback checks.
        let hash = sample_hash();
        let rpc = FakeRpc::new([Ok(None)]);
        let rpc_ref = Arc::clone(&rpc);
        let started = Instant::now();
        let err = wait_for_inclusion(
            hash,
            std::future::pending::<std::result::Result<(&str, u64), &str>>(),
            move |h| {
                let r = Arc::clone(&rpc_ref);
                async move { r.call(h) }
            },
            Duration::from_millis(80),
            Duration::from_millis(10),
        )
        .await
        .unwrap_err();
        assert_eq!(err.hash, hash);
        assert!(
            rpc.call_count() >= 1,
            "checked at least once after the poller was cut"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "bounded: {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn landed_after_wallet_poll_gave_up() {
        let hash = sample_hash();
        let rpc = FakeRpc::new([Ok(None), Ok(None), Ok(Some(("slow-tx", 114)))]);
        let rpc_ref = Arc::clone(&rpc);
        let res = wait_for_inclusion(
            hash,
            async { Err::<(&str, u64), _>("poll timed out after 10 blocks") },
            move |h| {
                let r = Arc::clone(&rpc_ref);
                async move { r.call(h) }
            },
            Duration::from_millis(200),
            Duration::from_millis(1),
        )
        .await;
        assert_eq!(res, Ok(("slow-tx", 114)));
        assert_eq!(rpc.call_count(), 3);
    }

    #[tokio::test]
    async fn never_landed_returns_not_seen_yet_with_exact_line() {
        let hash = sample_hash();
        let rpc = FakeRpc::new([Ok(None)]);
        let rpc_ref = Arc::clone(&rpc);
        let err = wait_for_inclusion(
            hash,
            async { Err::<(&str, u64), _>("poll timed out") },
            move |h| {
                let r = Arc::clone(&rpc_ref);
                async move { r.call(h) }
            },
            Duration::from_millis(15),
            Duration::from_millis(3),
        )
        .await
        .unwrap_err();

        assert_eq!(err.hash, hash);
        assert_eq!(err.last_rpc_error, None);
        assert!(
            rpc.call_count() >= 2,
            "expected multiple fallback polls, got {}",
            rpc.call_count()
        );

        let expected_hex = "ab".repeat(32);
        assert_eq!(
            err.to_string(),
            format!(
                "NOT_SEEN_YET {expected_hex}: sent, not in a block yet. Do not resend. Check later with: gate-cli decode-tx --hash {expected_hex}"
            )
        );

        let wrapped = anyhow::Error::from(err).context("act finish");
        let found =
            find_not_seen_yet(&wrapped).expect("NotSeenYet should be found through context");
        assert_eq!(found.hash, hash);
        assert_eq!(EXIT_NOT_SEEN_YET, 3);
    }

    #[tokio::test]
    async fn transient_rpc_error_recovers_when_tx_lands() {
        let hash = sample_hash();
        let rpc = FakeRpc::new([
            Err("502 Bad Gateway"),
            Err("connection reset"),
            Ok(None),
            Ok(Some(("recovered-tx", 200))),
        ]);
        let rpc_ref = Arc::clone(&rpc);
        let res = wait_for_inclusion(
            hash,
            async { Err::<(&str, u64), _>("poll gave up") },
            move |h| {
                let r = Arc::clone(&rpc_ref);
                async move { r.call(h) }
            },
            Duration::from_millis(200),
            Duration::from_millis(1),
        )
        .await;
        assert_eq!(res, Ok(("recovered-tx", 200)));
        assert_eq!(rpc.call_count(), 4);
    }

    #[tokio::test]
    async fn persistent_rpc_error_never_claims_failed_returns_not_seen_yet() {
        let hash = sample_hash();
        let rpc = FakeRpc::new([Err("Connection refused")]);
        let rpc_ref = Arc::clone(&rpc);
        let err = wait_for_inclusion(
            hash,
            async { Err::<(&str, u64), _>("poll gave up") },
            move |h| {
                let r = Arc::clone(&rpc_ref);
                async move { r.call(h) }
            },
            Duration::from_millis(15),
            Duration::from_millis(3),
        )
        .await
        .unwrap_err();

        assert_eq!(err.hash, hash);
        assert_eq!(err.last_rpc_error.as_deref(), Some("Connection refused"));
        assert!(rpc.call_count() >= 2);
        // Plain output still warns never to resend (never classified as "Nothing was sent").
        assert!(err.to_string().starts_with("NOT_SEEN_YET "));
        assert!(err.to_string().contains("Do not resend."));
    }

    #[test]
    fn parse_wait_ms_handles_default_custom_zero_and_invalid() {
        assert_eq!(
            parse_wait_ms(None).unwrap(),
            Duration::from_millis(DEFAULT_WAIT_MS)
        );
        assert_eq!(
            parse_wait_ms(Some("")).unwrap(),
            Duration::from_millis(DEFAULT_WAIT_MS)
        );
        assert_eq!(
            parse_wait_ms(Some("   ")).unwrap(),
            Duration::from_millis(DEFAULT_WAIT_MS)
        );
        assert_eq!(parse_wait_ms(Some("0")).unwrap(), Duration::ZERO);
        assert_eq!(
            parse_wait_ms(Some("120000")).unwrap(),
            Duration::from_secs(120)
        );
        assert!(parse_wait_ms(Some("abc")).is_err());
        assert!(parse_wait_ms(Some("-5")).is_err());
    }
}
