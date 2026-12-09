// Upgrading from v0.1.8, which kept everything in sled, copies it into
// SQLite on the first start. Killed at any point, over and over, the copy
// must end complete: every doc and revision, conflicts, deletions, `_local`
// checkpoints, attachments, and the server id (phones know it by that).
//
// Needs NYXDB_OLD_BIN (v0.1.8; test/run_all.js builds it). Port 8288.

const { spawn } = require("node:child_process");
const crypto = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const { BIN, check, finish, removeDir, sleep, spawnServer } = require("../lib/harness.js");

const PORT = 8288;
const OLD_BIN = process.env.NYXDB_OLD_BIN;
const DOCS = Number(process.env.UPGRADE_DOCS || 12000);
const hash = (s) => crypto.createHash("md5").update(String(s)).digest("hex");

async function call(server, method, p, body) {
  const r = await fetch(server.url + p, { method, headers: { Authorization: server.auth, "Content-Type": "application/json" }, body: body && JSON.stringify(body) });
  if (!r.ok) throw new Error(`${method} ${p}: ${r.status} ${await r.text()}`);
  return r.json();
}

/// Everything a client can see, in one comparable value.
async function snapshot(server) {
  const docs = await call(server, "GET", "/up/_all_docs?include_docs=true");
  const changes = await call(server, "GET", "/up/_changes?since=0&style=all_docs");
  return {
    uuid: (await call(server, "GET", "/")).uuid,
    info: { ...(await call(server, "GET", "/up")), update_seq: undefined },
    docs: docs.rows,
    changes: changes.results.map((c) => JSON.stringify([c.seq, c.id, !!c.deleted, c.changes.map((x) => x.rev).sort()])),
    conflict: await call(server, "GET", "/up/conflicted?conflicts=true&revs=true"),
    local: await call(server, "GET", "/up/_local/checkpoint"),
    attachment: (await call(server, "GET", "/up/photo?attachments=true"))._attachments["a.bin"].data,
    lastSeq: changes.last_seq,
  };
}

async function main() {
  if (!OLD_BIN || !fs.existsSync(OLD_BIN)) throw new Error(`set NYXDB_OLD_BIN to a v0.1.8 binary (got ${OLD_BIN})`);
  const old = await spawnServer({ port: PORT, bin: OLD_BIN });
  const dir = old.dataDir;
  try {
    await call(old, "PUT", "/up");
    for (let i = 0; i < DOCS; i += 500) {
      const docs = Array.from({ length: Math.min(500, DOCS - i) }, (_, k) => ({
        _id: `d${i + k}`, _rev: `1-${hash(i + k)}`, _revisions: { start: 1, ids: [hash(i + k)] }, _deleted: (i + k) % 11 === 0 || undefined,
        text: (i + k) % 2 ? crypto.randomBytes(600).toString("base64") : "plain words ".repeat(60),
      }));
      await call(old, "POST", "/up/_bulk_docs", { new_edits: false, docs });
    }
    for (const c of ["b", "c"]) await call(old, "POST", "/up/_bulk_docs", { new_edits: false, docs: [{ _id: "conflicted", _rev: `2-${hash(c)}`, _revisions: { start: 2, ids: [hash(c), hash("a")] }, c }] });
    await call(old, "PUT", "/up/_local/checkpoint", { last_seq: 42 });
    await call(old, "PUT", "/up/photo", { _attachments: { "a.bin": { content_type: "application/octet-stream", data: crypto.randomBytes(50000).toString("base64") } } });
    const before = await snapshot(old);
    await old.stop({ keepData: true });

    // Killed later and later, until one start gets through.
    // Including right while sled writes a snapshot: it leaves this behind,
    // and v0.1.8 could then never open the store again.
    fs.writeFileSync(path.join(dir, "snap.0000000000FFFFFF.generating"), "");
    let kills = 0, duringCopy = 0;
    for (let wait = 15; ; wait += 15) {
      const child = spawn(BIN, [], { env: { ...process.env, NYXDB_USER: "test", NYXDB_PASSWORD: "test-pass", NYXDB_DATA: dir, NYXDB_ADDR: `127.0.0.1:${PORT}`, RUST_LOG: "info" }, stdio: "ignore" });
      const exited = new Promise((r) => child.once("exit", r));
      let gaveUp = null;
      child.once("exit", (code) => (gaveUp ??= code));
      await sleep(wait);
      if (gaveUp !== null) throw new Error(`the server gave up by itself (exit ${gaveUp}) after ${kills} kills; its data is in ${dir}`);
      const copying = fs.existsSync(path.join(dir, "importing.sqlite"));
      gaveUp = -1;
      child.kill("SIGKILL");
      await exited;
      kills++;
      if (copying) duringCopy++;
      if (fs.existsSync(path.join(dir, "nyxdb.sqlite")) || wait > 6000) break;
    }
    check(`killed ${kills} times, at least 3 of them mid-copy`, duringCopy >= 3, `${duringCopy} mid-copy`);

    const now = await spawnServer({ port: PORT, dataDir: dir });
    const after = await snapshot(now);
    for (const key of Object.keys(before)) check(`${key} is the same after the upgrade`, JSON.stringify(after[key]) === JSON.stringify(before[key]));
    check("the old store is kept as sled-backup, and only there", fs.existsSync(path.join(dir, "sled-backup", "conf")) && !fs.existsSync(path.join(dir, "conf")));
    await call(now, "PUT", "/up/new", { n: 1 });
    const later = await call(now, "GET", `/up/_changes?since=${before.lastSeq}`);
    check("a client resuming from its old checkpoint gets exactly the new write", later.results.length === 1 && later.results[0].id === "new", JSON.stringify(later).slice(0, 200));
    const withNew = await snapshot(now);
    await now.stop({ keepData: true });

    // Restarts after the upgrade: no second import, nothing lost or changed,
    // and the sled backup left alone.
    const listing = (d) => fs.readdirSync(d).sort().map((f) => `${f}:${fs.statSync(path.join(d, f)).size}`).join(",");
    const backupBefore = listing(path.join(dir, "sled-backup"));
    for (const n of [1, 2]) {
      const again = await spawnServer({ port: PORT, dataDir: dir });
      const same = await snapshot(again);
      await again.stop({ keepData: true });
      check(`restart ${n} after the upgrade: everything is as it was, the new write included`, JSON.stringify(same) === JSON.stringify(withNew));
    }
    check("the sled backup is left untouched by later starts", listing(path.join(dir, "sled-backup")) === backupBefore);
    removeDir(dir);
  } finally {
    await old.stop({ keepData: true });
  }
  finish("The sled store survives its upgrade whole");
}

main().catch((err) => {
  console.error("ERROR:", err.stack || err);
  process.exit(1);
});
