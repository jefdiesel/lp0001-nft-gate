// SPDX-License-Identifier: MIT OR Apache-2.0
//! CLI entrypoint for `pioneers-cards` (read → render → store → publish).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pioneers_cards::card::{
    build_card_text, render_card_html, render_index_html, sha256_hex, write_if_changed,
    DEFAULT_FOOTER,
};
use pioneers_cards::render::render_card_png;
use pioneers_cards::rpc_room::{
    account_to_b58, parse_account_id, read_entry, read_room_state, resolve_lns_name,
};
use pioneers_cards::state::{CardsState, StoredCard};
use pioneers_cards::store::{
    check_wallet_balance, format_u128, store_card_png, StoreConfig, StoreError, MIN_WALLET_BALANCE,
};

const DEFAULT_RPC: &str = "https://testnet.lez.logos.co";
const DEFAULT_LNS_REGISTRY: &str = "7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U";

const EXIT_OK: u8 = 0;
const EXIT_ERR: u8 = 1;
const EXIT_LOW_BALANCE: u8 = 3;

#[derive(Debug)]
struct RunConfig {
    rpc_url: String,
    room_program: String,
    lns_registry: String,
    wallet_dir: Option<PathBuf>,
    from_account: Option<String>,
    wallet_password: Option<String>,
    names_bin: PathBuf,
    chunk_program: Option<String>,
    network: Option<String>,
    min_balance: u128,
    out_dir: PathBuf,
    state_file: PathBuf,
    work_dir: PathBuf,
    art_png: PathBuf,
    render_script: PathBuf,
    base_url: Option<String>,
    footer: String,
}

fn env_non_empty(key: &str) -> Option<String> {
    env::var(key).ok().and_then(|v| {
        let t = v.trim().to_owned();
        if t.is_empty() {
            None
        } else {
            Some(t)
        }
    })
}

