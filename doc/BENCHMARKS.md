# Benchmarks

## Choosing the store: sled, SQLite, redb (2026-12-08)

`test/benchmark/compare.js`, same machine as below, 5,000 docs, **median of
9 runs**, the same server on three engines. sled is v0.1.8. CouchDB 3.5.2
is the 2026-10-11 run below, not re-run.

| | CouchDB | sled | **SQLite** | redb 5 |
|---|---|---|---|---|
| Bulk write, one `_bulk_docs` (docs/s) | 3,498 | 21,198 | 58,124 | 82,844 |
| Single-doc `PUT`, sequential (ms/write) | 7.91 | 1.18 | 0.97 | 1.49 |
| Concurrent `PUT`, 8 clients (writes/s) | 535 | 1,017 | 1,337 | 1,010 |
| Single-doc `GET`, sequential (ms/read) | 3.14 | 0.12 | 0.14 | 0.11 |
| Full `_changes`, 5,700 docs (ms) | 961 | 28.1 | 38.8 | 28.3 |
| `_bulk_get` of 1,000 docs (ms) | 161 | 11.9 | 14.7 | 12.8 |
| PouchDB pull of the whole db (s) | 2.61 | 0.43 | 0.45 | 0.44 |
| Attachment upload, 20 × 512 KB (MB/s) | 16.0 | 91.8 | 87.0 | 80.4 |
| Idle memory (MB) | 144 | 28.3 | 8.25 | 7.61 |
| Memory after the workload (MB) | 150 | 46.4 | 16.4 | 15.8 |
| Disk after the workload (MB) | 13.0 | 13.0 | 19.6* | 13.0 |
| Startup to first response (ms) | — | 66 | 65 | 69 |
| Binary (MB) | ~229 install | 6.06 | 7.67 | 7.23 |

* Taken one second after the work: up to 8 MB is the write-ahead log,
folded in after three quiet seconds.

SQLite was chosen: fastest at the single writes a syncing app mostly makes,
and by far the longest proven. The published redb-vs-SQLite tables run
SQLite without WAL and with its default cache; with both set, as here, the
order for writes reverses.

## v0.1.7 vs v0.1.6 vs CouchDB 3.5.2 (2026-10-11)

Same machine (i7-13650HX, Windows 11, NVMe), release builds, CouchDB
3.5.2 as installed (Windows service, default config), 5,000 task-like
docs, **median of 3 runs**, each NyxDB run on a fresh server and data
dir, each CouchDB run on a fresh database. Reproduce with
`test/benchmark/compare.js`:

```bash
BENCH_NYXDB="v0.1.7=target/release/nyxdb.exe,v0.1.6=path/to/v0.1.6/nyxdb.exe" COUCH_USER=admin COUCH_PASSWORD=secret node test/benchmark/compare.js
```

| | v0.1.7 | v0.1.6 | CouchDB | v0.1.7 vs CouchDB |
|---|---|---|---|---|
| Bulk write, one `_bulk_docs` (docs/s) | 22,511 | 29,595 | 3,498 | 6.4× faster |
| Single-doc `PUT`, sequential (ms/write) | 1.38 | 0.25 | 7.91 | 5.7× faster |
| Concurrent `PUT`, 8 clients (writes/s) | 1,182 | 10,148 | 535 | 2.2× faster |
| Single-doc `GET`, sequential (ms/read) | 0.19 | 0.15 | 3.14 | 17× faster |
| Full `_changes`, 5,700 docs (ms) | 33.5 | 32.0 | 961 | 29× faster |
| `_bulk_get` of 1,000 docs (ms) | 15.8 | 15.8 | 161 | 10× faster |
| PouchDB pull of the whole db (s) | 0.62 | 0.41 | 2.61 | 4.2× faster |
| Attachment upload, 20 × 512 KB (MB/s) | 77.8 | 110 | 16.0 | 4.9× faster |
| Idle memory (MB) | 28.2 | 27.7 | 144 | 5.1× lighter |
| Memory after the workload (MB) | 57.3 | 51.9 | 150 | 2.6× lighter |
| Disk after the workload (MB) | 3.00 | 2.90 | 13.0* | 4.3× smaller |
| Startup to first response (ms) | 81 | 63 | — (service) | |
| Install size (MB) | 5.98 | 4.44 | ~229 | ~38× smaller |

