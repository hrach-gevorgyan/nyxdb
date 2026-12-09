# Open Questions

All resolved. Kept as a record of the decision and reasoning, since
"we decided not to do X" is worth remembering as much as "we did X."

## Deployment / security
- [x] **TLS or plaintext?** Resolved: plaintext HTTP, deliberately.
      This server is designed for a trusted LAN (a personal task-manager
      app syncing between a user's own devices), not internet-facing
      deployment. If a deployment ever needs to be internet-reachable,
      put TLS termination in front of it (Caddy/nginx/similar) rather
      than building TLS into the server itself — keeps this project's
      scope to the replication protocol, not transport security.
- [x] **CORS** — off by default, opt-in per-origin via
      `NYXDB_CORS_ORIGINS`, no wildcard. `db/src/main.rs::cors_layer`.
- [x] **Rate limiting** on `_bulk_docs` — resolved: no per-client rate
      limit (trusted LAN). Since v0.1.7 there is a cap on requests in
      progress (`NYXDB_MAX_CONCURRENT_REQUESTS`) and a request timeout
      (`NYXDB_REQUEST_TIMEOUT_SECS`).
- [x] **Credentials** — random per-install, or pinned via
      `NYXDB_USER`/`NYXDB_PASSWORD`. Required on every
      route except `GET /`. `db/src/auth.rs`.
- [x] **Request body size limit** — `DefaultBodyLimit`, 256 MB default
      since v0.1.7 (fits one maximal Offlog doc), override via
      `NYXDB_MAX_BODY_BYTES`; over-limit is `413 too_large`.
- [x] **Cap on concurrent `feed=continuous` connections** — resolved:
      not needed for the trusted-LAN deployment model (`_changes` is
      exempt from the request cap above). Verified correct (not just
      fast) up to 80 concurrent in load testing.
- [x] **Docker image running as root** — fixed: `prod/Dockerfile` now
      creates and runs as a dedicated non-root user.
- [x] **`Credentials` deriving `Debug`** — fixed: manual `Debug` impl
      in `db/src/auth.rs` redacts the password.

## Architecture
- [x] `axum` vs `actix-web` — decided: axum. No reason found to revisit.
- [x] Storage engine — decided: SQLite (since v0.2.0), after measuring
      sled, SQLite and redb side by side (`BENCHMARKS.md`). sled (used up
      to v0.1.8) stopped at a 2021 beta; SQLite is the longest proven and
      fastest at the single writes a syncing app mostly makes. A doc's
      tree and its `_changes` entry are written in one transaction;
      attachment bytes are files, not database values. sled stays only
      to import stores written by v0.1.8 and earlier.
- [x] Hash function for revision ids — decided: SHA-256 truncated.
      Byte-for-byte CouchDB compatibility was never a goal (see
      `USAGE.md` §7) — `new_edits:false` pushes carry the client's own
      hash regardless of algorithm, which is the only path real
      replication uses.
- [x] **Disk size is ~1.29x CouchDB's** (down from 3.5x — see
      `BENCHMARKS.md`). Tried dictionary compression twice, both made
      things worse (details in `changelog.md`). Decided: not worth
      pursuing further — the remaining gap is ~107 bytes/document, well
      under 2MB even at 20,000 documents. Revisit only if real usage
      ever shows otherwise.
- [x] Memory vs. real CouchDB — measured, this server is 2-3x lighter.
      Not a gap.
- [x] Panics on corrupted on-disk data — fixed: `storage.rs` returns
      `StorageResult`/`StorageError` instead of panicking.

## Scope
- [x] Attachments — done, Phase 4. See `USAGE.md`.
- [x] `_session` cookie auth, Mango/`_find` proxying — dropped from
      scope entirely. No concrete need arose during Phases 0–4.
- [x] Discovery/pairing between client and server — decided: out of
      this project's scope. The server only needs a URL and
      credentials; how a specific app obtains those (manual entry, QR
      code, mDNS, whatever) is an app-level concern independent of the
      protocol server. See `MIGRATING.md` for what an integrating app
      actually needs to provide.

## Process
- [x] Differential testing against real CouchDB doesn't need Docker —
      any real CouchDB instance works. `test/differential/run.js`.
