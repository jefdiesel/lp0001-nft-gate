// SPDX-License-Identifier: MIT OR Apache-2.0
//! Prover (`r0vm` 3.1.0) and `pioneers` helper CLI discovery & installer.
//!
//! - **One shared prover (0.7.0).** RISC Zero's `r0vm` is the same file for every app on LEZ, so
//!   it lives once per version in `~/.config/logos-prover/risc0-<version>/r0vm`, shared with Names
//!   Wallet and any other app. Lookup order: `RISC0_SERVER_PATH` (dev/tests), the shared folder,
//!   Names Wallet's `~/.config/logos-names/bin/r0vm`, then the copy older Pioneers versions put
//!   beside the helper. Each must answer `--version` with exactly 3.1.0, or it counts as missing.
//! - "Install proving tools" fills the shared folder: it keeps a good one, links to an existing
//!   good link (such as a guard wrapper; never `r0vm.real`), copies an existing
//!   good file, or downloads RISC Zero's own archive (SHA-256 pinned). It never replaces a link.
//! - **The helper ships inside the package (0.7.0).** The app passes the path and SHA-256 of
//!   `qml/bundled/pioneers`; the core checks the bytes and puts them at `<data_dir>/bin/pioneers`
//!   (new file, then renamed over). `PIONEERS_HELPER_BIN` still overrides it in dev/tests.
//! - Never hangs when missing: reports a plain `prover` status and refuses proving jobs upfront.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::config::{is_valid_sha256, NetworkConfig, PlatformTools};

pub const REQUIRED_R0VM_VERSION: &str = "3.1.0";
pub const MIN_HELPER_VERSION: &str = "0.2.0";
/// The helper that can claim from mint v2 (`collection-claim --record-copy`) and store a picture
/// list (`chunk-upload --art-list`): helper 0.3.0, shipped inside Logos Pioneers 0.7.0. Older helpers keep working for
/// everything else, including mint v1 collections.
pub const PER_COPY_HELPER_VERSION: &str = "0.3.0";
pub const PER_COPY_HELPER_MESSAGE: &str =
    "This needs the helper that comes with Logos Pioneers 0.7.0. Press Update proving tools, or reopen Logos Pioneers.";
/// Helper version that can store a game run record and open a holding (Finisher NFTs, 0.7.2).
pub const FINISHER_HELPER_VERSION: &str = "0.3.1";
pub const FINISHER_HELPER_MESSAGE: &str =
    "This needs the helper that comes with Logos Pioneers 0.7.2. Reopen Logos Pioneers, or press Update proving tools.";
/// Helper version that sends a game claim's run record and holding with pinned fees, without
/// simulating them with RISC Zero's r0vm (`--no-simulate`, Logos Pioneers 0.8.2): a game NFT
/// claim needs no proving tools. An older helper would simulate, so it is never used for one.
pub const PINNED_HELPER_VERSION: &str = "0.3.3";
pub const PINNED_HELPER_MESSAGE: &str =
    "This claim needs Logos Pioneers 0.8.2. Update or reopen Logos Pioneers, then try again.";
/// Helper version that claims from a random collection (`app draw-claim`, Logos Pioneers 0.12.0).
pub const DRAW_HELPER_VERSION: &str = "0.7.0";
/// Helper version that claims a copy made from a prompt (`app prompt-claim`, Logos Pioneers 0.10.0).
pub const PROMPT_HELPER_VERSION: &str = "0.5.0";
/// Helper version that sends an NFT to another account (`app nft-send`, Logos Pioneers 0.11.0).
pub const SEND_HELPER_VERSION: &str = "0.6.0";
/// Helper version that makes an app's off-chain proof (`app prove --offchain`, Logos Pioneers
/// 0.9.0). An older helper proves only for the room, so for another app it counts as missing.
pub const OFFCHAIN_HELPER_VERSION: &str = "0.4.0";
pub const OFFCHAIN_HELPER_MESSAGE: &str =
    "Proofs for other apps need the helper that comes with Logos Pioneers 0.9.0. Update or reopen Logos Pioneers, then press Install proving tools.";