\* CouchDB's `sizes.file` before compaction; it shrinks after
`_compact`. NyxDB's figure is its whole data directory.

Run-to-run spread on this laptop is roughly ±20%; treat ratios under
~1.5× as "about the same". CouchDB was measured as a running service
(memory = its Erlang VM processes), NyxDB as a process started per run.
Writing 100 MB in PouchDB-sized batches of 100 peaks at 88 MB for
v0.1.7 and 170 MB for v0.1.6 (separate run).

### Same run with v0.1.5 instead of v0.1.6

Separate run, same method (median of 3), so CouchDB and v0.1.7 differ
slightly from the table above — that's the run-to-run spread.

| | v0.1.7 | v0.1.5 | CouchDB 3.5.2 |
|---|---|---|---|
| Bulk write, one `_bulk_docs` (docs/s) | 23,975 | 29,960 | 3,407 |
| Single-doc `PUT`, sequential (ms/write) | 1.21 | 0.25 | 8.56 |
| Concurrent `PUT`, 8 clients (writes/s) | 1,145 | 10,593 | 525 |
| Single-doc `GET`, sequential (ms/read) | 0.14 | 0.13 | 3.29 |
| Full `_changes`, 5,700 docs (ms) | 31.0 | 31.5 | 1,143 |
| `_bulk_get` of 1,000 docs (ms) | 16.4 | 10.9 | 158 |
| PouchDB pull of the whole db (s) | 0.56 | 0.38 | 2.45 |
| Attachment upload, 20 × 512 KB (MB/s) | 100 | 195 | 15.4 |
| Idle memory (MB) | 28.1 | 27.7 | 153 |
| Memory after the workload (MB) | 57.5 | 51.4 | 154 |
| Disk after the workload (MB) | 3.00 | 2.90 | 13.0 |
| Startup to first response (ms) | 67 | 74 | — |
| Binary size (MB) | 5.98 | 4.39 | ~229 install |

**What it means.**

