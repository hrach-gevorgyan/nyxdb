//! The key-value store under everything: SQLite, behind the few calls the
//! rest of the server needs. Named trees of bytes → bytes, one table each.
//!
//! Every write is on disk when the call returns (WAL, `synchronous=FULL`).

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::fmt::Write as _;
use std::ops::{Bound, RangeBounds};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

/// Server-wide values (the server id, the id counter).
const ROOT: &str = "nyxdb::root";
const NEXT_ID: &[u8] = b"next_id";
/// Ids are reserved on disk this many at a time; a restart skips the rest
/// of the last block, so an id is never handed out twice.
const ID_BLOCK: u64 = 100_000;
/// A write-ahead log bigger than this is folded into the file by `tidy`.
const TIDY_BYTES: u64 = 1024 * 1024;
/// Rows read at a time by an iterator.
const PAGE: usize = 1024;

#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl Error {
    pub fn other(e: impl fmt::Display) -> Self {
        Error(e.to_string())
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
pub type Pair = (Vec<u8>, Vec<u8>);

struct Inner {
    file: PathBuf,
    cache_bytes: usize,
    writer: Mutex<Connection>,
    /// Idle read connections; each read borrows one, so reads run side by
    /// side and never wait for the writer.
    readers: Mutex<Vec<Connection>>,
    /// Trees that exist. A write to one that doesn't is refused, so a
    /// request still running when its database is deleted can't bring it back.
    trees: RwLock<BTreeSet<String>>,
    ids: Mutex<(u64, u64)>,
    temporary: bool,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if self.temporary {
            self.readers.get_mut().unwrap_or_else(|p| p.into_inner()).clear();
            if let Ok(memory) = Connection::open_in_memory() {
                drop(std::mem::replace(self.writer.get_mut().unwrap_or_else(|p| p.into_inner()), memory));
            }
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

#[derive(Clone)]
pub struct Store(Arc<Inner>);

/// A table name in SQL: database names may hold `/ ( ) + $ -`, never `"`.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn connect(file: &Path, cache_bytes: usize) -> Result<Connection> {
    let db = Connection::open(file)?;
    db.busy_timeout(std::time::Duration::from_secs(30))?;
    db.set_prepared_statement_cache_capacity(128);
    // Before the first table: documents are about 1 KB, and a page must fit
    // several for a row to stay whole on it.
    db.execute_batch(&format!("PRAGMA page_size=8192; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA journal_size_limit=1048576; PRAGMA cache_size=-{};", cache_bytes / 1024))?;
    Ok(db)
}

impl Store {
    pub fn open(file: &Path, cache_bytes: usize) -> Result<Store> {
        Self::create(file.to_path_buf(), cache_bytes, false)
    }

    /// In a temporary file, for unit tests.
    pub fn temporary() -> Store {
        let file = std::env::temp_dir().join(format!("nyxdb-kv-{}.sqlite", uuid::Uuid::new_v4()));
        Self::create(file, 1 << 20, true).expect("temporary store")
    }

    fn create(file: PathBuf, cache_bytes: usize, temporary: bool) -> Result<Store> {
        let db = connect(&file, cache_bytes)?;
        let state: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if state != "ok" {
            return Err(Error(state));
        }
        // Fold in what a hard kill left in the log.
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        db.execute_batch(&create_table(ROOT))?;
        let trees = db
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name <> ?1")?
            .query_map([ROOT], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let store = Store(Arc::new(Inner {
            file,
            cache_bytes,
            writer: Mutex::new(db),
            readers: Mutex::new(Vec::new()),
            trees: RwLock::new(trees),
            ids: Mutex::new((0, 0)),
            temporary,
        }));
        let next = store.get(NEXT_ID)?.and_then(|v| v.as_slice().try_into().ok()).map_or(0, u64::from_be_bytes);
        *lock(&store.0.ids) = (next, next);
        Ok(store)
    }

    fn read<T>(&self, body: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let idle = lock(&self.0.readers).pop();
        let db = match idle {
            Some(db) => db,
            // SQLite's cache is per connection, so readers get a small one.
            None => connect(&self.0.file, (self.0.cache_bytes / 2).max(1 << 20))?,
        };
        let out = body(&db);
        let mut idle = lock(&self.0.readers);
        if idle.len() < 8 {
            idle.push(db);
        }
        Ok(out?)
    }

    /// A new, ever-increasing id, never repeated across restarts.
    pub fn generate_id(&self) -> Result<u64> {
        let mut ids = lock(&self.0.ids);
        if ids.0 == ids.1 {
            let end = ids.1 + ID_BLOCK;
            self.insert(NEXT_ID, &end.to_be_bytes())?;
            ids.1 = end;
        }
        ids.0 += 1;
        Ok(ids.0 - 1)
    }

    /// Makes every later id greater than `last` (imported data).
    pub fn raise_ids_above(&self, last: u64) -> Result<()> {
        let mut ids = lock(&self.0.ids);
        let next = ids.1.max(last + 1);
        self.insert(NEXT_ID, &next.to_be_bytes())?;
        *ids = (next, next);
        Ok(())
    }

    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        self.read(|db| get(db, &select(&quoted(ROOT)), key))
    }

    pub fn insert(&self, key: &[u8], value: &[u8]) -> Result<()> {
        self.write(|txn| Table { db: &txn.0, name: quoted(ROOT) }.insert(key, value))
    }

    pub fn tree_names(&self) -> Vec<String> {
        self.0.trees.read().unwrap_or_else(std::sync::PoisonError::into_inner).iter().cloned().collect()
    }

    pub fn has_tree(&self, name: &str) -> bool {
        self.0.trees.read().unwrap_or_else(std::sync::PoisonError::into_inner).contains(name)
    }

    /// Opens a tree, creating it if need be. Cheap when it exists: a
    /// database is opened on every request.
    pub fn open_tree(&self, name: impl Into<String>) -> Result<Tree> {
        let name = name.into();
        if !self.has_tree(&name) {
            self.write(|txn| Ok(txn.0.execute_batch(&create_table(&name))?))?;
            self.0.trees.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(name.clone());
        }
        Ok(Tree { store: self.clone(), table: quoted(&name).into(), select: select(&quoted(&name)).into(), name: name.into() })
    }

    pub fn drop_tree(&self, name: impl AsRef<str>) -> Result<()> {
        let name = name.as_ref();
        self.write(|txn| {
            self.0.trees.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(name);
            Ok(txn.0.execute_batch(&format!("DROP TABLE IF EXISTS {}", quoted(name)))?)
        })
    }

    /// Shrinks the write-ahead log, up to 8 MB after a busy spell. Call now
    /// and then: doing it while writing would slow every write.
    pub fn tidy(&self) -> Result<()> {
        let log = PathBuf::from(format!("{}-wal", self.0.file.display()));
        if std::fs::metadata(log).is_ok_and(|m| m.len() > TIDY_BYTES) {
            lock(&self.0.writer).query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        }
        Ok(())
    }

    /// One atomic write across any trees, on disk when it returns. Nothing
    /// is written on `Err`.
    pub fn write<T>(&self, body: impl FnOnce(&Txn) -> Result<T>) -> Result<T> {
        let mut db = lock(&self.0.writer);
        let txn = Txn(db.transaction_with_behavior(TransactionBehavior::Immediate)?, self);
        let out = body(&txn)?;
        txn.0.commit()?;
        Ok(out)
    }
}

fn create_table(name: &str) -> String {
    format!("CREATE TABLE IF NOT EXISTS {} (k BLOB NOT NULL PRIMARY KEY, v BLOB NOT NULL) WITHOUT ROWID", quoted(name))
}

fn select(table: &str) -> String {
    format!("SELECT v FROM {table} WHERE k = ?1")
}

fn get(db: &Connection, select: &str, key: &[u8]) -> rusqlite::Result<Option<Vec<u8>>> {
    db.prepare_cached(select)?.query_row([key], |r| r.get(0)).optional()
}

pub struct Txn<'s>(Transaction<'s>, &'s Store);

impl Txn<'_> {
    pub fn table(&self, tree: &Tree) -> Result<Table<'_>> {
        if !self.1.has_tree(&tree.name) {
            return Err(Error(format!("{} no longer exists", tree.name)));
        }
        Ok(Table { db: &self.0, name: tree.table.to_string() })
    }
}