pub const HELPER_OUTDATED_MESSAGE: &str =
    "The Logos Pioneers helper is out of date. Press Update proving tools.";
/// The shared prover folder under the home folder: one `risc0-<version>/r0vm` per version.
pub const SHARED_PROVER_DIR: &str = ".config/logos-prover";
/// Names Wallet's folder, whose `r0vm` (the same RISC Zero file) is used when it's the right version.
pub const NAMES_PROVER_DIR: &str = ".config/logos-names/bin";
/// The helper's file name inside the app package (`qml/bundled/pioneers`) and in `<data_dir>/bin`.
pub const BUNDLED_HELPER_FILE: &str = "pioneers";
pub const BUNDLED_HELPER_MISMATCH: &str =
    "The helper inside this Logos Pioneers package doesn't match its checksum, so nothing was installed. Install the Logos Pioneers package again.";
pub const NO_BUNDLED_HELPER: &str =
    "This Logos Pioneers package has no helper inside. Install the Logos Pioneers package again.";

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

# Temporary files carry this run's process id, so two apps installing into the shared folder at
# once never write the same file; each result is renamed into place in one step.
TAG="$$"
cleanup() {
  rm -rf "$PIONEERS_INSTALL_DIR/.pioneers.$TAG.download" "$PIONEERS_INSTALL_DIR/.r0vm.$TAG.download" \
    "$PIONEERS_INSTALL_DIR/.r0vm.$TAG.tgz.download" "$PIONEERS_INSTALL_DIR/.r0vm.$TAG.extract"
}
trap cleanup EXIT

fetch_checked() {
  label="$1"
  url="$2"
  expected_sha="$3"
  dest="$4"
  require_sha256 "$label" "$expected_sha"
  part="$PIONEERS_INSTALL_DIR/.$(basename "$dest").$TAG.download"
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

R0VM_DEST="$PIONEERS_INSTALL_DIR/r0vm"
R0VM_OK=0
if [ -x "$R0VM_DEST" ]; then
  R0VM_VER="$("$R0VM_DEST" --version 2>/dev/null || true)"
  case "$R0VM_VER" in
    *" 3.1.0"|"3.1.0") R0VM_OK=1 ;;
  esac
fi

if [ "$R0VM_OK" -eq 1 ]; then
  echo "Keeping existing $R0VM_DEST ($R0VM_VER)"
elif [ -L "$R0VM_DEST" ]; then
  # A link (such as a guard wrapper) is never replaced or followed and overwritten.
  echo "$R0VM_DEST is a link that doesn't give r0vm 3.1.0, so it was left as it is" >&2
  exit 8
elif [ -n "$PROVER_URL" ]; then
  case "$PROVER_URL" in
    *.tgz|*.tar.gz)
      part="$PIONEERS_INSTALL_DIR/.r0vm.$TAG.tgz.download"
      tmpd="$PIONEERS_INSTALL_DIR/.r0vm.$TAG.extract"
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
      case "$("$tmpd/r0vm" --version 2>/dev/null || true)" in
        *" 3.1.0"|"3.1.0") ;;
        *)
          echo "The downloaded r0vm isn't version 3.1.0: not installed" >&2
          exit 9
          ;;
      esac
      mv -f "$tmpd/r0vm" "$R0VM_DEST"
      echo "Installed $R0VM_DEST"
      ;;
    *)
      fetch_checked "r0vm 3.1.0" "$PROVER_URL" "$PROVER_SHA256" "$R0VM_DEST"
      ;;
  esac
