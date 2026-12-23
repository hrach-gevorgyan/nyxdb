# Roadmap

NyxDB is a sync server for the CouchDB replication protocol: the part of
CouchDB that PouchDB and other replicating clients use, not a full CouchDB
replacement. [USAGE.md](USAGE.md) lists what's implemented;
[changelog.md](changelog.md) says how and why each piece came to be.

## Where it stands (v0.3.1)

- **Replication:** `db.sync()` / `replicate.to/from()` with PouchDB 8 and 9,
  `new_edits:false` pushes with real conflict detection, revision history on
  every read path, `_bulk_docs`, `_bulk_get`, `_revs_diff`, `_local`
  checkpoints, `_changes` in normal, longpoll and continuous modes.
- **Documents and attachments:** `_all_docs`, design docs (stored, not run),
  `DELETE`, attachments inline and standalone, stored once per content and
  swept when unused.
- **Storage:** SQLite, every write on disk before the reply; stores from
  v0.1.x (sled) are upgraded on the first start.
- **Running it:** HTTP Basic auth or a signed login per device, opt-in CORS, request and connection
  limits, bounded memory, clean exit codes for a sidecar's supervisor,
  binaries for Windows and Linux, Docker.
- **Verified by** about 40 HTTP and PouchDB suites in CI, including hard
  kills mid-write, upgrades from earlier releases, and resources over time;
  a differential test against a real CouchDB; ported PouchDB cases; a
  security and stability audit ([AUDIT.md](AUDIT.md)).

## Next

- **Remove sled**, but not soon: apps that bundle NyxDB skip versions, so
  every release has to convert v0.1.x stores until the owner decides that
  none are left; with it go the advisories accepted in `.cargo/audit.toml`.
- **More platforms for the release binaries** (Linux and macOS on ARM).
- **Group commit** for many clients writing single documents at once, if a
  real workload ever needs it ([BENCHMARKS.md](BENCHMARKS.md) explains the
  trade-off).
- Keep testing against real apps: issues from real use are the most useful
  input.

## Not planned

Mango (`_find`), MapReduce views, `_session` cookie auth, `multipart/related`
uploads, clustering. None has come up as a need for sync; each would grow the
surface well past what the project is for. Native TLS is out of scope too: put
a reverse proxy in front ([prod/README.md](../prod/README.md)).

## How it got here

1. Spike: the database and document endpoints, `_bulk_docs`, `_local`,
   one-shot replication with a real PouchDB client.
2. Real revision trees: `new_edits:false`, `_bulk_get`, winner picking,
   conflicts.
3. Live replication: `_changes` longpoll and continuous; two-device live sync.
4. Hardening: auth, CORS, load testing, a differential test against CouchDB.
5. Attachments, after a full audit ([AUDIT.md](AUDIT.md)).
6. v0.1.7 and v0.1.8: two review rounds of fixes for silent divergence,
   durability, growth and long-run resource use, each fix test-first.
7. v0.2.0: SQLite instead of sled, current dependencies.
8. v0.3.0: a login per device with signed requests, connection-flood
   protection, `_changes` by doc ids and `skip_deleted_to`; sled removed.
9. v0.3.1: the import of v0.1.x stores put back; v0.3.0 dropped it too soon.
