# Contributing to NyxDB

Thanks for looking. Bug reports from real use are the most valuable thing
you can send; fixes and tests are very welcome too.

## Reporting a bug

Open an issue with the version (`curl http://127.0.0.1:5984/` shows it),
your OS, the client (PouchDB version, or which app), what you did, what you
expected, and what happened — ideally with the request and response, or a few
lines that reproduce it. A sync bug is easiest to fix with the documents and
revisions involved (`GET /{db}/{id}?revs=true&open_revs=all`).

Security problems: please don't open an issue — see [SECURITY.md](SECURITY.md).

## Making a change

1. **Read first:** [doc/USAGE.md](doc/USAGE.md) for what the server does,
   [doc/MAINTENANCE.md](doc/MAINTENANCE.md) for how the repo is kept.
2. **Write the test first.** Every fix in this repo comes with a test that
   fails without it and passes with it — and fails again if the fix is
   broken on purpose. HTTP behaviour goes in a suite under `test/`, logic in
   a unit test next to the code.
3. **Run everything** before opening a pull request:

   ```bash
   npm install --prefix test/integration   # once
   node test/run_all.js
   ```

   It builds with zero warnings, runs clippy (pedantic) and the unit tests,
   then every suite against a scratch server. CI runs the same command.
4. **Keep the protocol compatible.** NyxDB's clients are PouchDB and other
   CouchDB-protocol clients in the field; a change to how they talk to the
   server needs a very good reason and a test with a real PouchDB client
   (`test/integration/`).
5. **Update the docs** you touched: `doc/USAGE.md` for behaviour or
   settings, `doc/changelog.md` for anything a user would notice.

## Scope

NyxDB implements CouchDB's replication protocol, not all of CouchDB. Mango,
views, `_session` and clustering are deliberately out of scope
([doc/roadmap.md](doc/roadmap.md)); please open an issue to discuss before
working on anything that large.

## License

By contributing, you agree that your contributions are dual-licensed under
the MIT and Apache 2.0 licenses, like the rest of the project.