fi
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProverInfo {
    pub ready: bool,
    pub dev_mode: bool,
    pub helper_installed: bool,
    pub helper_outdated: bool,
    pub r0vm_installed: bool,
    pub install_configured: bool,
    pub helper_path: Option<String>,
    pub helper_version: Option<String>,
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

/// Resolves the `pioneers` helper binary path and whether it came from a dev/test override
/// (`helper_override` or `PIONEERS_HELPER_BIN`).
pub fn find_helper_with_env(
    data_dir: &Path,
    helper_override: Option<&Path>,
    env_helper_bin: Option<&str>,
) -> Option<(PathBuf, bool)> {
    if let Some(p) = helper_override {
        if is_executable(p) {
            return Some((p.to_path_buf(), true));
        }
    }
    if let Some(env_p) = env_helper_bin {
        let p = PathBuf::from(env_p.trim());
        if !env_p.trim().is_empty() && is_executable(&p) {
            return Some((p, true));
        }
    }
    let bundled = bin_dir(data_dir).join("pioneers");
    if is_executable(&bundled) {
        return Some((bundled, false));
    }
    None
}

/// Resolves the `pioneers` helper binary path and whether it came from a dev/test override
/// (`helper_override` or `PIONEERS_HELPER_BIN`).
pub fn find_helper_with_source(
    data_dir: &Path,
    helper_override: Option<&Path>,
) -> Option<(PathBuf, bool)> {
    let env_val = std::env::var("PIONEERS_HELPER_BIN").ok();
    find_helper_with_env(data_dir, helper_override, env_val.as_deref())
}

/// Resolves the `pioneers` helper binary path (`override` -> `PIONEERS_HELPER_BIN` -> `<data_dir>/bin/pioneers`).
pub fn find_helper(data_dir: &Path, helper_override: Option<&Path>) -> Option<PathBuf> {
    find_helper_with_source(data_dir, helper_override).map(|(p, _)| p)
}

/// The home folder holding the shared prover and Names Wallet's folder: `prover_home` from the
/// config when set (tests), else `$HOME`.
pub fn prover_home(cfg: &NetworkConfig) -> Option<PathBuf> {
    let set = cfg.prover_home.trim();
    if !set.is_empty() {
        return Some(PathBuf::from(set));
    }
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// `<home>/.config/logos-prover/risc0-3.1.0`: the shared folder for this version.
pub fn shared_prover_dir(home: &Path) -> PathBuf {
    home.join(SHARED_PROVER_DIR)
        .join(format!("risc0-{REQUIRED_R0VM_VERSION}"))
}

pub fn shared_r0vm_path(home: &Path) -> PathBuf {
    shared_prover_dir(home).join("r0vm")
}

pub fn names_r0vm_path(home: &Path) -> PathBuf {
    home.join(NAMES_PROVER_DIR).join("r0vm")
}

/// Where `r0vm` may be, in lookup order: the shared folder, Names Wallet's folder, beside the
/// helper, and `<data_dir>/bin` (where Pioneers before 0.7.0 installed it).
pub fn r0vm_candidates(
    home: Option<&Path>,
    data_dir: &Path,
    helper: Option<&Path>,
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(h) = home {
        out.push(shared_r0vm_path(h));
        out.push(names_r0vm_path(h));
    }
    if let Some(h) = helper {
        let canon = h.canonicalize().unwrap_or_else(|_| h.to_path_buf());
        if let Some(dir) = canon.parent() {
            out.push(dir.join("r0vm"));
        }
    }
    out.push(bin_dir(data_dir).join("r0vm"));
    let mut seen: Vec<PathBuf> = Vec::new();
    out.retain(|p| {
        if seen.contains(p) {
            false
        } else {
            seen.push(p.clone());
            true
        }
    });
    out
}

/// True when `p` runs, exits 0 and its `--version` line is `r0vm` [`REQUIRED_R0VM_VERSION`]
/// (`r0vm 3.1.0`, `risc0-r0vm 3.1.0` or `3.1.0`). Any other answer, an error exit or no answer
/// counts as missing ([`r0vm_problem`] says which).
pub fn r0vm_version_ok(p: &Path) -> bool {
    r0vm_problem(p).is_none()
}

/// Why `p` isn't a usable r0vm [`REQUIRED_R0VM_VERSION`], in plain words; None when it is.
pub fn r0vm_problem(p: &Path) -> Option<String> {
    if !is_executable(p) {
        return Some(format!(
            "{} isn't a program this computer can run.",
            p.display()
        ));
    }
    match r0vm_version_cached(p) {
        None => Some(format!(
            "{} didn't answer --version (it stopped with an error or said nothing), so it isn't used.",
            p.display()
        )),
        Some(line) if !is_r0vm_version_line(&line) => Some(format!(
            "{} says \"{}\", not r0vm {REQUIRED_R0VM_VERSION}, so it isn't used.",
            p.display(),
            crate::rpc::preview(&line)
        )),
        Some(_) => None,
    }
}

/// `r0vm 3.1.0`, `risc0-r0vm 3.1.0` or a bare `3.1.0`: the first line of `--version`.
fn is_r0vm_version_line(text: &str) -> bool {
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let words: Vec<&str> = line.split_whitespace().collect();
    let named = match words.as_slice() {
        [_] => true,
        [name, _] => *name == "r0vm" || name.ends_with("-r0vm"),
        _ => false,
    };
    named && parse_semver(line).is_some_and(|v| Some(v) == parse_semver(REQUIRED_R0VM_VERSION))
}

/// Finds `r0vm`: `env_server` (`RISC0_SERVER_PATH`), then the first candidate of
/// [`r0vm_candidates`] that is the right version. Each must pass [`r0vm_version_ok`]: a
/// prover named from outside that fails its `--version` is not ready either (0.7.0).
pub fn find_r0vm_with(
    env_server: Option<&std::ffi::OsStr>,
    home: Option<&Path>,
    data_dir: &Path,
    helper: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(env_p) = env_server {
        let p = PathBuf::from(env_p);
        if !p.as_os_str().is_empty() && r0vm_version_ok(&p) {
            return Some(p);
        }
    }
    r0vm_candidates(home, data_dir, helper)
        .into_iter()
        .find(|p| r0vm_version_ok(p))
}

/// Why no r0vm was found although one is there (named by `RISC0_SERVER_PATH` or in one of
/// [`r0vm_candidates`]) but fails [`r0vm_version_ok`]; None when there is none at all.
pub fn r0vm_rejected_with(
    env_server: Option<&std::ffi::OsStr>,
    home: Option<&Path>,
    data_dir: &Path,
    helper: Option<&Path>,
) -> Option<String> {
    let named = env_server
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    named
        .into_iter()
        .chain(r0vm_candidates(home, data_dir, helper))
        .filter(|p| p.exists())
        .find_map(|p| r0vm_problem(&p))
}

/// Whether RISC Zero's `r0vm` prover is available, and where (see [`find_r0vm_with`]).
pub fn find_r0vm(data_dir: &Path, cfg: &NetworkConfig, helper: Option<&Path>) -> Option<PathBuf> {
    let env_server = std::env::var_os("RISC0_SERVER_PATH");
    find_r0vm_with(
        env_server.as_deref(),
        prover_home(cfg).as_deref(),
        data_dir,
        helper,
    )
}

/// How "Install proving tools" put the shared `r0vm` in place (see [`adopt_shared_r0vm`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedProver {
    /// The shared folder already had the right version.
    Kept,
    /// The shared entry is now a link to this existing good link's target (a guard wrapper, say).
    Linked(PathBuf),
    /// The shared entry is now a copy of this existing good file (for example Names Wallet's).
    Copied(PathBuf),
    /// Nothing usable on this computer: download RISC Zero's archive into the shared folder.
    NeedsDownload,
}

fn unique_temp(dir: &Path, what: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    dir.join(format!(
        ".{what}.{}.{nanos}.{}.part",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}

fn is_r0vm_real(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()) == Some("r0vm.real")
}

/// Fills the shared folder from what this computer already has, without downloading: keeps a
/// good shared `r0vm`; else links to the target of an existing good link (checked first, so on
/// a machine with a guard wrapper the shared entry points at it; never at `r0vm.real`); else copies
/// an existing good file. Returns [`SharedProver::NeedsDownload`] when there is nothing to use.
/// Never replaces or writes through a link already at the shared path.
pub fn adopt_shared_r0vm(
    home: &Path,
    data_dir: &Path,
    helper: Option<&Path>,
) -> Result<SharedProver, String> {
    let shared = shared_r0vm_path(home);
    if let Ok(meta) = std::fs::symlink_metadata(&shared) {
        if r0vm_version_ok(&shared) {
            return Ok(SharedProver::Kept);
        }
        if meta.file_type().is_symlink() {
            return Err(format!(
                "{} is a link that doesn't lead to r0vm {REQUIRED_R0VM_VERSION}, so it was left as it is. Fix or remove that link, then press Install proving tools again.",
                shared.display()
            ));
        }
    }
    let others: Vec<PathBuf> = r0vm_candidates(Some(home), data_dir, helper)
        .into_iter()
        .filter(|p| *p != shared && r0vm_version_ok(p))
        .collect();
    let dir = shared_prover_dir(home);

    // Links first: where every r0vm is a link to a guard wrapper, the shared entry links there too.
    for cand in &others {
        let Ok(meta) = std::fs::symlink_metadata(cand) else {
            continue;
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        let Ok(raw) = std::fs::read_link(cand) else {
            continue;
        };
        let target = if raw.is_absolute() {
            raw
        } else {
            cand.parent().map(|d| d.join(&raw)).unwrap_or(raw)
        };
        let resolved = cand.canonicalize().unwrap_or_else(|_| target.clone());
        if is_r0vm_real(&target) || is_r0vm_real(&resolved) {
            continue;
        }
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        let part = unique_temp(&dir, "r0vm-link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &part)
            .map_err(|e| format!("Could not link the shared prover: {e}"))?;
        #[cfg(not(unix))]
        return Err("The shared prover needs a Mac or Linux.".to_owned());
        if !r0vm_version_ok(&part) {
            let _ = std::fs::remove_file(&part);
            continue;
        }
        std::fs::rename(&part, &shared).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            format!("Could not put the shared prover in place: {e}")
        })?;
        return Ok(SharedProver::Linked(target));
    }

    for cand in &others {
        let Ok(meta) = std::fs::symlink_metadata(cand) else {
            continue;
        };
        if !meta.file_type().is_file() || is_r0vm_real(cand) {
            continue;
        }
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        let part = unique_temp(&dir, "r0vm-copy");
        let copied = std::fs::read(cand)
            .and_then(|bytes| write_executable_new(&part, &bytes))
            .map_err(|e| format!("Could not copy {}: {e}", cand.display()));
        if let Err(e) = copied {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        if !r0vm_version_ok(&part) {
            let _ = std::fs::remove_file(&part);
            continue;
        }
        std::fs::rename(&part, &shared).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            format!("Could not put the shared prover in place: {e}")
        })?;
        return Ok(SharedProver::Copied(cand.clone()));
    }
    Ok(SharedProver::NeedsDownload)
}

/// Writes `bytes` to a new file at `path` (fails if it exists) with mode 755. A fresh file carries
/// no extended attributes, so no macOS quarantine flag comes along from the package.
fn write_executable_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o755);
    }
    let mut f = opts.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(target_os = "macos")]
    {
        // Belt and braces: a quarantined helper would be stopped by Gatekeeper.
        let _ = Command::new("/usr/bin/xattr")
            .args(["-d", "com.apple.quarantine"])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Puts the helper shipped in the app package (`from`, checked against `sha256`) at
/// `<data_dir>/bin/pioneers`: a new file, checked (`--version` at least
/// [`PER_COPY_HELPER_VERSION`]), then renamed over the old one, which is kept as
/// `pioneers.<old version>-bak`. Keeps the installed helper when it is the same file or a newer
/// version, and never replaces a link (a dev setup).
pub fn install_bundled_helper(data_dir: &Path, from: &Path, sha256: &str) -> Result<Value, String> {
    let want = sha256.trim().to_ascii_lowercase();
    if !is_valid_sha256(&want) {
        return Err("The helper's expected SHA-256 isn't 64 hex digits.".to_owned());
    }
    if from.file_name().and_then(|n| n.to_str()) != Some(BUNDLED_HELPER_FILE) || !from.is_file() {
        return Err(NO_BUNDLED_HELPER.to_owned());
    }
    let bytes =
        std::fs::read(from).map_err(|e| format!("Could not read {}: {e}", from.display()))?;
    if sha256_hex(&bytes) != want {
        return Err(BUNDLED_HELPER_MISMATCH.to_owned());
    }
    let bin = bin_dir(data_dir);
    std::fs::create_dir_all(&bin)
        .map_err(|e| format!("Could not create {}: {e}", bin.display()))?;
    let dest = bin.join(BUNDLED_HELPER_FILE);
    let dest_meta = std::fs::symlink_metadata(&dest).ok();
    if dest_meta
        .as_ref()
        .is_some_and(|m| m.file_type().is_symlink())
    {
        return Ok(
            json!({ "installed": false, "kept": dest.display().to_string(), "why": "link" }),
        );
    }
    if dest_meta.as_ref().is_some_and(std::fs::Metadata::is_file)
        && std::fs::read(&dest).is_ok_and(|old| sha256_hex(&old) == want)
        && is_executable(&dest)
    {
        return Ok(json!({
            "installed": false,
            "kept": dest.display().to_string(),
            "why": "same",
            "version": helper_version_cached(&dest)
        }));
    }
    let part = unique_temp(&bin, "pioneers");
    if let Err(e) = write_executable_new(&part, &bytes) {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Could not write the helper: {e}"));
    }
    let new_line = helper_version(&part);
    let Some(new_ver) = new_line
        .as_deref()
        .filter(|v| is_version_at_least(v, PER_COPY_HELPER_VERSION))
    else {
        let _ = std::fs::remove_file(&part);
        return Err(format!(
            "The helper inside this package says \"{}\", not {PER_COPY_HELPER_VERSION} or newer, so nothing was installed. Install the Logos Pioneers package again.",
            new_line.as_deref().unwrap_or("nothing")
        ));
    };
    let old_line = if is_executable(&dest) {
        helper_version(&dest)
    } else {
        None
    };
    if let (Some(old), Some(new)) = (
        old_line.as_deref().and_then(parse_semver),
        parse_semver(new_ver),
    ) {
        if old > new {
            let _ = std::fs::remove_file(&part);
            return Ok(json!({
                "installed": false,
                "kept": dest.display().to_string(),
                "why": "newer",
                "version": old_line
            }));
        }
    }
    if dest_meta.as_ref().is_some_and(std::fs::Metadata::is_file) {
        let tag = old_line
            .as_deref()
            .and_then(parse_semver)
            .map_or_else(|| "old".to_owned(), |(a, b, c)| format!("{a}.{b}.{c}"));
        let bak = bin.join(format!("{BUNDLED_HELPER_FILE}.{tag}-bak"));
        if !bak.exists() {
            let _ = std::fs::copy(&dest, &bak);
        }
    }
    std::fs::rename(&part, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("Could not put the helper in place: {e}")
    })?;
    Ok(json!({
        "installed": true,
        "path": dest.display().to_string(),
        "version": new_ver,
        "previous": old_line
    }))
}

