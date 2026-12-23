# Tests

`node test/run_all.js` runs everything below except the last group; CI runs the same command. Suites that start their own server say so.

## Replication and the protocol

- `integration/` — drives a real PouchDB client against a running
  server instance: one-shot replication, `live:true` two-device sync,
  editing an already-replicated doc without creating phantom conflicts,
  deletions reaching replicas that already have the doc, batches over 100
  docs and near the body limit (`large_batches.js`), `_changes` and
  replication filtered by `doc_ids` (`doc_ids.js`), and
  (`checkpoint_resume.js`, spawns its own server on port 8298) resuming
  from the replication checkpoint across a server restart. Runs on
  PouchDB 8.0.1 by default; `POUCHDB=9` runs it on 9.x (what Offlog
  ships). Both are installed by `npm install --prefix test/integration`.
- `revisions/` — revision history on the read paths: `_bulk_get` with
  `revs`/`latest`, `GET` with `revs`/`revs_info`/`open_revs`.
- `ported/` — test cases ported from PouchDB's own test suite
  (conflict resolution, idempotent replay, edge-case doc ids).
- `write_semantics/` — `_deleted`, `DELETE` (incl. PouchDB resolving a
  conflict on a remote), writes onto a losing leaf, `_local` revisions.
  Uses `test/integration`'s PouchDB install.
- `read_surface/` — `_all_docs` (GET and POST `keys`), `_design/...` ids,
  `GET /{db}` metadata, `_changes?limit=`.
- `databases/` — only `PUT /{db}` creates a database, with a valid
  name; every other route on a missing db is a 404.
- `attachments/` — inline + standalone attachment endpoints, plus a
  real PouchDB client's `putAttachment`/`getAttachment`.
Rust unit tests live in `db/src/**/*.rs` (`#[cfg(test)]`), not here.
Shared helpers (config, `check`/`finish`, `spawnServer`) are in
`lib/harness.js`.
- `feeds/` — `_changes` longpoll/continuous `heartbeat` and `timeout`
  on the wire.
- `changes_follow/` — polling and continuous `_changes` followers
  while many writers run; neither may miss a change.
- `concurrency/` — many simultaneous writes to the same doc; every
  acknowledged revision must survive.

## Durability and upgrades

- `durability/` — spawns its own server, hard-kills it right after
  acknowledged writes, restarts it; every acknowledged write must
  survive. Needs the release binary (or `NYXDB_BIN`).
- `migration/` — the real v0.1.7 binary (`NYXDB_OLD_BIN`; `run_all.js`
  builds it from the tag) writes attachments; this build is killed twice
  mid-migration; nothing is lost.
- `sled_upgrade/` — own server: v0.1.8 (`NYXDB_OLD_BIN`) writes a sled
  store; this build is killed over and over while copying it to SQLite;
  everything a client can see is the same afterwards.

## Resources over time

- `memory/` — memory stays bounded while ~100 MB of small docs are
  written and read back. Spawns its own server.
- `att_memory/` — own server: 1 GB of attachments written and read back,
  memory stays flat.
- `att_disk/` — own server: replacing attachments, deleting docs and
  deleting the database free their disk space; uploads during
  back-to-back sweeps all survive.
- `scale/` — `GET /{db}` and `_all_docs` take about as long at 50,000
  docs as at 2,500.
- `perf/` — throughput guards with a wide margin: a 2,000-doc
  `_bulk_docs` (app writes and replication push) must take under 400 ms.
- `blocking/` — `GET /` stays fast while many full `_changes` scans run.
- `connections/` — own server (port 8286) with short connection limits:
  header and idle timeouts, the connection cap (one without the password
  makes room), and live feeds outliving both timeouts.
- `devices/` — own server (port 8293): a login per device, signed requests,
  and every way to misuse a recorded one.
- `offlog/` — own server (port 8296): PouchDB 9 used the way Offlog uses it.
  If it fails, a change here would break Offlog's sync.

## Operations

- `startup/` — startup failures exit with a clear message and code 2/3/4,
  never a panic. Spawns its own server.
- `ops/` — spawns its own server (port 8292) with tiny limits: request
  timeout, concurrency limit, `_changes` exempt from both, request
  tracing, CORS preflight `max-age`. Needs the release binary.
- `load/` — large `_bulk_docs` batch plus many concurrent
  `feed=continuous` subscribers. Caught a real bug once (see
  `doc/changelog.md`).

## Need a real CouchDB (not in CI)

- `differential/` — runs the same operations against this server and a
  real CouchDB, diffs the results. Needs a real CouchDB instance
  (Docker, native install, or hosted — any works).
- `benchmark/` — `compare.js` measures NyxDB builds side by side (writes,
  reads, feeds, memory, disk), with a real CouchDB as an optional extra
  column; numbers go in `doc/BENCHMARKS.md` and the README chart.

Rust unit tests live in `db/src/**/*.rs` (`#[cfg(test)]`), not here.
Shared helpers (config, `check`/`finish`, `spawnServer`) are in
`lib/harness.js`.

## Running

Everything, the way CI does it (release build with zero warnings,
clippy, unit tests, every suite against a scratch server on port 8281,
then the PouchDB-driven suites again on PouchDB 9.x):

```bash
npm install --prefix test/integration   # once
node test/run_all.js                    # exit 0 = all passed
node test/run_all.js --no-rust feeds    # skip cargo; only suites matching "feeds"
```

One suite against a server you started yourself:

```bash
SERVER_URL=http://127.0.0.1:5984 OUR_USER=admin OUR_PASSWORD=secret node test/feeds/run.js
POUCHDB=9 node test/integration/live_sync.js   # PouchDB-driven suites: pick 8 (default) or 9
```

`OUR_USER`/`OUR_PASSWORD` and `TEST_USER`/`TEST_PASSWORD` are the same
setting (either works; default `testuser`/`testpass`).

Suites that spawn their own server need the release binary (or
`NYXDB_BIN`) and use these ports: startup 8297, memory 8295, att_memory 8289, att_disk 8291,
migration 8287, sled_upgrade 8288, devices 8293, offlog 8296, durability
8299, ops 8292, checkpoint_resume 8298, large_batches 8294.

Need a real CouchDB (not run by `run_all.js` or CI):

```bash
COUCH_USER=admin COUCH_PASSWORD=secret node test/differential/run.js
COUCH_USER=admin COUCH_PASSWORD=secret node test/benchmark/compare.js
```