pub struct Table<'t> {
    db: &'t Connection,
    name: String,
}

impl Table<'_> {
    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        Ok(get(self.db, &select(&self.name), key)?)
    }

    pub fn insert(&self, key: &[u8], value: &[u8]) -> Result<()> {
        self.db.prepare_cached(&format!("INSERT INTO {} VALUES (?1, ?2) ON CONFLICT (k) DO UPDATE SET v = ?2", self.name))?.execute(params![key, value])?;
        Ok(())
    }

    /// Whether the key was there.
    pub fn remove(&self, key: &[u8]) -> Result<bool> {
        Ok(self.db.prepare_cached(&format!("DELETE FROM {} WHERE k = ?1", self.name))?.execute([key])? > 0)
    }
}

#[derive(Clone)]
pub struct Tree {
    store: Store,
    name: Arc<str>,
    table: Arc<str>,
    select: Arc<str>,
}

impl Tree {
    /// A read that finds its tree dropped meanwhile reads it as empty.
    fn read<T: Default>(&self, body: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        match self.store.read(body) {
            Err(_) if !self.store.has_tree(&self.name) => Ok(T::default()),
            other => other,
        }
    }

    pub fn get(&self, key: impl AsRef<[u8]>) -> Result<Option<Vec<u8>>> {
        self.read(|db| get(db, &self.select, key.as_ref()))
    }