/// `r0vm --version`, asked once per binary (path + modified time / inode / length): `status`
/// runs every few seconds and checks several places.
fn r0vm_version_cached(p: &Path) -> Option<String> {
    type Stamp = (Option<SystemTime>, u64, u64);
    type Cache = HashMap<PathBuf, (Stamp, Option<String>)>;
    static SEEN: OnceLock<Mutex<Cache>> = OnceLock::new();
    let stamp = file_stamp(p);
    let mut seen = SEEN
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some((at, version)) = seen.get(p) {
        if *at == stamp {
            return version.clone();
        }
    }
    let version = r0vm_version(p);
    seen.insert(p.to_path_buf(), (stamp, version.clone()));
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

fn file_stamp(p: &Path) -> (Option<SystemTime>, u64, u64) {
    let Ok(meta) = std::fs::metadata(p) else {
        return (None, 0, 0);
    };
    let modified = meta.modified().ok();
    let len = meta.len();
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    #[cfg(not(unix))]
    let ino = 0;
    (modified, len, ino)
}

/// `pioneers --version`, asked once per binary (path + modified time / inode / length).
fn helper_version_cached(p: &Path) -> Option<String> {
    type Stamp = (Option<SystemTime>, u64, u64);
    type Cache = HashMap<PathBuf, (Stamp, Option<String>)>;
    static SEEN: OnceLock<Mutex<Cache>> = OnceLock::new();
    let stamp = file_stamp(p);
    let mut seen = SEEN
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some((at, version)) = seen.get(p) {
        if *at == stamp {
            return version.clone();
        }
    }
    let version = helper_version(p);
    seen.insert(p.to_path_buf(), (stamp, version.clone()));
    version
}

fn helper_version(p: &Path) -> Option<String> {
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

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let token = raw.split_whitespace().last()?.trim();
    let trimmed = token.strip_prefix('v').unwrap_or(token);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_version_at_least(got: &str, min: &str) -> bool {
    matches!(
        (parse_semver(got), parse_semver(min)),
        (Some(g), Some(m)) if g >= m
    )
}

/// True when the bundled `<data_dir>/bin/pioneers` helper exists but fails `--version`,
/// prints nothing, or reports a version older than `MIN_HELPER_VERSION`.
/// Explicit `helper_override` and `PIONEERS_HELPER_BIN` dev/test paths are never outdated.
pub fn is_helper_outdated(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    match find_helper_with_source(data_dir, helper_override) {
        Some((_, true)) | None => false,
        Some((path, false)) => !helper_version_cached(&path)
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, MIN_HELPER_VERSION)),
    }
}

