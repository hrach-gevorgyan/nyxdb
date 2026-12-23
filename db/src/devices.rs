//! A login per device, and requests signed with it.
//!
//! Basic auth sends the password with every request, readable to anyone on
//! the same Wi-Fi, and one password shared by all can't be taken back from
//! one lost phone. A device login is a secret key that is never sent: each
//! request carries an HMAC-SHA256 over what it asks for, the time, a nonce
//! and its body, so it can't be changed, redirected or sent a second time.
//!
//! ```text
//! Authorization: NyxDB-HMAC id=<device>,ts=<ms>,nonce=<16+ chars>,body=<hex sha256>,sig=<base64>
//! sig = HMAC-SHA256(key, "NyxDB-HMAC\n<METHOD>\n<path and query as sent>\n<ts>\n<nonce>\n<body>")
//! ```
//!
//! What this doesn't do: hide what is sent, or prove the answers. Documents
//! a client encrypts itself, as Offlog does, need neither.

use crate::kv::{Store, Tree};
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEME: &str = "NyxDB-HMAC ";
/// How far a device's clock may be off. One further off gets this server's
/// time in the 401 and signs again with it.
const WINDOW_MS: u64 = 5 * 60 * 1000;
/// `last_seen` is written to disk at most this often.
const SEEN_EVERY_MS: u64 = 5 * 60 * 1000;

#[derive(Clone, Serialize, Deserialize)]
struct Device {
    name: String,
    key: Vec<u8>,
    created_at: u64,
    last_seen: Option<u64>,
}

/// A device without its key.
#[derive(Serialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    /// Milliseconds since 1970, like `last_seen`.
    pub created_at: u64,
    pub last_seen: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Malformed, no such device, or a wrong signature: not told apart.
    Wrong,
    /// Signed right, but by a clock too far off.
    Clock,
    /// Signed right, but already used.
    Replayed,
}

/// A request signed by a device.
#[derive(PartialEq, Eq)]
pub struct Signed {
    pub device: String,
    /// Hex SHA-256 the body must have.
    pub body: String,
    key: Vec<u8>,
}

pub struct Devices {
    tree: Tree,
    all: RwLock<HashMap<String, Device>>,
    /// Nonces used within the window, with their request's time.
    used: Mutex<HashMap<String, u64>>,
    /// Nonces from before this start are forgotten, so nothing signed before
    /// it is accepted.
    since: Mutex<u64>,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(bytes).iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}

fn mac(key: &[u8], method: &str, target: &str, ts: &str, nonce: &str, body: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(format!("NyxDB-HMAC\n{method}\n{target}\n{ts}\n{nonce}\n{body}").as_bytes());
    mac
}

impl std::fmt::Debug for Signed {
    /// Without the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signed").field("device", &self.device).finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Devices {
    pub fn load(root: &Store) -> Result<Self, String> {
        let tree = root.open_tree("nyxdb::devices").map_err(|e| e.to_string())?;
        let mut all = HashMap::new();
        for entry in tree.iter() {
            let (id, bytes) = entry.map_err(|e| e.to_string())?;
            let id = String::from_utf8(id).map_err(|e| e.to_string())?;
            let device = serde_json::from_slice(&bytes).map_err(|e| format!("device {id}: {e}"))?;
            all.insert(id, device);
        }
        Ok(Self { tree, all: RwLock::new(all), used: Mutex::default(), since: Mutex::new(now_ms()) })
    }

    fn save(&self, id: &str, device: &Device) -> Result<(), String> {
        let bytes = serde_json::to_vec(device).map_err(|e| e.to_string())?;
        self.tree.insert(id, bytes).map_err(|e| e.to_string())
    }

    /// Adds a device, or gives one that is there a new key. Returns the key.
    pub fn add(&self, id: &str, name: &str) -> Result<String, String> {
        // Two v4 uuids: 244 random bits from the OS.
        let mut seed = Sha256::new();
        seed.update(uuid::Uuid::new_v4().as_bytes());
        seed.update(uuid::Uuid::new_v4().as_bytes());
        let key = seed.finalize().to_vec();
        let shown = STANDARD.encode(&key);
        let device = Device { name: name.to_string(), key, created_at: now_ms(), last_seen: None };
        let mut all = self.all.write().unwrap_or_else(PoisonError::into_inner);
        self.save(id, &device)?;
        all.insert(id.to_string(), device);
        Ok(shown)
    }

