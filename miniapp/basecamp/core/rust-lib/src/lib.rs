// SPDX-License-Identifier: MIT OR Apache-2.0
//! Basecamp core wallet module wrapper for `logos_pioneers_core`.
//!
//! Thin trait + `logos_module_install` hook over `pioneers_core::PioneersCore`.
//! Note: intentionally does NOT import `std::sync::Mutex` at top level so it never
//! collides with `generated/provider_gen.rs`.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

use pioneers_core::sdk::Caller;

pub trait LogosPioneersCoreModule: Send + 'static {
    // Names Wallet SDK 1.1 methods
    fn get_config(&mut self) -> String;
    fn request_access(&mut self, reason: String) -> String;
    fn request_access_with(&mut self, reason: String, options_json: String) -> String;
    fn granted_accounts(&mut self) -> String;
    fn account_balances(&mut self) -> String;
    fn propose_call(
        &mut self,
        program_id: String,
        accounts_json: String,
        instruction_hex: String,
        summary: String,
    ) -> String;
    fn propose_private_call(
        &mut self,
        account: String,
        call_json: String,
        summary: String,
    ) -> String;
    fn request_status(&mut self, request_id: String) -> String;
    fn cancel_request(&mut self, request_id: String) -> String;
    fn drop_access(&mut self) -> String;
    fn reverse(&mut self, account: String) -> String;

    // LP-0001 NFT & Membership Proof SDK methods
    fn request_nft_access(&mut self, reason: String) -> String;
    fn granted_nfts(&mut self) -> String;
    fn nft_membership(&mut self, program_id: String, definition: String) -> String;
    fn nft_request_status(&mut self, request_id: String) -> String;
    fn cancel_nft_request(&mut self, request_id: String) -> String;
    fn drop_nft_access(&mut self) -> String;
    fn request_membership_proof(&mut self, request_json: String) -> String;
    fn membership_proof_status(&mut self, request_id: String) -> String;
    fn cancel_membership_proof(&mut self, request_id: String) -> String;

    // Owner-app approval methods (logos_pioneers / Host only via current_caller)
    fn pending_requests(&mut self) -> String;
    fn approve_request(&mut self, request_id: String, accounts_csv: String) -> String;
    fn reject_request(&mut self, request_id: String) -> String;

    // Logos Pioneers extras (start, set_faucet_url, mark_post_copied, clear_pending_create and,
    // since 0.7.0, status, faucet, job, collections_state, prepare_picture and topup:
    // logos_pioneers / Host only via current_caller)
    fn status(&mut self) -> String;
    fn faucet(&mut self, url: String) -> String;
    fn read(&mut self, method: String, params_json: String) -> String;
    fn art_pixels(&mut self, side: String) -> String;
    fn username_check(&mut self, name: String) -> String;
    fn start(&mut self, op: String, args_json: String) -> String;
    fn job(&mut self, id: String) -> String;
    fn set_faucet_url(&mut self, url: String) -> String;
    fn mark_post_copied(&mut self, account: String) -> String;
    fn collections_list(&mut self) -> String;
    fn collections_state(&mut self) -> String;
    fn finisher(&mut self, op: String, args_json: String) -> String;
    fn mint(&mut self, op: String, args_json: String) -> String;
    fn nft_send(&mut self, op: String, args_json: String) -> String;
    // Any app (0.10.0, docs/DRAW-READ.md)
    fn draws(&mut self, config: String) -> String;
    fn draw_row(&mut self, config: String, number: String) -> String;
    fn piece_png(&mut self, config: String, row: String) -> String;
    fn piece_save(&mut self, config: String, row: String) -> String;
    fn share_x(&mut self, text: String) -> String;
    fn clear_pending_create(&mut self) -> String;
    fn cid_pixels(&mut self, cid: String, side: String) -> String;
    fn prepare_picture(&mut self, path: String) -> String;
    fn verify_cid(&mut self, cid: String) -> String;
    fn topup(&mut self, action: String) -> String;
    // Portraits (0.8.0; logos_pioneers / Host only via current_caller)
    fn portraits_generate(&mut self, seed: String, count: String) -> String;
    fn portraits_replace(&mut self, seed: String, args_json: String) -> String;
    fn portraits_save(&mut self, seed: String, draws_json: String) -> String;

    fn on_context_ready(&mut self, _ctx: &RustModuleContext) {}
}