/// True when the helper can work with mint v2 collections (see [`PER_COPY_HELPER_VERSION`]).
/// Explicit `helper_override` and `PIONEERS_HELPER_BIN` dev/test paths always can.
pub fn helper_supports_per_copy(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    match find_helper_with_source(data_dir, helper_override) {
        None => false,
        Some((_, true)) => true,
        Some((path, false)) => helper_version_cached(&path)
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, PER_COPY_HELPER_VERSION)),
    }
}

/// True when the helper can store run records and open holdings ([`FINISHER_HELPER_VERSION`]).
/// Explicit `helper_override` and `PIONEERS_HELPER_BIN` dev/test paths always can.
pub fn helper_supports_finisher(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    match find_helper_with_source(data_dir, helper_override) {
        None => false,
        Some((_, true)) => true,
        Some((path, false)) => helper_version_cached(&path)
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, FINISHER_HELPER_VERSION)),
    }
}

/// True when the helper sends a game claim with pinned fees ([`PINNED_HELPER_VERSION`], which
/// also stores run records and opens holdings). Explicit `helper_override` and
/// `PIONEERS_HELPER_BIN` dev/test paths always can.
pub fn helper_supports_pinned_claims(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    match find_helper_with_source(data_dir, helper_override) {
        None => false,
        Some((_, true)) => true,
        Some((path, false)) => helper_version_cached(&path)
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, PINNED_HELPER_VERSION)),
    }
}

