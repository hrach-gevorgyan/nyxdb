# Security Policy

## Supported versions

NyxDB is a young, single-maintainer project. Security fixes go into the
latest release only; there are no backports.

| Version | Supported |
|---|---|
| Latest `v0.2.x` | ✅ |
| `v0.1.x` and older | ❌ — upgrade; a v0.1.x store is converted automatically on the first start |

## Reporting a vulnerability

Please **don't open a public issue** for a security problem; report it
privately first, so there's time to fix it before the details are public.

- **Preferred:** GitHub's
  [private vulnerability reporting](https://github.com/hrach-gevorgyan/nyxdb/security/advisories/new)
  (Security tab → "Report a vulnerability").
- **Otherwise:** email **hrach.gevorgyan@yandex.com**.

Please include what the problem is and where (endpoint, file, dependency),
how to reproduce it, and what you think the impact is. You should hear back
within a few days. This is a personal project, not a company with an SLA —
thank you for your patience and for reporting responsibly.

## Scope

- The server (`db/`): authentication, request handling, storage, the
  replication protocol.
- The Docker files (`prod/`) and the release workflows (`.github/`).
- Dependencies in `Cargo.lock`, and the test-only `package-lock.json`
  files under `test/` (these never ship).

## Dependencies

`cargo audit --deny warnings` runs in CI on every push. A few advisories
are accepted, each with its reason, in [`.cargo/audit.toml`](.cargo/audit.toml):
they all reach NyxDB only through `sled`, which is kept solely for the
one-time import of stores written by v0.1.8 and earlier, reads only the
user's own local files, and will be removed in a later version. Anything
not listed there fails the build. `npm audit` covers the test clients.

The project's own review of correctness, security and stability is in
[doc/AUDIT.md](doc/AUDIT.md).

## Deploying safely

- **NyxDB speaks plain HTTP**, and HTTP Basic auth sends the password with
  every request. Run it on a trusted network (home LAN, VPN), or put a TLS
  reverse proxy in front before exposing it to the internet; see
  [prod/README.md](prod/README.md). Running it on the open internet without
  TLS is a configuration problem rather than a vulnerability — but if you
  think the guidance itself has a gap, please report that too.
- **Give each device its own login** where the client supports it: its key
  is never sent, and a lost device can be cut off alone. Then set
  `NYXDB_BASIC_AUTH=local`, so the password no longer works from the network
  (see [doc/USAGE.md](doc/USAGE.md#devices-and-signed-requests)).
- **Credentials:** set `NYXDB_USER`/`NYXDB_PASSWORD`, or let NyxDB generate
  a password into `<data>/credentials.json` (created with owner-only
  permissions on Unix). Keep that file out of version control.
- **Limits that are on by default:** a request body limit, request and
  header timeouts, an idle-connection timeout, a cap on open connections
  and on requests in progress (see [doc/USAGE.md](doc/USAGE.md#3-configuration)).
- **CORS** is off unless `NYXDB_CORS_ORIGINS` lists the allowed origins
  (never a wildcard).
