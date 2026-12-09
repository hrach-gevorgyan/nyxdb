<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="doc/assets/banner-dark.svg">
    <img alt="NyxDB — sync server for PouchDB and the CouchDB replication protocol" src="doc/assets/banner-light.svg" width="100%">
  </picture>
</p>

<p align="center">
  <a href="LICENSE-MIT"><img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-14382B?style=flat-square"></a>
  <a href="https://github.com/hrach-gevorgyan/nyxdb/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/hrach-gevorgyan/nyxdb?style=flat-square&color=14382B"></a>
  <a href="https://github.com/hrach-gevorgyan/nyxdb/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/hrach-gevorgyan/nyxdb/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/hrach-gevorgyan/nyxdb/commits/master"><img alt="Last commit" src="https://img.shields.io/github/last-commit/hrach-gevorgyan/nyxdb?style=flat-square&color=14382B"></a>
  <img alt="Commit activity" src="https://img.shields.io/github/commit-activity/m/hrach-gevorgyan/nyxdb?style=flat-square&color=14382B">
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white">
  <img alt="axum" src="https://img.shields.io/badge/axum-000000?style=flat-square">
  <img alt="SQLite" src="https://img.shields.io/badge/SQLite-003B57?style=flat-square&logo=sqlite&logoColor=white">
  <img alt="CouchDB protocol" src="https://img.shields.io/badge/protocol-CouchDB%20replication-E2041B?style=flat-square&logo=apachecouchdb&logoColor=white">
  <img alt="PouchDB compatible" src="https://img.shields.io/badge/PouchDB-compatible-E2041B?style=flat-square&logo=apachecouchdb&logoColor=white">
</p>