/// True when the helper claims copies made from prompts ([`PROMPT_HELPER_VERSION`]).
/// Explicit `helper_override` and `PIONEERS_HELPER_BIN` dev/test paths always can.
pub fn helper_supports_prompts(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    match find_helper_with_source(data_dir, helper_override) {
        None => false,
        Some((_, true)) => true,
        Some((path, false)) => helper_version_cached(&path)
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, PROMPT_HELPER_VERSION)),
    }
}

/// True when the helper claims from random collections ([`DRAW_HELPER_VERSION`]).
/// Explicit `helper_override` and `PIONEERS_HELPER_BIN` dev/test paths always can.
pub fn helper_supports_draws(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    match find_helper_with_source(data_dir, helper_override) {
        None => false,
        Some((_, true)) => true,
        Some((path, false)) => helper_version_cached(&path)
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, DRAW_HELPER_VERSION)),
    }
}

/// True when the helper sends an NFT to another account ([`SEND_HELPER_VERSION`]).
/// Explicit `helper_override` and `PIONEERS_HELPER_BIN` dev/test paths always can.
pub fn helper_supports_send(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    match find_helper_with_source(data_dir, helper_override) {
        None => false,
        Some((_, true)) => true,
        Some((path, false)) => helper_version_cached(&path)
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, SEND_HELPER_VERSION)),
    }
}