fn load_config_from_env() -> Result<RunConfig, String> {
    let rpc_url = env_non_empty("CARDS_RPC").unwrap_or_else(|| DEFAULT_RPC.to_owned());
    let room_program = env_non_empty("CARDS_ROOM_PROGRAM").ok_or_else(|| {
        "CARDS_ROOM_PROGRAM is required (base58 room program account ID)".to_owned()
    })?;
    let lns_registry = match env::var("CARDS_LNS_REGISTRY") {
        Ok(v) => v.trim().to_owned(),
        Err(_) => DEFAULT_LNS_REGISTRY.to_owned(),
    };
    let wallet_dir = env_non_empty("CARDS_WALLET").map(PathBuf::from);
    let from_account = env_non_empty("CARDS_FROM");
    let wallet_password = env::var("CARDS_WALLET_PASSWORD")
        .ok()
        .or_else(|| env::var("LEE_WALLET_PASSWORD").ok());
    let names_bin =
        PathBuf::from(env_non_empty("CARDS_NAMES_BIN").unwrap_or_else(|| "names".to_owned()));
    let chunk_program =
        env_non_empty("CARDS_CHUNK_PROGRAM").or_else(|| env_non_empty("LEZ_CHUNK_PROGRAM"));
    let network = env_non_empty("CARDS_NETWORK");
    let min_balance = match env_non_empty("CARDS_MIN_BALANCE") {
        Some(raw) => raw
            .parse::<u128>()
            .map_err(|_| format!("invalid CARDS_MIN_BALANCE '{raw}'"))?,
        None => MIN_WALLET_BALANCE,
    };
    let out_dir =
        PathBuf::from(env_non_empty("CARDS_OUT_DIR").unwrap_or_else(|| "out/pioneers".to_owned()));
    let state_file = env_non_empty("CARDS_STATE_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| out_dir.join(".cards-state.json"));
    let work_dir = env_non_empty("CARDS_WORK_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| out_dir.join(".cards-work"));
    let art_png = PathBuf::from(
        env_non_empty("CARDS_ART_PNG")
            .unwrap_or_else(|| "out/pioneers/.pioneers-art.png".to_owned()),
    );
    let render_script = PathBuf::from(
        env_non_empty("CARDS_RENDER_SCRIPT").unwrap_or_else(|| "tools/cards/render.sh".to_owned()),
    );
    let base_url = env_non_empty("CARDS_BASE_URL");
    let footer = env_non_empty("CARDS_FOOTER").unwrap_or_else(|| DEFAULT_FOOTER.to_owned());

    Ok(RunConfig {
        rpc_url,
        room_program,
        lns_registry,
        wallet_dir,
        from_account,
        wallet_password,
        names_bin,
        chunk_program,
        network,
        min_balance,
        out_dir,
        state_file,
        work_dir,
        art_png,
        render_script,
        base_url,
        footer,
    })
}

fn all_published_outputs_exist(out_dir: &Path, state: &CardsState) -> bool {
    if !out_dir.join("index.html").exists() || !out_dir.join("cards.json").exists() {
        return false;
    }
    for number in state.entries.keys() {
        let dir = out_dir.join(number.to_string());
        if !dir.join("card.png").exists() || !dir.join("index.html").exists() {
            return false;
        }
    }
    true
}

fn publish_site(
    out_dir: &Path,
    state: &CardsState,
    base_url: Option<&str>,
    footer: &str,
) -> Result<usize, String> {
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("create out dir {}: {e}", out_dir.display()))?;

    let cards = state.published_cards();
    let mut written = 0usize;

    for card in &cards {
        let page_path = out_dir.join(card.number.to_string()).join("index.html");
        let html = render_card_html(card, state.first_line, base_url, footer);
        if write_if_changed(&page_path, html.as_bytes())? {
            written += 1;
        }
    }

    let index_html = render_index_html(&cards, state.cap, state.first_line, footer);
    if write_if_changed(&out_dir.join("index.html"), index_html.as_bytes())? {
        written += 1;
    }

    let mut cards_json =
        serde_json::to_string_pretty(&cards).map_err(|e| format!("serialize cards.json: {e}"))?;
    cards_json.push('\n');
    if write_if_changed(&out_dir.join("cards.json"), cards_json.as_bytes())? {
        written += 1;
    }

    Ok(written)
}

fn run_pipeline(cfg: &RunConfig) -> u8 {
    let room_program_id = match parse_account_id(&cfg.room_program) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("pioneers-cards: {e}");
            return EXIT_ERR;
        }
    };
    let room_program_b58 = account_to_b58(&room_program_id);

    // 1. Read room state via getAccountView only.
    let room_state = match read_room_state(&cfg.rpc_url, &room_program_id) {
        Ok(Some(s)) => s,
        Ok(None) => {
            eprintln!(
                "pioneers-cards: room state not initialized yet for program {room_program_b58}"
            );
            return EXIT_OK;
        }
        Err(e) => {
            eprintln!("pioneers-cards: failed to read room state: {e}");
            return EXIT_ERR;
        }
    };

    // Load or initialize state file.
    let mut state = match CardsState::load(&cfg.state_file) {
        Ok(Some(existing)) if existing.room_program == room_program_b58 => existing,
        Ok(Some(other)) => {
            eprintln!(
                "pioneers-cards: state file {} belongs to room program {} (expected {room_program_b58}); refusing to overwrite",
                cfg.state_file.display(),
                other.room_program
            );
            return EXIT_ERR;
        }
        Ok(None) => CardsState::empty(&room_program_b58, room_state.cap, room_state.first_line),
        Err(e) => {
            eprintln!("pioneers-cards: {e}");
            return EXIT_ERR;
        }
    };
    state.cap = room_state.cap;
    state.first_line = room_state.first_line;

    let missing = state.missing_entries(room_state.total);

    // Fast path: nothing new on chain and all static outputs already present.
    if missing.is_empty() && all_published_outputs_exist(&cfg.out_dir, &state) {
        println!(
            "pioneers-cards: up to date ({}/{} entries, nothing new)",
            state.entries.len(),
            state.cap
        );
        return EXIT_OK;
    }

    // Re-render any completed card whose local card.png was removed, without re-uploading.
    for stored in state.entries.values() {
        let png_path = cfg.out_dir.join(stored.number.to_string()).join("card.png");
        if !png_path.exists() {
            let card_text = build_card_text(
                stored.number,
                &stored.actor,
                (!stored.username.is_empty()).then_some(stored.username.as_str()),
                stored.lns_name.as_deref(),
                stored.block,
                &stored.note,
                state.first_line,
                &cfg.footer,
            );
            if let Err(e) = render_card_png(
                &cfg.render_script,
                &cfg.art_png,
                &cfg.work_dir,
                &card_text,
                &png_path,
            ) {
                eprintln!(
                    "pioneers-cards: failed to restore local PNG for #{}: {e}",
                    stored.number
                );
            }
        }
    }

    let mut processed = 0usize;
    let mut failed = 0usize;
    let mut stopped_low_balance = false;

    if !missing.is_empty() {
        let Some(wallet_dir) = &cfg.wallet_dir else {
            eprintln!(
                "pioneers-cards: {} new entry/entries found, but CARDS_WALLET is not set",
                missing.len()
            );
            return EXIT_ERR;
        };
        let store_cfg = StoreConfig {
            names_bin: cfg.names_bin.clone(),
            wallet_dir: wallet_dir.clone(),
            from_account: cfg.from_account.clone(),
            wallet_password: cfg.wallet_password.clone(),
            rpc_url: cfg.rpc_url.clone(),
            chunk_program: cfg.chunk_program.clone(),
            lns_registry: if cfg.lns_registry.is_empty() {
                None
            } else {
                Some(cfg.lns_registry.clone())
            },
            network: cfg.network.clone(),
            min_balance: cfg.min_balance,
        };

        for number in missing {
            // Check wallet balance before each upload so we stop immediately if < 20M.
            let (payer, balance) = match check_wallet_balance(&store_cfg) {
                Ok(v) => v,
                Err(StoreError::LowBalance {
                    account,
                    balance,
                    minimum,
                }) => {
                    eprintln!(
                        "pioneers-cards: STOP — {}",
                        StoreError::LowBalance {
                            account,
                            balance,
                            minimum
                        }
                    );
                    stopped_low_balance = true;
                    break;
                }
                Err(StoreError::Failed(msg)) => {
                    eprintln!("pioneers-cards: balance check failed before #{number}: {msg}");
                    failed += 1;
                    break;
                }
            };
            println!(
                "pioneers-cards: processing #{number} (wallet Public/{payer} balance {} LEZ)",
                format_u128(balance)
            );

            // 1. Read entry via getAccountView.
            let entry = match read_entry(&cfg.rpc_url, &room_program_id, number) {
                Ok(Some(e)) => e,
                Ok(None) => {
                    eprintln!(
                        "pioneers-cards: entry #{number} not found on chain; skipping for retry"
                    );
                    failed += 1;
                    continue;
                }
                Err(e) => {
                    eprintln!("pioneers-cards: failed to read entry #{number}: {e}");
                    failed += 1;
                    continue;
                }
            };

            let actor_b58 = account_to_b58(&entry.actor);

            // 2. Resolve bare LNS name via lns.rs (getAccountView only).
            let lns_name = match resolve_lns_name(&cfg.rpc_url, &cfg.lns_registry, &actor_b58) {
                Ok(name) => name,
                Err(e) => {
                    eprintln!(
                        "pioneers-cards: LNS reverse lookup error for #{number} ({actor_b58}): {e}; retrying next run"
                    );
                    failed += 1;
                    continue;
                }
            };

            let card_text = build_card_text(
                entry.number,
                &actor_b58,
                (!entry.username.is_empty()).then_some(entry.username.as_str()),
                lns_name.as_deref(),
                entry.block_id,
                &entry.message,
                state.first_line,
                &cfg.footer,
            );

            // 3. Render 1200x630 PNG via Qt QML.
            let png_path = cfg.out_dir.join(entry.number.to_string()).join("card.png");
            let png_bytes = match render_card_png(
                &cfg.render_script,
                &cfg.art_png,
                &cfg.work_dir,
                &card_text,
                &png_path,
            ) {
                Ok(bytes) => bytes,
                Err(e) => {
                    eprintln!("pioneers-cards: render failed for #{number}: {e}");
                    failed += 1;
                    continue;
                }
            };

            // 4. Store PNG on LEZ with ChunkTech via `names chunk put`.
            let resume_path = cfg.work_dir.join(format!("entry-{number}.lezchunk.json"));
            let cid = match store_card_png(&store_cfg, &payer, &png_path, &resume_path) {
                Ok(c) => c,
                Err(StoreError::Failed(msg)) => {
                    eprintln!("pioneers-cards: ChunkTech store failed for #{number}: {msg}");
                    failed += 1;
                    continue;
                }
                Err(low @ StoreError::LowBalance { .. }) => {
                    eprintln!("pioneers-cards: STOP — {low}");
                    stopped_low_balance = true;
                    break;
                }
            };

            let stored = StoredCard {
                number: card_text.number,
                actor: card_text.actor,
                username: card_text.username,
                lns_name: card_text.lns_name,
                name: card_text.display_name,
                block: card_text.block,
                note: card_text.note,
                first_line: card_text.first_line,
                cid: cid.clone(),
                png_sha256: sha256_hex(&png_bytes),
            };
            state.entries.insert(entry.number, stored);
            if let Err(e) = state.save(&cfg.state_file) {
                eprintln!("pioneers-cards: warning: failed to save state after #{number}: {e}");
            }
            println!(
                "pioneers-cards: stored #{number} ({}) -> {cid}",
                state.entries[&entry.number].name
            );
            processed += 1;
        }
    }

    // Save state & publish static HTML/JSON (only writes files that actually changed).
    if let Err(e) = state.save(&cfg.state_file) {
        eprintln!("pioneers-cards: failed to save state file: {e}");
        return EXIT_ERR;
    }
    let files_written =
        match publish_site(&cfg.out_dir, &state, cfg.base_url.as_deref(), &cfg.footer) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("pioneers-cards: failed to publish static site: {e}");
                return EXIT_ERR;
            }
        };

    println!(
        "pioneers-cards: done (total={}/{}, processed={}, failed={}, pages_written={})",
        state.entries.len(),
        state.cap,
        processed,
        failed,
        files_written
    );

    if stopped_low_balance {
        EXIT_LOW_BALANCE
    } else if failed > 0 {
        EXIT_ERR
    } else {
        EXIT_OK
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--help")
        || args.first().map(String::as_str) == Some("-h")
    {
        println!(
            "Usage: pioneers-cards [run]\n\n\
             Reads Logos Pioneers room entries via getAccountView, resolves bare LNS names,\n\
             renders 1200x630 PNG cards offscreen with Qt QML, stores each PNG via `names chunk put`,\n\
             and publishes static HTML + JSON under CARDS_OUT_DIR (default out/pioneers)."
        );
        return ExitCode::from(EXIT_OK);
    }

    let cfg = match load_config_from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pioneers-cards: configuration error: {e}");
            return ExitCode::from(EXIT_ERR);
        }
    };
    ExitCode::from(run_pipeline(&cfg))
}