    pub fn contains_key(&self, key: impl AsRef<[u8]>) -> Result<bool> {
        self.read(|db| db.prepare_cached(&format!("SELECT 1 FROM {} WHERE k = ?1", self.table))?.exists([key.as_ref()]))
    }

    pub fn len(&self) -> Result<usize> {
        self.read(|db| db.prepare_cached(&format!("SELECT count(*) FROM {}", self.table))?.query_row([], |r| r.get::<_, i64>(0))).map(|n| usize::try_from(n).unwrap_or(0))
    }

    pub fn is_empty(&self) -> Result<bool> {
        self.read(|db| db.prepare_cached(&format!("SELECT 1 FROM {} LIMIT 1", self.table))?.exists([])).map(|found| !found)
    }

    pub fn insert(&self, key: impl AsRef<[u8]>, value: impl AsRef<[u8]>) -> Result<()> {
        self.store.write(|txn| txn.table(self)?.insert(key.as_ref(), value.as_ref()))
    }

    /// Whether the key was there.
    pub fn remove(&self, key: impl AsRef<[u8]>) -> Result<bool> {
        self.store.write(|txn| txn.table(self)?.remove(key.as_ref()))
    }

    /// Keeps the first value a key gets.
    pub fn insert_if_absent(&self, key: impl AsRef<[u8]>, value: impl AsRef<[u8]>) -> Result<()> {
        if self.contains_key(key.as_ref())? {
            return Ok(());
        }
        self.store.write(|txn| {
            let table = txn.table(self)?;
            match table.get(key.as_ref())? {
                Some(_) => Ok(()),
                None => table.insert(key.as_ref(), value.as_ref()),
            }
        })
    }

    /// Atomic read-change-write; returns what is stored afterwards. `None`
    /// from `change` leaves the key as it was.
    pub fn update(&self, key: impl AsRef<[u8]>, change: impl FnOnce(Option<&[u8]>) -> Option<Vec<u8>>) -> Result<Option<Vec<u8>>> {
        self.store.write(|txn| {
            let table = txn.table(self)?;
            let old = table.get(key.as_ref())?;
            let Some(new) = change(old.as_deref()) else { return Ok(old) };
            table.insert(key.as_ref(), &new)?;
            Ok(Some(new))
        })
    }