#[cfg(all(not(test), has_provider_gen))]
include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/generated/provider_gen.rs"
));

#[cfg(not(all(not(test), has_provider_gen)))]
#[derive(Debug, Clone, Default)]
pub struct RustModuleContext {
    pub module_path: String,
    pub instance_id: String,
    pub instance_persistence_path: String,
}

#[cfg(not(test))]
fn current_app_caller() -> Caller {
    match logos_rust_sdk::current_caller() {
        logos_rust_sdk::LogosCaller::HostAnchor => Caller::Host,
        logos_rust_sdk::LogosCaller::Module { name, .. } => Caller::App(name),
        logos_rust_sdk::LogosCaller::Operator { name } => Caller::App(name),
        logos_rust_sdk::LogosCaller::Derived { parent, .. } => Caller::App(parent),
        logos_rust_sdk::LogosCaller::Unknown => Caller::Unknown,
    }
}

#[cfg(test)]
thread_local! {
    /// The caller a test call comes from (Basecamp's `current_caller()` outside tests).
    static TEST_CALLER: std::cell::RefCell<Caller> = const { std::cell::RefCell::new(Caller::Host) };
}

#[cfg(test)]
fn current_app_caller() -> Caller {
    TEST_CALLER.with(|c| c.borrow().clone())
}

#[derive(Default)]
struct LogosPioneersPlugin {
    inner: Option<pioneers_core::PioneersCore>,
}

impl LogosPioneersPlugin {
    fn module(&mut self) -> &mut pioneers_core::PioneersCore {
        self.inner.get_or_insert_with(|| {
            let dir = default_data_dir();
            pioneers_core::PioneersCore::new(dir)
        })
    }

    fn safe_call<F: FnOnce(&mut pioneers_core::PioneersCore) -> String>(&mut self, f: F) -> String {
        let m = self.module();
        match catch_unwind(AssertUnwindSafe(move || f(m))) {
            Ok(out) => out,
            Err(_) => serde_json::json!({
                "success": false,
                "ok": false,
                "value": null,
                "error": "Internal error inside logos_pioneers_core."
            })
            .to_string(),
        }
    }
}

fn default_data_dir() -> PathBuf {
    #[cfg(all(not(test), has_provider_gen))]
    if let Some(ctx) = context() {
        if !ctx.instance_persistence_path.trim().is_empty() {
            return PathBuf::from(ctx.instance_persistence_path);
        }
    }
    if let Ok(override_dir) = std::env::var("PIONEERS_DATA_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("logos-pioneers");
    }
    std::env::temp_dir().join("logos-pioneers")
}

impl LogosPioneersCoreModule for LogosPioneersPlugin {
    fn get_config(&mut self) -> String {
        self.safe_call(|m| m.get_config())
    }