**NyxDB is a small, self-hosted sync server that speaks CouchDB's replication
protocol.** Point any CouchDB-protocol client at it — [PouchDB](https://pouchdb.com)
in a browser, a phone app or a desktop app — and `db.sync()` just works:
live changes, real conflict detection, attachments, offline-first replication.
It's one ~8 MB binary with SQLite inside, so it runs on a laptop, a home
server, a NAS or a small VPS, with no Erlang runtime or cluster to look after.

**It's for** local-first and offline-first apps that need their devices to
stay in sync, and for anyone who wants a CouchDB sync target light enough to
embed or run next to their app. It powers device-to-device sync in
[Offlog](https://github.com/hrach-gevorgyan/offlog), but isn't tied to it.
**It isn't** a full CouchDB replacement: no Mango queries, no views, no
clustering ([what's supported](#compatibility)).

**Jump to:** [Quickstart](#quickstart) · [Connect a client](#connect-a-client) ·
[How it works](#how-it-works) · [Benchmarks](#benchmarks) ·
[Compatibility](#compatibility) · [Configuration](#configuration) ·
[Documentation](#documentation)

---

## Quickstart

Pick one. Each starts a server on `http://127.0.0.1:5984` with its data in
`./data`.

**Windows** — download `nyxdb-<version>-windows-x64.zip` from the
[latest release](https://github.com/hrach-gevorgyan/nyxdb/releases/latest),
unzip it, and in PowerShell in that folder:

```powershell
$env:NYXDB_USER = "admin"; $env:NYXDB_PASSWORD = "choose-a-password"
.\nyxdb.exe
```

**Linux** — download `nyxdb-<version>-linux-x64.tar.gz` (a static binary,
any distribution) from the
[latest release](https://github.com/hrach-gevorgyan/nyxdb/releases/latest), then:

```bash
tar xzf nyxdb-*-linux-x64.tar.gz && cd nyxdb-*-linux-x64
NYXDB_USER=admin NYXDB_PASSWORD=choose-a-password ./nyxdb
```

**Docker** — from a clone of this repository:

```bash
docker compose -f prod/docker-compose.yml up -d --build
```

**From source** (current stable Rust):

```bash
cargo run --release --manifest-path db/Cargo.toml
```

Check it's up:

```bash
curl http://127.0.0.1:5984/
# {"couchdb":"Welcome","uuid":"…","version":"0.2.0"}
```

Every route except `GET /` needs HTTP Basic auth. Without `NYXDB_USER` and
`NYXDB_PASSWORD`, NyxDB makes up a password on first start and saves it in
`data/credentials.json`. To reach it from other devices on your network, set
`NYXDB_ADDR=0.0.0.0:5984`.

## Connect a client

Anything that speaks the CouchDB replication protocol can sync with NyxDB.
With PouchDB:

```js
const local = new PouchDB("tasks");
const remote = new PouchDB("http://127.0.0.1:5984/tasks", {
  auth: { username: "admin", password: "choose-a-password" },
});

// Two-way, live, and it resumes by itself after the network comes back.
local.sync(remote, { live: true, retry: true })
  .on("change", (info) => console.log("synced", info.direction, info.change.docs.length))
  .on("error", (err) => console.error(err));
```

PouchDB creates the remote database (`tasks`) on first use. Every device that
syncs with the same database sees the same documents, and edits made offline
are merged when the device reconnects; when two devices change the same
document, both versions are kept as a conflict, exactly as CouchDB would.

Moving an existing app off CouchDB? See [doc/MIGRATING.md](doc/MIGRATING.md).

## How it works

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="doc/assets/how-it-works-dark.svg">
    <img alt="Phones, desktops and browsers sync with NyxDB over the CouchDB protocol; NyxDB keeps revisions and stores them in SQLite, with attachments as plain files" src="doc/assets/how-it-works-light.svg" width="100%">
  </picture>
</p>

- **Every write is on disk before the reply.** SQLite in WAL mode with full
  sync: a hard kill or power cut never loses a write the client was told
  succeeded.
- **Real revision trees.** Each document keeps its history (stemmed at 1,000
  revisions, like CouchDB), so conflicts are detected and kept, never
  silently overwritten.
- **Live changes.** `_changes` in normal, longpoll and continuous modes, with
  heartbeats — what `sync({ live: true })` relies on.
- **Attachments as plain files**, one per distinct content, swept when no
  revision uses them any more.
- **Safe to leave running.** Request and connection limits, idle timeouts,
  bounded memory, and a store that refuses to start rather than serve damaged
  data.
- **Upgrades itself.** Stores from older versions (including the sled-based
  v0.1.x) are converted on the first start and verified entry by entry.

## Benchmarks

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="doc/assets/benchmarks-dark.svg">
    <img alt="NyxDB v0.2.0 vs CouchDB 3.5.2: bulk write 58,124 vs 3,498 docs/s; single write 0.97 vs 7.91 ms; single read 0.14 vs 3.14 ms; idle memory 8.3 vs 144 MB" src="doc/assets/benchmarks-light.svg" width="100%">
  </picture>
</p>

One machine, order-of-magnitude numbers rather than a lab benchmark. NyxDB
v0.2.0 was measured on 2026-12-08 (median of 9 runs) and CouchDB 3.5.2 on
2026-10-11 (median of 3), both with `test/benchmark/compare.js`. Full tables,
method and caveats: [doc/BENCHMARKS.md](doc/BENCHMARKS.md).

## Compatibility

| Feature | Status |
|---|---|
| `db.sync()` / `db.replicate.to/from()`, PouchDB 8 and 9 | ✅ Supported |
| `new_edits:false` replication push, real conflict detection | ✅ Supported |
| `_changes` (normal / longpoll / continuous, heartbeat) | ✅ Supported |
| `_local` checkpoints | ✅ Supported |
| `_bulk_docs`, `_bulk_get`, `_revs_diff` | ✅ Supported |
| Revision history on reads (`revs`, `revs_info`, `open_revs`, `latest`) | ✅ Supported |
| Attachments (inline base64 + standalone endpoints) | ✅ Supported |
| `_all_docs`, `_design/…` docs (stored, not run), `DELETE` docs | ✅ Supported |
| Attachment compaction (`POST /{db}/_compact`) | ✅ Supported |
| HTTP Basic auth, CORS (opt-in) | ✅ Supported |
| `multipart/related` attachment uploads | ❌ Not planned |
| Mango (`_find`), MapReduce views | ❌ Not planned |
| `_session` cookie auth | ❌ Not planned |
| Clustering | ❌ Not planned |

Every endpoint, and exactly where NyxDB differs from CouchDB:
[doc/USAGE.md](doc/USAGE.md).

## Configuration

Everything is an environment variable; these are the ones you're most likely
to set. The full list is in [doc/USAGE.md](doc/USAGE.md#3-configuration).

| Variable | Default | What it does |
|---|---|---|
| `NYXDB_ADDR` | `127.0.0.1:5984` | Address to listen on (`0.0.0.0:5984` for other devices) |
| `NYXDB_DATA` | `./data` | Where the data lives |
| `NYXDB_USER`, `NYXDB_PASSWORD` | generated | The admin login |
| `NYXDB_CORS_ORIGINS` | off | Origins allowed to call it from a browser |
| `RUST_LOG` | `info` | Logging; `info,tower_http=debug` logs every request |

NyxDB speaks plain HTTP. It's meant for a trusted network (home LAN, VPN);
to expose it to the internet, put a TLS reverse proxy such as Caddy or nginx
in front ([prod/README.md](prod/README.md)).

## Documentation

| Document | What's in it |
|---|---|
| [doc/USAGE.md](doc/USAGE.md) | Running it, every endpoint, configuration, differences from CouchDB — **start here** |
| [doc/MIGRATING.md](doc/MIGRATING.md) | Moving an existing PouchDB app from CouchDB to NyxDB |
| [prod/README.md](prod/README.md) | Running it with Docker, backups, putting TLS in front |
| [doc/BENCHMARKS.md](doc/BENCHMARKS.md) | Speed, memory and disk against CouchDB, with the method |
| [SECURITY.md](SECURITY.md) | Reporting a vulnerability, supported versions |
| [doc/changelog.md](doc/changelog.md) | What changed in each version, and why |
| [doc/roadmap.md](doc/roadmap.md) | What's done and what's next |

## Development

```bash
npm install --prefix test/integration   # once: the PouchDB test clients
node test/run_all.js                    # everything CI runs
```

`run_all.js` builds the release binary (zero warnings), runs clippy and the
unit tests, then about 40 HTTP and PouchDB suites against a scratch server:
replication with PouchDB 8 and 9, conflicts, durability under hard kills,
upgrades from earlier releases, memory and disk over time, connection limits.
See [test/README.md](test/README.md). Repository layout:

```
db/     the server (Rust: axum, SQLite)
doc/    documentation, release notes, images
test/   HTTP, PouchDB, upgrade, load and benchmark suites
prod/   Docker deployment
```

## Contributing

Issues and pull requests are welcome — bug reports from real use most of all.
[CONTRIBUTING.md](CONTRIBUTING.md) explains how to report a bug and how
changes are made here (test first, then `node test/run_all.js`). The code and
`doc/` are written to be picked up by a newcomer (or an AI assistant). If what
you found is a vulnerability rather than a bug, please follow
[SECURITY.md](SECURITY.md).

Built solo, with Claude doing much of the hands-on engineering under review.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at
your option.

<p align="center"><sub>
NyxDB is an independent, unofficial reimplementation inspired by Apache CouchDB
and is not affiliated with or endorsed by the Apache CouchDB project.
</sub></p>
