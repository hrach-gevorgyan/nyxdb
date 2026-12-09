//! One-time upgrade from v0.1.8 and earlier, which kept everything in sled.
//! Copies it into a new SQLite file beside it, reads both back and compares
//! them, and only then renames the new file into place. Killed at any point
//! before that, the next start begins again from the untouched sled store.

use crate::kv;
use crate::storage::{encode_doc, SERVER_UUID};
use std::path::Path;

/// What sled's store is made of, in the data folder.
fn is_sled_file(name: &str) -> bool {
    matches!(name, "conf" | "db" | "blobs") || name.starts_with("snap.")
}

pub fn present(dir: &Path) -> bool {
    dir.join("conf").is_file()
}

const CHUNK_BYTES: usize = 8 * 1024 * 1024;

/// What the new store holds for an entry of the old one.
fn converted(tree: &str, value: &[u8]) -> Vec<u8> {
    if tree.ends_with("::docs") { encode_doc(value) } else { value.to_vec() }
}

/// Killed while writing a snapshot, sled leaves it behind under a
/// `.generating` name and then refuses to open at all, calling its data
/// corrupt. The snapshot only speeds up opening; everything is in the log.
fn remove_unfinished_snapshots(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("snap.") && name.ends_with(".generating") {
            tracing::warn!("removing {name}, which sled left unfinished");
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn open_sled(dir: &Path) -> Result<sled::Db, String> {
    remove_unfinished_snapshots(dir).map_err(|e| format!("can't use the data folder {dir:?}: {e}"))?;
    // sled may panic on damaged files: report it as one line, not a panic.
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let config = sled::Config::new().path(dir).use_compression(true).cache_capacity(32 * 1024 * 1024);
    let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| config.open()));
    std::panic::set_hook(previous_hook);
    let old = match opened {
        Ok(Ok(old)) => old,
        Ok(Err(e)) => return Err(format!("can't open the store in {dir:?}: {e}")),
        Err(panic) => {
            let why = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(std::string::ToString::to_string));
            return Err(format!("the store in {dir:?} is damaged: {}", why.unwrap_or_else(|| "sled panicked while opening it".into())));
        }
    };
    // sled can recover a damaged file as an empty store.
    if old.is_empty() && old.tree_names().iter().all(|name| name.as_ref() == b"__sled__default") {
        return Err(format!("the store in {dir:?} is damaged: it existed, but no data could be read from it"));
    }
    Ok(old)
}

/// Copies the sled store in `dir` into the new file `to` and checks it.
pub fn import(dir: &Path, to: &Path, cache_bytes: usize) -> Result<(), String> {
    let old = open_sled(dir)?;
    let new = kv::Store::open(to, cache_bytes).map_err(|e| e.to_string())?;
    copy(&old, &new).and_then(|n| verify(&old, &new).map(|()| n)).map_err(|e| format!("upgrading the store in {dir:?} failed: {e}")).map(|n| {
        tracing::info!("upgraded the store to SQLite: {n} entries copied and checked");
    })
}

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn trees(old: &sled::Db) -> Outcome<Vec<(String, sled::Tree)>> {
    old.tree_names()
        .iter()
        .filter(|name| name.as_ref() != b"__sled__default")
        .map(|name| Ok((std::str::from_utf8(name)?.to_string(), old.open_tree(name)?)))
        .collect()
}

fn copy(old: &sled::Db, new: &kv::Store) -> Outcome<usize> {
    let mut copied = 0;
    let mut last_id = old.generate_id()?;
    if let Some(id) = old.get(SERVER_UUID)? {
        new.insert(SERVER_UUID, &id)?;
    }
    for (name, from) in trees(old)? {
        let into = new.open_tree(name.as_str())?;
        let mut entries = from.iter().peekable();
        while entries.peek().is_some() {
            new.write(|txn| {
                let table = txn.table(&into)?;
                let mut bytes = 0;
                for entry in entries.by_ref() {
                    let (key, value) = entry.map_err(kv::Error::other)?;
                    table.insert(key.as_ref(), converted(&name, &value).as_slice())?;
                    copied += 1;
                    bytes += key.len() + value.len();
                    if bytes >= CHUNK_BYTES {
                        break;
                    }
                }
                Ok(())
            })?;
        }
        if name.ends_with("::seq")
            && let Some((seq, _)) = from.last()? {
                last_id = last_id.max(seq.as_ref().try_into().map_or(0, u64::from_be_bytes));
            }
    }
    new.raise_ids_above(last_id)?;
    Ok(copied)
}

fn verify(old: &sled::Db, new: &kv::Store) -> Outcome<()> {
    if old.get(SERVER_UUID)?.map(|v| v.to_vec()) != new.get(SERVER_UUID)? {
        return Err("the server id differs".into());
    }
    for (name, from) in trees(old)? {
        let into = new.open_tree(name.as_str())?;
        let mut copies = into.iter();
        for entry in &from {
            let (key, value) = entry?;
            match copies.next().transpose()? {
                Some((k, v)) if k == key.as_ref() && v == converted(&name, &value) => {}
                _ => return Err(format!("{name} differs after copying").into()),
            }
        }
        if copies.next().is_some() {
            return Err(format!("{name} has extra entries after copying").into());
        }
    }
    Ok(())
}

/// Moves the imported sled store to `sled-backup`, out of the way.
pub fn set_aside(dir: &Path) -> std::io::Result<()> {
    let backup = dir.join("sled-backup");
    std::fs::create_dir_all(&backup)?;
    let mut names: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| is_sled_file(n)).collect();
    // `conf` last: until it is gone, the next start finishes the job.
    names.sort_by_key(|n| n == "conf");
    for name in names {
        std::fs::rename(dir.join(&name), backup.join(&name))?;
    }
    Ok(())
}
