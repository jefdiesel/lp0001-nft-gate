// SPDX-License-Identifier: MIT OR Apache-2.0
//! Prover (`r0vm` 3.1.0) and `pioneers` helper CLI discovery & installer.
//!
//! Mirrors Names Wallet's helper + `r0vm` pattern (`basecamp-module/rust-lib/src/cli.rs`):
//! - Helper binary lives at `<data_dir>/bin/pioneers` (or `PIONEERS_HELPER_BIN` in tests/dev).
//! - RISC Zero's `r0vm` 3.1.0 lives right beside it at `<helper_dir>/r0vm` (or `RISC0_SERVER_PATH`).
//! - Never hangs when missing: reports a plain `prover` status and refuses proving jobs upfront.
//! - Installer verifies SHA-256 of each download BEFORE `chmod 755` and atomic `mv`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::config::{NetworkConfig, PlatformTools};

pub const REQUIRED_R0VM_VERSION: &str = "3.1.0";

/// Embedded POSIX `/bin/sh` installer for the `pioneers` helper binary and `r0vm` 3.1.0.
/// Picks per-platform URLs and SHA-256 digests from environment variables using `uname`,
/// fails closed on any missing, empty, or malformed SHA-256 (including TODO placeholders),
/// downloads each artifact to a temporary `.download` file in `$PIONEERS_INSTALL_DIR`,
/// verifies its SHA-256 before making it executable, and atomically moves it into place.
pub const INSTALLER_SCRIPT: &str = r#"#!/bin/sh
set -eu

case "$(uname -s)/$(uname -m)" in
  Darwin/arm64)
    HELPER_URL="${PIONEERS_HELPER_URL_DARWIN_ARM64:-}"
    HELPER_SHA256="${PIONEERS_HELPER_SHA256_DARWIN_ARM64:-}"
    PROVER_URL="${PIONEERS_PROVER_URL_DARWIN_ARM64:-}"
    PROVER_SHA256="${PIONEERS_PROVER_SHA256_DARWIN_ARM64:-}"
    ;;
  Linux/x86_64)
    HELPER_URL="${PIONEERS_HELPER_URL_LINUX_X86_64:-}"
    HELPER_SHA256="${PIONEERS_HELPER_SHA256_LINUX_X86_64:-}"
    PROVER_URL="${PIONEERS_PROVER_URL_LINUX_X86_64:-}"
    PROVER_SHA256="${PIONEERS_PROVER_SHA256_LINUX_X86_64:-}"
    ;;
  *)
    echo "no build for $(uname -s)/$(uname -m): Logos Pioneers prover runs on Apple silicon Macs and Linux x86_64" >&2
    exit 3
    ;;
esac

require_sha256() {
  label="$1"
  val="$2"
  case "$val" in
    ""|*[!0-9a-f]*)
      echo "Missing or invalid SHA-256 checksum for $label: refusing to install" >&2
      exit 2
      ;;
  esac
  if [ "${#val}" -ne 64 ]; then
    echo "Missing or invalid SHA-256 checksum for $label: refusing to install" >&2
    exit 2
  fi
}

if [ -z "$HELPER_URL" ] && [ -z "$PROVER_URL" ]; then
  echo "No prover download URLs configured for $(uname -s)/$(uname -m)" >&2
  exit 2
fi
if [ -n "$HELPER_URL" ]; then
  require_sha256 "pioneers helper" "$HELPER_SHA256"
fi
if [ -n "$PROVER_URL" ]; then
  require_sha256 "r0vm 3.1.0" "$PROVER_SHA256"
fi

if command -v sha256sum >/dev/null 2>&1; then
  sha() { sha256sum "$1" | cut -d' ' -f1; }
else
  sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
fi

mkdir -p "$PIONEERS_INSTALL_DIR"

fetch_checked() {
  label="$1"
  url="$2"
  expected_sha="$3"
  dest="$4"
  require_sha256 "$label" "$expected_sha"
  part="$PIONEERS_INSTALL_DIR/.$(basename "$dest").download"
  rm -f "$part"
  echo "Downloading $label..."
  if ! curl -fsSL --retry 2 --connect-timeout 20 -o "$part" "$url"; then
    rm -f "$part"
    echo "Could not download $label: check your connection or release URL" >&2
    exit 4
  fi
  got="$(sha "$part")"
  if [ "$got" != "$expected_sha" ]; then
    rm -f "$part"
    echo "Checksum mismatch for $label: expected $expected_sha, got $got" >&2
    exit 5
  fi
  chmod 755 "$part"
  mv -f "$part" "$dest"
  echo "Installed $dest"
}

if [ -n "$HELPER_URL" ]; then
  fetch_checked "pioneers helper" "$HELPER_URL" "$HELPER_SHA256" "$PIONEERS_INSTALL_DIR/pioneers"
fi

