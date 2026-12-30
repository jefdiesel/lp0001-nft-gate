// SPDX-License-Identifier: MIT OR Apache-2.0
//! Claiming a copy made from a prompt (helper 0.5.0): a mint v5 collection keeps the prompt as
//! typed in the copy's record, and gives the prompt's words to one person only.
//!
//! The claim is a public send, made with a pinned gas limit and fee cap ([`pinned`]) like a game
//! claim's, so it needs no proving tools. What a simulation would refuse is read from the chain
//! first: the collection, the words, the holding and the balance.

use anyhow::{anyhow, bail, Result};
use lee_core::account::AccountId;
use mint_core::{
    config_pda, config_seed, copy_pda, copy_seed, master_seed, mintable_words, words_pda,
    words_seed, CopyRecordV2, MintMessageV4, MintStateV3, WordsRecord, MAX_PROMPT_LEN,
    MINT_STATE_V3_VERSION,
};
use serde::{Deserialize, Serialize};
use wallet::{
    account::AccountIdWithPrivacy as _, AccountIdentity, ExecutionFailureKind, FeeParams,
};

use super::{
    ensure_fresh_public_account, holding_state, holds_public_key, measured,
    nothing_sent_words, pinned::PinnedSend, public_actor_state, read_balance, wait_landed, GuardedClient,
    GuardedWallet, HoldingState, MeasuredSend, PinnedPlan,
};

pub const WORDS_TAKEN: &str = "Someone already owns these words.";
pub const PROMPT_REFUSED: &str =
    "A prompt is 1 to 120 letters, numbers and plain signs, with a word in it.";

#[derive(Debug, Clone)]
pub struct PromptClaimParams {
    pub mint_program: AccountId,
    pub nft_program: AccountId,
    pub mint_config: AccountId,
    /// A public account of this wallet, saved by the app before the send; `None` makes one.
    pub holding: Option<AccountId>,
    pub payer: AccountId,
    pub prompt: String,
    /// Test only: simulate the claim, report what it measured and send nothing.
    pub measure: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PromptClaimResult {
    pub holding: String,
    pub config: String,
    pub definition: String,
    pub prompt: String,
    pub words: String,
    pub copy_number: u64,
    /// "" when an earlier send of this claim had landed already (nothing sent now).
    pub tx: String,
    pub block: u64,
    pub fee_paid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<serde_json::Value>,
}

/// The prompt's words, or the refusal in plain words.
pub fn words_of(prompt: &str) -> Result<Vec<u8>> {
    mintable_words(prompt.as_bytes()).ok_or_else(|| anyhow!("{PROMPT_REFUSED}"))
}

/// What the words' account says about a claim into `holding`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordsAre {
    Free,
    /// This very claim landed earlier, as this copy.
    Ours(u64),
    Taken,
}

pub fn words_are(raw: &[u8], config: &AccountId, holding: Option<&AccountId>) -> WordsAre {
    if raw.is_empty() {
        return WordsAre::Free;
    }
    match WordsRecord::decode(raw) {
        Some(r) if r.config == *config && Some(&r.holding) == holding => WordsAre::Ours(r.number),
        _ => WordsAre::Taken,
    }
}