/// True when the helper makes off-chain proofs for other apps ([`OFFCHAIN_HELPER_VERSION`]).
/// Explicit `helper_override` and `PIONEERS_HELPER_BIN` dev/test paths always can.
pub fn helper_supports_offchain(data_dir: &Path, helper_override: Option<&Path>) -> bool {
    match find_helper_with_source(data_dir, helper_override) {
        None => false,
        Some((_, true)) => true,
        Some((path, false)) => helper_version_cached(&path)
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, OFFCHAIN_HELPER_VERSION)),
    }
}

pub fn has_prover(data_dir: &Path, cfg: &NetworkConfig, helper_override: Option<&Path>) -> bool {
    if is_helper_outdated(data_dir, helper_override) {
        return false;
    }
    if std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1") {
        return find_helper(data_dir, helper_override).is_some();
    }
    let helper = find_helper(data_dir, helper_override);
    helper.is_some() && find_r0vm(data_dir, cfg, helper.as_deref()).is_some()
}

pub fn inspect_prover(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
) -> ProverInfo {
    let env_val = std::env::var("PIONEERS_HELPER_BIN").ok();
    inspect_prover_with_env(data_dir, cfg, helper_override, env_val.as_deref())
}

pub fn inspect_prover_with_env(
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper_override: Option<&Path>,
    env_helper_bin: Option<&str>,
) -> ProverInfo {
    let dev_mode = std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1");
    let found_helper = find_helper_with_env(data_dir, helper_override, env_helper_bin);
    let helper = found_helper.as_ref().map(|(p, _)| p.clone());
    let helper_is_override = found_helper.as_ref().is_some_and(|(_, ov)| *ov);
    let r0vm = find_r0vm(data_dir, cfg, helper.as_deref());
    let helper_installed = helper.is_some();
    let r0vm_installed = r0vm.is_some();
    // The helper ships inside the package (0.7.0): only the shared prover is downloaded.
    let install_configured = cfg
        .tools
        .for_current_platform()
        .map(PlatformTools::is_prover_ready_to_install)
        .unwrap_or(false);

    let helper_version = if helper_installed && !helper_is_override {
        helper.as_deref().and_then(helper_version_cached)
    } else {
        None
    };
    let helper_outdated = helper_installed
        && !helper_is_override
        && !helper_version
            .as_deref()
            .is_some_and(|v| is_version_at_least(v, MIN_HELPER_VERSION));

    let r0vm_version = r0vm.as_deref().and_then(r0vm_version_cached);

    let ready = helper_installed && !helper_outdated && (dev_mode || r0vm_installed);
    let message = if helper_outdated {
        HELPER_OUTDATED_MESSAGE.to_owned()
    } else if ready {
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
        "The Logos Pioneers helper isn't in place yet. Press Install proving tools.".to_owned()
    } else if let Some(why) = r0vm_rejected_with(
        std::env::var_os("RISC0_SERVER_PATH").as_deref(),
        prover_home(cfg).as_deref(),
        data_dir,
        helper.as_deref(),
    ) {
        format!(
            "RISC Zero's prover (r0vm {REQUIRED_R0VM_VERSION}) isn't ready: {why} Press Install proving tools."
        )
    } else {
        format!(
            "RISC Zero's prover (r0vm {REQUIRED_R0VM_VERSION}) isn't installed yet, so private claiming and proving can't run. It's shared with Names Wallet, so it's installed once."
        )
    };

    ProverInfo {
        ready,
        dev_mode,
        helper_installed,
        helper_outdated,
        r0vm_installed,
        install_configured,
        helper_path: helper.map(|p| p.display().to_string()),
        helper_version,
        r0vm_path: r0vm.map(|p| p.display().to_string()),
        r0vm_version,
        message,
    }
}