if [ -n "$PROVER_URL" ]; then
  case "$PROVER_URL" in
    *.tgz|*.tar.gz)
      part="$PIONEERS_INSTALL_DIR/.r0vm.tgz.download"
      tmpd="$PIONEERS_INSTALL_DIR/.r0vm.extract"
      rm -rf "$part" "$tmpd"
      echo "Downloading RISC Zero prover (r0vm 3.1.0)..."
      if ! curl -fsSL --retry 2 --connect-timeout 20 -o "$part" "$PROVER_URL"; then
        rm -f "$part"
        echo "Could not install r0vm: download failed" >&2
        exit 6
      fi
      got="$(sha "$part")"
      if [ "$got" != "$PROVER_SHA256" ]; then
        rm -f "$part"
        echo "Checksum mismatch for r0vm archive: expected $PROVER_SHA256, got $got" >&2
        exit 7
      fi
      mkdir -p "$tmpd"
      tar -xzf "$part" -C "$tmpd" r0vm
      chmod 755 "$tmpd/r0vm"
      mv -f "$tmpd/r0vm" "$PIONEERS_INSTALL_DIR/r0vm"
      rm -rf "$part" "$tmpd"
      echo "Installed $PIONEERS_INSTALL_DIR/r0vm"
      ;;
    *)
      fetch_checked "r0vm 3.1.0" "$PROVER_URL" "$PROVER_SHA256" "$PIONEERS_INSTALL_DIR/r0vm"
      ;;
  esac
fi
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProverInfo {
    pub ready: bool,
    pub dev_mode: bool,
    pub helper_installed: bool,
    pub r0vm_installed: bool,
    pub install_configured: bool,
    pub helper_path: Option<String>,
    pub r0vm_path: Option<String>,
    pub r0vm_version: Option<String>,
    pub message: String,
}

pub fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

pub fn bin_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("bin")
}

/// Resolves the `pioneers` helper binary path (`override` -> `PIONEERS_HELPER_BIN` -> `<data_dir>/bin/pioneers`).
pub fn find_helper(data_dir: &Path, helper_override: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = helper_override {
        if is_executable(p) {
            return Some(p.to_path_buf());
        }
    }
    if let Ok(env_p) = std::env::var("PIONEERS_HELPER_BIN") {
        let p = PathBuf::from(env_p.trim());
        if !env_p.trim().is_empty() && is_executable(&p) {
            return Some(p);
        }
    }
    let bundled = bin_dir(data_dir).join("pioneers");
    if is_executable(&bundled) {
        return Some(bundled);
    }
    None
}

/// Whether RISC Zero's `r0vm` prover is where the helper looks for it: `RISC0_SERVER_PATH` or
/// next to `program` (or in `<data_dir>/bin/r0vm`).
pub fn find_r0vm(data_dir: &Path, helper: Option<&Path>) -> Option<PathBuf> {
    if let Some(env_p) = std::env::var_os("RISC0_SERVER_PATH") {
        let p = PathBuf::from(env_p);
        if is_executable(&p) {
            return Some(p);
        }
    }
    if let Some(h) = helper {
        let canon = h.canonicalize().unwrap_or_else(|_| h.to_path_buf());
        if let Some(dir) = canon.parent() {
            let sib = dir.join("r0vm");
            if is_executable(&sib) {
                return Some(sib);
            }
        }
    }
    let in_bin = bin_dir(data_dir).join("r0vm");
    if is_executable(&in_bin) {
        return Some(in_bin);
    }
    None
}

/// `r0vm --version`, asked once per binary (path + modified time): `status` runs every few seconds.
fn r0vm_version_cached(p: &Path) -> Option<String> {
    type Seen = Option<(PathBuf, Option<SystemTime>, Option<String>)>;
    static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();
    let modified = std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut seen = SEEN
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some((path, at, version)) = seen.as_ref() {
        if path == p && *at == modified {
            return version.clone();
        }
    }
    let version = r0vm_version(p);
    *seen = Some((p.to_path_buf(), modified, version.clone()));
    version
}

fn r0vm_version(p: &Path) -> Option<String> {
    // Never invoke anything named `r0vm.real` outside explicit user proving.
    if p.file_name().and_then(|n| n.to_str()) == Some("r0vm.real") {
        return Some(format!("r0vm {REQUIRED_R0VM_VERSION}"));
    }
    let out = Command::new(p)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub fn has_prover(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    if std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1") {
        return find_helper(data_dir, helper_override).is_some();
    }
    let helper = find_helper(data_dir, helper_override);
    helper.is_some() && find_r0vm(data_dir, helper.as_deref()).is_some()
}

pub fn inspect_prover(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) -> ProverInfo {
    let dev_mode = std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1");
    let helper = find_helper(data_dir, helper_override);
    let r0vm = find_r0vm(data_dir, helper.as_deref());
    let helper_installed = helper.is_some();
    let r0vm_installed = r0vm.is_some();
    let install_configured = cfg
        .tools
        .for_current_platform()
        .map(PlatformTools::is_ready_to_install)
        .unwrap_or(false);

    let r0vm_version = r0vm.as_deref().and_then(r0vm_version_cached);

    let ready = helper_installed && (dev_mode || r0vm_installed);
    let message = if ready {
        if dev_mode {
            "Prover ready (local dev mode).".to_owned()
        } else {
            "Prover installed and ready.".to_owned()
        }
    } else if !helper_installed && !r0vm_installed {
        if install_configured {
            "The proving tools aren't installed yet. Install them once before claiming or proving."
                .to_owned()
        } else {
            "The proving tools aren't installed yet, and their download URLs aren't configured yet."
                .to_owned()
        }
    } else if !helper_installed {
        "The Logos Pioneers helper binary isn't installed yet.".to_owned()
    } else {
        format!(
            "RISC Zero's prover (r0vm {REQUIRED_R0VM_VERSION}) isn't installed yet, so private claiming and proving can't run."
        )
    };

    ProverInfo {
        ready,
        dev_mode,
        helper_installed,
        r0vm_installed,
        install_configured,
        helper_path: helper.map(|p| p.display().to_string()),
        r0vm_path: r0vm.map(|p| p.display().to_string()),
        r0vm_version,
        message,
    }
}