pub async fn claim_prompt_copy(
    wallet: &mut GuardedWallet,
    client: &GuardedClient,
    params: PromptClaimParams,
) -> Result<PromptClaimResult> {
    let words = words_of(&params.prompt)?;
    let (cfg, mint, nft) = (params.mint_config, params.mint_program, params.nft_program);
    let unread = |e: anyhow::Error| anyhow!("{}", nothing_sent_words(&e.to_string()));

    let state = MintStateV3::decode_any(
        &public_actor_state(wallet, cfg, mint)
            .await
            .map_err(unread)?,
    )
    .filter(|s| s.version == MINT_STATE_V3_VERSION)
    .ok_or_else(|| anyhow!("Collection config {cfg} was not found on chain."))?;
    if config_pda(&mint, &state.salt, &state.staging) != cfg {
        bail!("Account {cfg} is not a valid config PDA of this mint program.");
    }
    if state.minter.is_some() {
        bail!("Only this collection's minter can give out its copies.");
    }
    if state.price != 0 {
        bail!("Collection is not free (price != 0).");
    }
    let words_account = words_pda(&mint, &cfg, &words);
    let mut done = PromptClaimResult {
        config: cfg.to_string(),
        definition: state.definition.to_string(),
        prompt: params.prompt.clone(),
        words: String::from_utf8_lossy(&words).into_owned(),
        fee_paid: "0".to_owned(),
        ..Default::default()
    };
    let taken = public_actor_state(wallet, words_account, mint)
        .await
        .map_err(unread)?;
    match words_are(&taken, &cfg, params.holding.as_ref()) {
        WordsAre::Free => {}
        WordsAre::Ours(number) => {
            done.holding = params.holding.map(|h| h.to_string()).unwrap_or_default();
            done.copy_number = number;
            return Ok(done);
        }
        WordsAre::Taken => bail!("{WORDS_TAKEN}"),
    }
    if state.supply <= 1 || u128::from(state.minted) >= state.supply - 1 {
        bail!("All copies are taken.");
    }

    let holding = match params.holding {
        Some(id) if holds_public_key(wallet, id) => id,
        Some(id) => bail!("This wallet has no key for account {id}, so it can't open it."),
        None => ensure_fresh_public_account(wallet, Some(nft), Some(mint))
            .await?
            .account
            .parse::<AccountId>()?,
    };
    done.holding = holding.to_string();
    let held = public_actor_state(wallet, holding, nft)
        .await
        .map_err(unread)?;
    if !matches!(
        holding_state(&held, &state.definition),
        HoldingState::Empty | HoldingState::Open
    ) {
        bail!("Account {holding} already holds an NFT, so it can't hold this one.");
    }

    let own = |seed| {
        AccountIdentity::PublicPda {
            program: mint,
            seed,
        }
        .select_program_actor_state(mint)
        .without_authorization()
    };
    let accounts = vec![
        own(config_seed(&state.salt, &state.staging)),
        AccountIdentity::PublicNoSign(state.definition)
            .select_program_actor_state(nft)
            .without_authorization(),
        AccountIdentity::PublicPda {
            program: mint,
            seed: master_seed(&state.salt, &state.staging),
        }
        .select_program_actor_state(nft)
        .without_authorization(),
        AccountIdentity::Public(holding).select_program_actor_state(nft),
        own(copy_seed(&cfg, &holding)),
        own(words_seed(&cfg, &words)),
    ];
    let bytes = borsh::to_vec(&MintMessageV4::Claim {
        payer: params.payer,
        to: holding,
        note: params.prompt.clone().into_bytes(),
    })?;

    if params.measure {
        wallet.set_dry_run(true);
        let length = bytes.len();
        let sim = wallet
            .send_pub_tx_paid_by(accounts, 0, bytes, Some(params.payer))
            .await;
        wallet.set_dry_run(false);
        let m: MeasuredSend = measured("prompt claim", length, params.prompt.len(), sim);
        done.measured = Some(serde_json::to_value(m)?);
        return Ok(done);
    }

    let plan = PinnedPlan::read(wallet, client).await?;
    let send = PinnedSend::prompt_claim(bytes.len());
    let before = plan.check_balance(wallet, params.payer, &[send]).await?;
    let tried = client.sends_tried();
    wallet.set_fee_params(plan.fee_params(client, &send).await);
    let sent = wallet
        .send_pub_tx_paid_by(accounts, 0, bytes, Some(params.payer))
        .await;
    wallet.set_fee_params(FeeParams::default());
    let hash = sent.map_err(|e: ExecutionFailureKind| {
        if client.sends_tried() == tried {
            anyhow!("The claim could not be made, and nothing went out: {e}")
        } else {
            anyhow!("Claim send failed: {e}")
        }
    })?;
    let finished = match wait_landed(wallet, client, hash).await {
        Ok((block, true)) => Err(anyhow!(
            "{hash} included in block {block} but REVERTED"
        )),
        Ok((block, false)) => Ok(block),
        Err(e) => Err(e),
    };
    // Landed or reverted: the words' account says whose they are.
    let after = public_actor_state(wallet, words_account, mint).await;
    let block = match (finished, &after) {
        (Ok(block), _) => block,
        (Err(_), Ok(raw)) if words_are(raw, &cfg, Some(&holding)) == WordsAre::Taken => {
            bail!("{WORDS_TAKEN}")
        }
        (Err(e), _) => return Err(e),
    };
    done.tx = hash.to_string();
    done.block = block;
    done.fee_paid = match read_balance(wallet, params.payer).await {
        Ok(left) => before.saturating_sub(left).to_string(),
        Err(_) => String::new(),
    };
    let record = public_actor_state(wallet, copy_pda(&mint, &cfg, &holding), mint).await;
    done.copy_number = record
        .ok()
        .and_then(|raw| CopyRecordV2::decode_any(&raw))
        .filter(|r| r.config == cfg && r.holding == holding)
        .map_or(0, |r| r.number);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_checked_as_the_program_does() {
        assert_eq!(
            words_of("Pink mohawk, 3D glasses!").unwrap(),
            b"pink mohawk threed glasses"
        );
        for bad in ["", "  ", "789", "café", &"a".repeat(MAX_PROMPT_LEN + 1)] {
            assert_eq!(words_of(bad).unwrap_err().to_string(), PROMPT_REFUSED);
        }
        words_of(&"a".repeat(MAX_PROMPT_LEN)).unwrap();
    }

    #[test]
    fn the_words_account_says_whose_they_are() {
        let id = |n: u8| AccountId::new([n; 32]);
        let raw = WordsRecord {
            version: 1,
            config: id(1),
            holding: id(2),
            number: 7,
        }
        .encode();
        assert_eq!(words_are(&[], &id(1), None), WordsAre::Free);
        assert_eq!(words_are(&raw, &id(1), Some(&id(2))), WordsAre::Ours(7));
        assert_eq!(words_are(&raw, &id(1), Some(&id(3))), WordsAre::Taken);
        assert_eq!(words_are(&raw, &id(1), None), WordsAre::Taken);
        // Something unreadable is never taken for free.
        assert_eq!(words_are(&[9, 9], &id(1), Some(&id(2))), WordsAre::Taken);
    }
}