- **Every acknowledged write is now on disk; that is the cost.**
  v0.1.6 acknowledged writes that sled flushed up to ~500 ms later, so a
  crash or a hard kill lost them (#3 in `changelog.md`). v0.1.7 writes
  each doc's tree and `_changes` entry in one sled transaction and
  flushes before answering. sled 0.34 pays ~0.5 ms per transaction at
  that flush, and the cost doesn't overlap across concurrent clients, so
  single-doc writes are now ~1.2 ms each, ~1,100/s in total. For a
  personal or small-team sync server that is far above real load;
  replication pushes are batches, which are not affected (next point).
- **Batches are fine.** `_bulk_docs`, which every PouchDB push uses,
  writes up to 128 docs per transaction. Benchmarking first found it 27×
  slower than v0.1.6 (one transaction per doc); that was fixed before
  release (see `changelog.md`).
- **Reads are unchanged.**
- **Memory is lower under real sync load** because the sled cache is now
  capped (`NYXDB_CACHE_MB`, 32 MB).

**Measurement note: Node's `fetch` hid the server.** On this machine
Node's built-in `fetch` adds ~12 ms to every request on loopback
(measured: the same `GET` takes 0.7 ms with curl, 0.44 ms with
`node:http` keep-alive, 13 ms with `fetch`). `compare.js` therefore uses
`node:http`. The older `vs_couchdb.js` read figures below (~10.7 ms per
`GET` for both servers) were mostly that client overhead.

If concurrent single-doc writes ever matter, the options are: coalesce
concurrent writes to one database into one transaction (group commit),
or a storage engine without sled's per-transaction flush cost. Neither
is done.

---

# Benchmarks vs Real CouchDB (v0.1.5)

One machine, one run each, this server's release build vs. a real local
CouchDB 3.5.2. Not a rigorous statistical benchmark — no repeated
trials, no varied hardware, and run-to-run variance on a shared
development machine is real (see the write-throughput note below).
Good for order-of-magnitude, not a performance guarantee. Measured
with `vs_couchdb.js`, since replaced by `test/benchmark/compare.js`.

**Last tested: 2026-07-27 17:56 UTC, NyxDB v0.1.5, against real CouchDB
3.5.2.** Write/read/disk/memory/startup numbers below are all from this
run. Per-release testing policy: benchmarks are re-run and this file
updated after every version bump, not left stale from an earlier
release — see `doc/changelog.md` for what changed in each version.

*The detailed comparison below is from v0.1.5 and uses Node's fetch (see the measurement note above). The first section is current.*

---

## Install size

| | NyxDB | Real CouchDB |
|---|---|---|
| Size | 4.39 MB | 229 MB |
| Ratio | — | **~52x larger** |

CouchDB's 229 MB breakdown: Erlang libraries (52MB), `bin` (49MB), the
Erlang runtime (47MB), a bundled Lucene search engine (39MB), `share`
(28MB), the rest is data/config. This gap is why the project exists —
a 230MB Erlang runtime for a client that only calls ~10 HTTP endpoints.

Not apples-to-apples on capability — CouchDB's size buys you views,
Mango, clustering, attachments. Fair comparison only for the
replication-protocol surface a PouchDB client actually uses.

## Write throughput

5,000 small JSON documents (~200 bytes each), one `_bulk_docs` request:

| | Time | Throughput |
|---|---|---|
| NyxDB | 306ms | ~16,340 docs/sec |
| Real CouchDB | 1,292ms | ~3,870 docs/sec |
| Ratio | — | **~4.2x faster** |

Similar to the ~4.75x measured for v0.1.4, both well below the ~6.5x
seen at the initial release — same shared-machine-noise caveat as
before, not a code regression (this release's actual code change was
to `_changes`' sequence numbering, nowhere near the write path
benchmarked here). Re-measure on a quiet machine if the exact ratio
matters to you; the qualitative result (several times faster) has
been stable across every release so far.

CouchDB does more per write by design (its own MVCC, view bookkeeping).
This isn't evidence sled is faster than CouchDB's storage engine in
general — just that this server's narrower scope skips work CouchDB
has to do.

## Read throughput

200 sequential `GET` requests:

| | Time | Avg |
|---|---|---|
| NyxDB | 2,133ms | 10.66ms/req |
| Real CouchDB | 2,158ms | 10.79ms/req |
| Ratio | — | ~1.01x faster |

Close — reads are dominated by HTTP overhead on both sides, not the
storage engine. Weak signal either way.

## Disk size

Same 5,000 documents, disk space used:

| Version | Size | vs. CouchDB |
|---|---|---|
| v1: JSON tree, no compression | 6.1 MB | 3.5x more |
| v2: + zstd compression, `generate_id()` | 2.6 MB | 1.5x more |
| v3: + binary-encoded tree (bincode) | 2.31 MB | 1.33x more |
| v5: + varint integer encoding | 2.26 MB | 1.29x more |
| v0.1.5 (current) | **1.84 MB** | **~1.06x more** |
| Real CouchDB | 1.74 MB | — |

The gap closed further than v5's own numbers suggested it would —
likely dataset-shape sensitivity (this run's synthetic docs compress
slightly better) rather than a code change since v5. Re-measured
directly rather than assumed: `du`-equivalent byte count on the sled
data directory after the same 5,000-doc write used for the throughput
benchmark above. Stable from v0.1.0 through v0.1.5 — none of the
v0.1.1–v0.1.5 fixes touched document storage encoding (v0.1.5's fix
was to the separate `seq_log` sequence-number tree, not the per-doc
`docs` tree measured here).

What changed at each step (`db/src/storage.rs`, `db/src/main.rs`):

- **v1→v2**: sled's zstd compression was available but off by default —
  turned it on. Also cut a redundant sled write per document (a
  hand-rolled sequence counter, replaced with sled's own `generate_id()`).
- **v2→v3**: the revision tree was JSON-wrapped, repeating field names
  per revision. Switched to a compact `bincode` struct.
- **v3→v5**: `bincode`'s default encoding uses fixed 8-byte length
  prefixes for every string, even tiny ones. Varint encoding shrinks
  that. Also improved write speed slightly, since smaller payloads
  compress faster.

**Tried and reverted twice: dictionary compression.** The idea was
sound — sled compresses each document independently, so repeated field
names across documents can't be reclaimed. Built a shared compression
dictionary two different ways (zstd streaming frames, then zstd's raw
block API with a cached dictionary, matching the technique sled itself
uses internally). Both made disk usage *worse* (2.26MB → 3.0-3.1MB),
not better — for documents this small, the overhead outweighs the
redundancy a generic dictionary can find. Disabling sled's own
compression to isolate the cause made it far worse (4.78MB), confirming
sled's built-in compression already does this job well. Fully reverted
both times. Details in `changelog.md` if you want the full story;
short version is it didn't work and isn't worth a third attempt without
real training data.

**Remaining gap in practice**: ~107 bytes/doc extra vs. CouchDB. For a
personal or small-team app, that's roughly 1MB extra per 10,000
documents ever written — not a real-world problem. See the note at the
bottom of this file.

Two things deliberately not attempted: a *properly trained* compression
dictionary (needs real sample data that doesn't exist ahead of time),
and packing revision ids as raw bytes instead of hex strings (touches
the exact string comparison the conflict-resolution logic depends on —
not worth the risk for a small gain).

Verified after every change: full unit suite, both PouchDB integration
tests, the load test, and the differential test against real CouchDB
all still pass.

## Memory

Measured with `Get-Process` (working set) on both sides:

| | NyxDB | Real CouchDB | Ratio |
|---|---|---|---|
| Idle (freshly started, no requests yet) | 27.8 MB | ~93.5 MB* | **~3.4x lighter** |
| After a 5,000-doc write | 35.4 MB | ~116 MB* | **~3.3x lighter** |

A real win, not assumed — CouchDB's Erlang runtime carries overhead a
single Rust process doesn't. NyxDB's own numbers are freshly
re-measured for v0.1.5; CouchDB's are the last independently verified
figures (\*idle from the original benchmark pass, load-side figure
cross-checked against a live `erl.exe` reading of 116MB taken during
this same testing session).

## Startup time

Server ready to accept requests (`GET /` returns 200) essentially
immediately after process start — under 20ms from spawn to first
successful health check, dominated by process creation overhead, not
initialization work. No comparable CouchDB number is meaningful here:
starting the Erlang VM/OTP release takes seconds, not milliseconds.

## `_changes` latency

Two measurements matter here:

| | Latency |
|---|---|
| Full round-trip (write → client sees it over HTTP) | ~13.4ms avg |
| In-process only (write committed → subscriber's stream gets it) | **~0.14ms avg** |

The ~13ms is HTTP/TCP overhead on the write itself — nothing to do with
the `_changes` mechanism. The actual notification path (a write
publishing to `ChangeFeed` in `db/src/changes.rs`) is already
sub-millisecond.

## Real-world impact for a personal/small-team app

Disk size is now within ~6% of CouchDB's usage per document — about 20
extra bytes per document at this run's dataset shape. In absolute
terms, at the older (still-conservative) ~1.29x figure:

| Usage scale | Extra disk vs. CouchDB |
|---|---|
| Personal use, 10,000 documents over years | ~1.1 MB |
| Small team, 100,000 documents over years | ~10.8 MB |
| 1,000,000 documents (unlikely at this scale) | ~108 MB |

Any device this runs on has tens of GB free. This gap was never a
practical problem at any of the measured ratios, and is smaller now
than when that table was first written.

## Summary

*(As of v0.1.5, 2026-07-27 17:56 UTC.)* A ~4.4 MB single-file server,
~52x smaller to install than CouchDB's 229 MB Erlang runtime, running
the exact protocol surface a real PouchDB client uses. Several times
faster on writes (exact ratio varies run to run, see the note above),
about as fast on reads, ~3.3x lighter on memory, near-instant startup,
sub-millisecond live-sync notification, and within ~6% of CouchDB's
disk usage per document.
