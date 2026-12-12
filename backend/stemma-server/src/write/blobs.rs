/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Per-file locks held while a transaction that adds or removes file
//! references commits (2c, 3c). The server is a single process (D34), so
//! they are in-process mutexes, taken in hash order so two commits can't
//! wait on each other.
//!
//! The file store itself is phase 3. Until it exists every hash counts as
//! uploaded, and removed files are left for the store's sweep.

use super::Hash;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex};
use tokio::sync::OwnedMutexGuard;

static LOCKS: LazyLock<Mutex<HashMap<Hash, Arc<tokio::sync::Mutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub struct Guards {
    _held: Vec<OwnedMutexGuard<()>>,
}

pub async fn lock(hashes: BTreeSet<Hash>) -> Guards {
    let mut out = Vec::with_capacity(hashes.len());
    for h in hashes {
        let m = {
            let mut table = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
            table.entry(h).or_default().clone()
        };
        out.push(m.lock_owned().await);
    }
    Guards { _held: out }
}

pub fn exists(_hash: &str) -> bool {
    true
}