    /// Whether there was such a device.
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        let mut all = self.all.write().unwrap_or_else(PoisonError::into_inner);
        self.tree.remove(id).map_err(|e| e.to_string())?;
        Ok(all.remove(id).is_some())
    }

    pub fn list(&self) -> Vec<Listed> {
        let all = self.all.read().unwrap_or_else(PoisonError::into_inner);
        let mut list: Vec<Listed> =
            all.iter().map(|(id, d)| Listed { id: id.clone(), name: d.name.clone(), created_at: d.created_at, last_seen: d.last_seen }).collect();
        list.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        list
    }

    /// Checks an `Authorization` value of this scheme for a request with
    /// this method and target (path and query, exactly as sent).
    pub fn check(&self, value: &str, method: &str, target: &str, now: u64) -> Result<Signed, Refused> {
        let fields: HashMap<&str, &str> = value.strip_prefix(SCHEME).ok_or(Refused::Wrong)?.split(',').filter_map(|f| f.trim().split_once('=')).collect();
        let field = |name: &str| fields.get(name).copied().ok_or(Refused::Wrong);
        let (id, ts, nonce, body, sig) = (field("id")?, field("ts")?, field("nonce")?, field("body")?, field("sig")?);
        if !(16..=64).contains(&nonce.len()) {
            return Err(Refused::Wrong);
        }
        let sig = STANDARD.decode(sig).map_err(|_| Refused::Wrong)?;
        let sent: u64 = ts.parse().map_err(|_| Refused::Wrong)?;
        let key = self.all.read().unwrap_or_else(PoisonError::into_inner).get(id).ok_or(Refused::Wrong)?.key.clone();
        // Constant-time, inside the crate.
        mac(&key, method, target, ts, nonce, body).verify_slice(&sig).map_err(|_| Refused::Wrong)?;
        // The server's own clock may have been set back.
        let since = {
            let mut since = lock(&self.since);
            *since = (*since).min(now);
            *since
        };
        if now.abs_diff(sent) > WINDOW_MS || sent < since {
            return Err(Refused::Clock);
        }
        let mut used = lock(&self.used);
        if used.len() >= 1000 {
            used.retain(|_, ts| now.abs_diff(*ts) <= WINDOW_MS);
        }
        if used.insert(format!("{id} {nonce}"), sent).is_some() {
            return Err(Refused::Replayed);
        }
        drop(used);
        self.seen(id, now);
        Ok(Signed { device: id.to_string(), body: body.to_string(), key })
    }

    /// Whether the device still has the key this was signed with. Asked once
    /// the connection is known as the device's: a device removed between
    /// `check` and that would otherwise keep the connection.
    pub fn still_valid(&self, signed: &Signed) -> bool {
        self.all.read().unwrap_or_else(PoisonError::into_inner).get(&signed.device).is_some_and(|d| d.key == signed.key)
    }

    fn seen(&self, id: &str, now: u64) {
        {
            let all = self.all.read().unwrap_or_else(PoisonError::into_inner);
            if all.get(id).and_then(|d| d.last_seen).is_some_and(|last| now.abs_diff(last) < SEEN_EVERY_MS) {
                return;
            }
        }
        let mut all = self.all.write().unwrap_or_else(PoisonError::into_inner);
        // Removed meanwhile: must not be written back.
        let Some(device) = all.get_mut(id) else { return };
        device.last_seen = Some(now);
        let device = device.clone();
        if let Err(e) = self.save(id, &device) {
            tracing::warn!("can't store when device {id} was last seen: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(key: &str, id: &str, method: &str, target: &str, ts: u64, nonce: &str, body: &[u8]) -> String {
        let (ts, body) = (ts.to_string(), sha256_hex(body));
        let sig = mac(&STANDARD.decode(key).unwrap(), method, target, &ts, nonce, &body).finalize().into_bytes();
        format!("{SCHEME}id={id},ts={ts},nonce={nonce},body={body},sig={}", STANDARD.encode(sig))
    }

    #[test]
    fn a_signature_is_good_for_one_request_as_it_was_signed() {
        let root = Store::temporary();
        let devices = Devices::load(&root).unwrap();
        let key = devices.add("phone", "Phone").unwrap();
        let now = now_ms() + 10;
        let good = sign(&key, "phone", "GET", "/db/_changes?since=1", now, "nonce-nonce-0001", b"");
        let check = |value: &str, method: &str, target: &str| devices.check(value, method, target, now);

        for (value, method, target) in [
            (good.clone(), "PUT", "/db/_changes?since=1"),
            (good.clone(), "GET", "/db/_changes?since=2"),
            (good.replace("nonce-0001", "nonce-0002"), "GET", "/db/_changes?since=1"),
            (good.replace(&now.to_string(), &(now + 1).to_string()), "GET", "/db/_changes?since=1"),
            (good.replace(&sha256_hex(b""), &sha256_hex(b"x")), "GET", "/db/_changes?since=1"),
            (good.replace("id=phone", "id=other"), "GET", "/db/_changes?since=1"),
            (sign("AAAA", "phone", "GET", "/db/_changes?since=1", now, "nonce-nonce-0001", b""), "GET", "/db/_changes?since=1"),
        ] {
            assert_eq!(check(&value, method, target), Err(Refused::Wrong), "{method} {target} {value}");
        }
        for value in ["", "NyxDB-HMAC ", "NyxDB-HMAC id=phone", "NyxDB-HMAC ,,,=,id", "Basic dTpw"] {
            assert_eq!(check(value, "GET", "/"), Err(Refused::Wrong), "{value:?}");
        }
        assert_eq!(check(&good, "GET", "/db/_changes?since=1").unwrap().device, "phone", "refusals above used nothing up");
        assert_eq!(check(&good, "GET", "/db/_changes?since=1"), Err(Refused::Replayed));
    }

    #[test]
    fn a_wrong_clock_is_told_apart_and_nothing_signed_before_the_start_counts() {
        let root = Store::temporary();
        let devices = Devices::load(&root).unwrap();
        let key = devices.add("phone", "Phone").unwrap();
        let start = now_ms();
        let at = |sent: u64, now: u64, nonce: &str| devices.check(&sign(&key, "phone", "GET", "/db", sent, nonce, b""), "GET", "/db", now);
        assert_eq!(at(start + WINDOW_MS + 2000, start + 1000, "nonce-nonce-aaaa"), Err(Refused::Clock));
        assert_eq!(at(start - 60_000, start + 1000, "nonce-nonce-bbbb"), Err(Refused::Clock), "from before this start");
        assert!(at(start + 60_000, start + 1000, "nonce-nonce-cccc").is_ok(), "a minute ahead is fine");
        assert!(at(start - 3_600_000, start - 3_600_000, "nonce-nonce-dddd").is_ok(), "the server's clock was set back");
    }

    #[test]
    fn devices_survive_a_restart_and_a_removed_one_is_gone() {
        let root = Store::temporary();
        let devices = Devices::load(&root).unwrap();
        let (phone, tablet) = (devices.add("phone", "Phone").unwrap(), devices.add("tablet", "Tablet").unwrap());
        assert_ne!(phone, tablet);
        let again = Devices::load(&root).unwrap();
        let now = now_ms() + 10;
        assert!(again.check(&sign(&phone, "phone", "GET", "/db", now, "nonce-nonce-0001", b""), "GET", "/db", now).is_ok());
        assert_eq!(again.list().iter().map(|d| d.last_seen).collect::<Vec<_>>(), [Some(now), None]);

        let under_way = again.check(&sign(&phone, "phone", "GET", "/db", now, "nonce-nonce-0005", b""), "GET", "/db", now).unwrap();
        assert!(again.still_valid(&under_way));
        assert!(again.remove("phone").unwrap());
        assert!(!again.still_valid(&under_way), "removed while its request was starting");
        assert!(!again.remove("phone").unwrap());
        assert_eq!(again.check(&sign(&phone, "phone", "GET", "/db", now, "nonce-nonce-0002", b""), "GET", "/db", now), Err(Refused::Wrong));
        let new = again.add("tablet", "Tablet").unwrap();
        assert_eq!(again.check(&sign(&tablet, "tablet", "GET", "/db", now, "nonce-nonce-0003", b""), "GET", "/db", now), Err(Refused::Wrong), "a new key ends the old one");
        assert!(again.check(&sign(&new, "tablet", "GET", "/db", now, "nonce-nonce-0004", b""), "GET", "/db", now).is_ok());
        assert_eq!(Devices::load(&root).unwrap().list().len(), 1);
    }
}
