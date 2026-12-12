/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! One lock per file, shared by uploads, commits and the sweep. The server
//! is a single process (D34), so they are in-process mutexes. Several are
//! always taken in hash order, so two holders can't wait on each other.

use crate::write::Hash;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use tokio::sync::OwnedMutexGuard;

type Table = HashMap<Hash, Weak<tokio::sync::Mutex<()>>>;

static LOCKS: LazyLock<Mutex<Table>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub struct Guards {
    _held: Vec<OwnedMutexGuard<()>>,
}

fn entry(h: Hash) -> Arc<tokio::sync::Mutex<()>> {
    let mut table = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = table.get(&h).and_then(Weak::upgrade) {
        return m;
    }
    table.retain(|_, w| w.strong_count() > 0);
    let m = Arc::new(tokio::sync::Mutex::new(()));
    table.insert(h, Arc::downgrade(&m));
    m
}

pub async fn lock(hashes: BTreeSet<Hash>) -> Guards {
    let mut out = Vec::with_capacity(hashes.len());
    for h in hashes {
        out.push(entry(h).lock_owned().await);
    }
    Guards { _held: out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn a_held_hash_makes_others_wait() {
        let held = lock(["a".to_string()].into()).await;
        let waiting = tokio::spawn(async { lock(["a".to_string(), "b".to_string()].into()).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished());
        let other = tokio::time::timeout(Duration::from_millis(200), lock(["c".to_string()].into())).await;
        assert!(other.is_ok(), "an unrelated file isn't held up");
        drop(held);
        tokio::time::timeout(Duration::from_secs(1), waiting).await.unwrap().unwrap();
    }
}
