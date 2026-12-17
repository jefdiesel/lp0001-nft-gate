// SPDX-License-Identifier: MIT OR Apache-2.0
//! Persistent state tracking which room entries already have rendered + stored cards.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::card::{write_if_changed, PublishedCard};

pub const STATE_VERSION: u32 = 1;

/// One completed card entry persisted in the state file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCard {
    pub number: u64,
    pub actor: String,
    #[serde(default)]
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lns_name: Option<String>,
    pub name: String,
    pub block: u64,
    pub note: String,
    pub first_line: bool,
    pub cid: String,
    pub png_sha256: String,
}

impl StoredCard {
    #[must_use]
    pub fn to_published(&self) -> PublishedCard {
        PublishedCard {
            number: self.number,
            actor: self.actor.clone(),
            username: self.username.clone(),
            name: self.name.clone(),
            block: self.block,
            note: self.note.clone(),
            cid: self.cid.clone(),
            png: format!("{}/card.png", self.number),
        }
    }
}

/// Top-level JSON state file remembered across scheduled runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardsState {
    pub version: u32,
    pub room_program: String,
    pub cap: u64,
    pub first_line: u64,
    /// Map keyed by entry number (serialized as string keys in JSON, sorted numerically in BTreeMap).
    pub entries: BTreeMap<u64, StoredCard>,
}

impl CardsState {
    #[must_use]
    pub fn empty(room_program: &str, cap: u64, first_line: u64) -> Self {
        Self {
            version: STATE_VERSION,
            room_program: room_program.to_owned(),
            cap,
            first_line,
            entries: BTreeMap::new(),
        }
    }

    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        if !path.exists() {
            return Ok(None);
        }
        let raw =
            fs::read_to_string(path).map_err(|e| format!("read state {}: {e}", path.display()))?;
        let state: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("parse state {}: {e}", path.display()))?;
        Ok(Some(state))
    }

    pub fn save(&self, path: &Path) -> Result<bool, String> {
        let mut json =
            serde_json::to_string_pretty(self).map_err(|e| format!("serialize state: {e}"))?;
        json.push('\n');
        write_if_changed(path, json.as_bytes())
    }

    /// Returns true when entry `number` already has a completed card with a non-empty `cid://`.
    #[must_use]
    pub fn has_completed(&self, number: u64) -> bool {
        self.entries
            .get(&number)
            .is_some_and(|e| !e.cid.trim().is_empty())
    }

    /// Returns entry numbers in `1..=total` that do not yet have a completed card.
    #[must_use]
    pub fn missing_entries(&self, total: u64) -> Vec<u64> {
        (1..=total).filter(|n| !self.has_completed(*n)).collect()
    }

    /// Returns all completed cards in ascending order (`#1`, `#2`, ..., newest last).
    #[must_use]
    pub fn published_cards(&self) -> Vec<PublishedCard> {
        self.entries
            .values()
            .map(StoredCard::to_published)
            .collect()
    }
}