    fn request_access(&mut self, reason: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.request_access(&caller, &reason))
    }

    fn request_access_with(&mut self, reason: String, options_json: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.request_access_with(&caller, &reason, &options_json))
    }

    fn granted_accounts(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.granted_accounts(&caller))
    }

    fn account_balances(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.account_balances(&caller))
    }

    fn propose_call(
        &mut self,
        program_id: String,
        accounts_json: String,
        instruction_hex: String,
        summary: String,
    ) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| {
            m.propose_call(
                &caller,
                &program_id,
                &accounts_json,
                &instruction_hex,
                &summary,
            )
        })
    }

    fn propose_private_call(
        &mut self,
        account: String,
        call_json: String,
        summary: String,
    ) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.propose_private_call(&caller, &account, &call_json, &summary))
    }

    fn request_status(&mut self, request_id: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.request_status(&caller, &request_id))
    }

    fn cancel_request(&mut self, request_id: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.cancel_request(&caller, &request_id))
    }

    fn drop_access(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.drop_access(&caller))
    }

    fn reverse(&mut self, account: String) -> String {
        self.safe_call(|m| m.reverse(&account))
    }

    fn request_nft_access(&mut self, reason: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.request_nft_access(&caller, &reason))
    }

    fn granted_nfts(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.granted_nfts(&caller))
    }

    fn nft_membership(&mut self, program_id: String, definition: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.nft_membership(&caller, &program_id, &definition))
    }

    fn nft_request_status(&mut self, request_id: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.nft_request_status(&caller, &request_id))
    }

    fn cancel_nft_request(&mut self, request_id: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.cancel_nft_request(&caller, &request_id))
    }

    fn drop_nft_access(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.drop_nft_access(&caller))
    }

    fn request_membership_proof(&mut self, request_json: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.request_membership_proof(&caller, &request_json))
    }

    fn membership_proof_status(&mut self, request_id: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.membership_proof_status(&caller, &request_id))
    }

    fn cancel_membership_proof(&mut self, request_id: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.cancel_membership_proof(&caller, &request_id))
    }

    fn pending_requests(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.pending_requests(&caller))
    }

    fn approve_request(&mut self, request_id: String, accounts_csv: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.approve_request(&caller, &request_id, &accounts_csv))
    }

    fn reject_request(&mut self, request_id: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.reject_request(&caller, &request_id))
    }

    fn status(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.status_as(&caller))
    }

    fn faucet(&mut self, url: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.faucet_as(&caller, &url))
    }

    fn read(&mut self, method: String, params_json: String) -> String {
        self.safe_call(|m| m.read(&method, &params_json))
    }

    fn art_pixels(&mut self, side: String) -> String {
        self.safe_call(|m| m.art_pixels(&side))
    }

    fn username_check(&mut self, name: String) -> String {
        self.safe_call(|m| m.username_check(&name))
    }

    fn start(&mut self, op: String, args_json: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.start(&caller, &op, &args_json))
    }

    fn job(&mut self, id: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.job_as(&caller, &id))
    }

    fn set_faucet_url(&mut self, url: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.set_faucet_url(&caller, &url))
    }

    fn mark_post_copied(&mut self, account: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.mark_post_copied(&caller, &account))
    }

    fn collections_list(&mut self) -> String {
        self.safe_call(|m| m.collections_list())
    }

    fn collections_state(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.collections_state_as(&caller))
    }

    fn finisher(&mut self, op: String, args_json: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.finisher(&caller, &op, &args_json))
    }

    fn mint(&mut self, op: String, args_json: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.mint(&caller, &op, &args_json))
    }

    fn draws(&mut self, config: String) -> String {
        self.safe_call(|m| m.draws(&config))
    }

    fn draw_row(&mut self, config: String, number: String) -> String {
        self.safe_call(|m| m.draw_row(&config, &number))
    }

    fn piece_png(&mut self, config: String, row: String) -> String {
        self.safe_call(|m| m.piece_png(&config, &row))
    }

    fn piece_save(&mut self, config: String, row: String) -> String {
        self.safe_call(|m| m.piece_save(&config, &row))
    }

    fn share_x(&mut self, text: String) -> String {
        self.safe_call(|m| m.share_x(&text))
    }

    fn nft_send(&mut self, op: String, args_json: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.nft_send(&caller, &op, &args_json))
    }

    fn clear_pending_create(&mut self) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.clear_pending_create(&caller))
    }

    fn cid_pixels(&mut self, cid: String, side: String) -> String {
        self.safe_call(|m| m.cid_pixels(&cid, &side))
    }

    fn prepare_picture(&mut self, path: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.prepare_picture_as(&caller, &path))
    }

    fn verify_cid(&mut self, cid: String) -> String {
        self.safe_call(|m| m.verify_cid(&cid))
    }

    fn topup(&mut self, action: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.topup(&caller, &action))
    }

    fn portraits_generate(&mut self, seed: String, count: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.portraits_generate(&caller, &seed, &count))
    }

    fn portraits_replace(&mut self, seed: String, args_json: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.portraits_replace(&caller, &seed, &args_json))
    }

    fn portraits_save(&mut self, seed: String, draws_json: String) -> String {
        let caller = current_app_caller();
        self.safe_call(|m| m.portraits_save(&caller, &seed, &draws_json))
    }

    fn on_context_ready(&mut self, ctx: &RustModuleContext) {
        if !ctx.instance_persistence_path.trim().is_empty() {
            self.inner = Some(pioneers_core::PioneersCore::new(PathBuf::from(
                &ctx.instance_persistence_path,
            )));
        }
    }
}