    pub fn clear(&self) -> Result<()> {
        self.store.write(|txn| {
            let table = txn.table(self)?;
            table.db.execute(&format!("DELETE FROM {}", table.name), [])?;
            Ok(())
        })
    }

    // Not an `IntoIterator` for `&Tree`: iterating reads pages from the
    // database and can fail, which `for x in &tree` would hide.
    #[allow(clippy::iter_without_into_iter)]
    pub fn iter(&self) -> Iter {
        self.range::<&[u8]>(..)
    }

    /// In key order, from either end, read a page at a time.
    pub fn range<K: AsRef<[u8]>>(&self, range: impl RangeBounds<K>) -> Iter {
        fn owned<K: AsRef<[u8]>>(b: Bound<&K>) -> Bound<Vec<u8>> {
            match b {
                Bound::Included(k) => Bound::Included(k.as_ref().to_vec()),
                Bound::Excluded(k) => Bound::Excluded(k.as_ref().to_vec()),
                Bound::Unbounded => Bound::Unbounded,
            }
        }
        Iter { tree: self.clone(), low: owned(range.start_bound()), high: owned(range.end_bound()), page: VecDeque::new(), backwards: false, done: false }
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = Result<Vec<u8>>> {
        self.iter().map(|entry| entry.map(|(key, _)| key))
    }
}

/// Goes one way: from the front or from the back, whichever is asked first.
pub struct Iter {
    tree: Tree,
    low: Bound<Vec<u8>>,
    high: Bound<Vec<u8>>,
    page: VecDeque<Pair>,
    backwards: bool,
    done: bool,
}

impl Iter {
    fn step(&mut self, backwards: bool) -> Option<Result<Pair>> {
        if self.page.is_empty() && !self.done {
            self.backwards = backwards;
            if let Err(e) = self.fetch() {
                self.done = true;
                return Some(Err(e));
            }
        }
        debug_assert!(self.page.is_empty() || self.backwards == backwards, "an iterator goes one way");
        self.page.pop_front().map(Ok)
    }

    fn fetch(&mut self) -> Result<()> {
        let mut sql = format!("SELECT k, v FROM {} WHERE 1", self.tree.table);
        let mut keys: Vec<&[u8]> = Vec::new();
        for (bound, inside, past) in [(&self.low, ">=", ">"), (&self.high, "<=", "<")] {
            let (op, key) = match bound {
                Bound::Included(k) => (inside, k),
                Bound::Excluded(k) => (past, k),
                Bound::Unbounded => continue,
            };
            let _ = write!(sql, " AND k {op} ?"); // writing to a String can't fail
            keys.push(key);
        }
        let _ = write!(sql, " ORDER BY k {} LIMIT {PAGE}", if self.backwards { "DESC" } else { "ASC" });
        let page: VecDeque<Pair> =
            self.tree.read(|db| db.prepare_cached(&sql)?.query_map(rusqlite::params_from_iter(&keys), |r| Ok((r.get(0)?, r.get(1)?)))?.collect())?;
        self.done = page.len() < PAGE;
        if let Some((last, _)) = page.back() {
            let bound = Bound::Excluded(last.clone());
            if self.backwards { self.high = bound } else { self.low = bound }
        }
        self.page = page;
        Ok(())
    }
}

impl Iterator for Iter {
    type Item = Result<Pair>;
    fn next(&mut self) -> Option<Self::Item> {
        self.step(false)
    }
}

impl DoubleEndedIterator for Iter {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.step(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u32) -> [u8; 4] {
        n.to_be_bytes()
    }

    fn keys_of(iter: impl Iterator<Item = Result<Pair>>) -> Vec<u32> {
        iter.map(|entry| u32::from_be_bytes(entry.unwrap().0.try_into().unwrap())).collect()
    }