#[cfg(all(not(test), has_provider_gen))]
#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<LogosPioneersPlugin>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_exposes_sdk_config_and_refuses_bad_read_method() {
        let dir =
            std::env::temp_dir().join(format!("logos-pioneers-plugin-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut plugin = LogosPioneersPlugin::default();
        plugin.on_context_ready(&RustModuleContext {
            module_path: String::new(),
            instance_id: "test".to_owned(),
            instance_persistence_path: dir.display().to_string(),
        });
        let cfg: serde_json::Value = serde_json::from_str(&plugin.get_config()).unwrap();
        assert_eq!(cfg["success"], true);
        assert_eq!(cfg["value"]["wallet_sdk"]["name"], "names-wallet");
        assert_eq!(cfg["value"]["wallet_sdk"]["version"], "1.1");
        assert_eq!(cfg["value"]["wallet_sdk"]["app"], "logos_pioneers");

        let bad_read: serde_json::Value =
            serde_json::from_str(&plugin.read("sendTransaction".to_owned(), "[]".to_owned()))
                .unwrap();
        assert_eq!(bad_read["ok"], false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 0.7.0: another app gets the public config but none of the wallet's own data: `status`,
    /// `job`, `collections_state`, `faucet`, `prepare_picture` and `topup` are refused, also for
    /// `logos_pioneers_backend`.
    #[test]
    fn another_app_cannot_read_status_or_use_the_wallet() {
        let dir = std::env::temp_dir().join(format!(
            "logos-pioneers-plugin-owner-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut plugin = LogosPioneersPlugin::default();
        plugin.on_context_ready(&RustModuleContext {
            module_path: String::new(),
            instance_id: "test".to_owned(),
            instance_persistence_path: dir.display().to_string(),
        });
        for name in ["my_club_ui", "my_club_ui_backend", "logos_pioneers_backend"] {
            TEST_CALLER.with(|c| *c.borrow_mut() = Caller::App(name.to_owned()));
            let cfg: serde_json::Value = serde_json::from_str(&plugin.get_config()).unwrap();
            assert_eq!(cfg["success"], true, "{name}");
            assert!(cfg["value"]["membership_proof"]["gate"].is_string());
            for (method, out) in [
                ("status", plugin.status()),
                ("job", plugin.job("job-1".to_owned())),
                ("collections_state", plugin.collections_state()),
                ("faucet", plugin.faucet(String::new())),
                (
                    "prepare_picture",
                    plugin.prepare_picture("/etc/hosts".to_owned()),
                ),
                ("topup", plugin.topup("request".to_owned())),
            ] {
                let v: serde_json::Value = serde_json::from_str(&out).unwrap();
                assert_eq!(v["ok"], false, "{name} {method}: {v}");
                assert_eq!(
                    v,
                    pioneers_core::owner_only_refusal(),
                    "{name} {method}: {v}"
                );
                assert_eq!(
                    v["error"], "OWNER_ONLY: Only the Logos Pioneers app can do this.",
                    "{name} {method}: {v}"
                );
                for leak in ["public", "private", "balance", "accounts", "holds_nft"] {
                    assert!(v.get(leak).is_none(), "{name} {method} leaks {leak}: {v}");
                }
            }
        }
        TEST_CALLER.with(|c| *c.borrow_mut() = Caller::Host);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