    /// Iterators read a page (1,024 rows) at a time: ranges, both
    /// directions and bounds must stay right across page boundaries.
    #[test]
    fn ranges_cross_pages_in_both_directions() {
        let store = Store::temporary();
        let tree = store.open_tree("t").unwrap();
        store
            .write(|txn| {
                let table = txn.table(&tree)?;
                for n in 0..3000 {
                    table.insert(&key(n), b"v")?;
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(tree.len().unwrap(), 3000);
        assert_eq!(keys_of(tree.iter()), (0..3000).collect::<Vec<_>>());
        assert_eq!(keys_of(tree.iter().rev()), (0..3000).rev().collect::<Vec<_>>());
        assert_eq!(keys_of(tree.range(key(1000)..key(2100))), (1000..2100).collect::<Vec<_>>());
        assert_eq!(keys_of(tree.range(key(1000)..=key(2100)).rev()), (1000..=2100).rev().collect::<Vec<_>>());
        assert_eq!(keys_of(tree.range(..key(5))), vec![0, 1, 2, 3, 4]);
        assert_eq!(keys_of(tree.range(key(2998)..)), vec![2998, 2999]);
        assert_eq!(tree.keys().count(), 3000);
    }

    /// `write` is all or nothing: an error inside writes nothing.
    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let store = Store::temporary();
        let tree = store.open_tree("t").unwrap();
        tree.insert(b"kept", b"1").unwrap();
        let failed: Result<()> = store.write(|txn| {
            let table = txn.table(&tree)?;
            table.insert(b"new", b"2")?;
            table.remove(b"kept")?;
            Err(Error::other("stop"))
        });
        assert!(failed.is_err());
        assert_eq!(tree.get(b"kept").unwrap().as_deref(), Some(&b"1"[..]));
        assert!(!tree.contains_key(b"new").unwrap());
    }

    /// Everything written is there after the store is dropped without any
    /// shutdown (as after a hard kill) and opened again, and ids handed out
    /// before are never handed out again.
    #[test]
    fn data_and_ids_survive_a_reopen() {
        let dir = crate::storage::TestDir::new();
        std::fs::create_dir_all(&dir.0).unwrap();
        let file = dir.0.join("kv.sqlite");
        let last_id = {
            let store = Store::open(&file, 1 << 20).unwrap();
            let tree = store.open_tree("docs").unwrap();
            tree.insert(b"a", b"1").unwrap();
            store.insert(b"server", b"id").unwrap();
            let ids: Vec<u64> = (0..5).map(|_| store.generate_id().unwrap()).collect();
            assert!(ids.windows(2).all(|w| w[1] > w[0]));
            *ids.last().unwrap()
        };
        let store = Store::open(&file, 1 << 20).unwrap();
        assert!(store.has_tree("docs"));
        assert_eq!(store.open_tree("docs").unwrap().get(b"a").unwrap().as_deref(), Some(&b"1"[..]));
        assert_eq!(store.get(b"server").unwrap().as_deref(), Some(&b"id"[..]));
        assert!(store.generate_id().unwrap() > last_id, "an id was reused after a reopen");
        store.raise_ids_above(1_000_000).unwrap();
        assert!(store.generate_id().unwrap() > 1_000_000);
        store.drop_tree("docs").unwrap();
        assert!(!store.has_tree("docs"));
    }

    #[test]
    fn update_and_insert_if_absent() {
        let store = Store::temporary();
        let tree = store.open_tree("t").unwrap();
        tree.insert_if_absent(b"k", b"first").unwrap();
        tree.insert_if_absent(b"k", b"second").unwrap();
        assert_eq!(tree.get(b"k").unwrap().as_deref(), Some(&b"first"[..]));
        let after = tree.update(b"n", |old| Some([old.unwrap_or(b"").to_vec(), b"x".to_vec()].concat())).unwrap();
        assert_eq!(after.as_deref(), Some(&b"x"[..]));
        let kept = tree.update(b"n", |_| None).unwrap();
        assert_eq!(kept.as_deref(), Some(&b"x"[..]), "None leaves the value as it was");
        assert!(tree.remove(b"n").unwrap());
        assert!(!tree.remove(b"n").unwrap());
        tree.clear().unwrap();
        assert!(tree.is_empty().unwrap());
    }
}
