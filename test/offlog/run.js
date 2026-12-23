// Two devices the way Offlog (github.com/hrach-gevorgyan/offlog) uses
// NyxDB, with real PouchDB 9: every document and photo sealed before it
// leaves, ids that say nothing, one signed login per device, live sync both
// ways, a phone that leaves and comes back, History removed after months, and
// a new phone paired with an old database. Owns its server (port 8296).
//
// If this fails, a change here would break Offlog's sync.

process.env.POUCHDB = "9";

// PouchDB 9.0.0's replicate() calls `src.info().then(...)` after each batch
// only to update its progress counter, with no catch (pouchdb9/lib/index.js,
// "src.info().then"). If the server is unreachable right then, Node gets an
// unhandled rejection and exits; a browser only logs it. On CI that hit the
// deliberate restart below about 3 runs in 4. That one case, a refused
// connection from that info() while the server is down on purpose, is
// ignored; any other unhandled rejection still fails the suite. Each fetch
// remembers where it started, so the case can be told apart.
let serverDown = false;
{
  const realFetch = globalThis.fetch;
  globalThis.fetch = function tracedFetch(...args) {
    const startedAt = new Error("fetch started").stack;
    return realFetch.apply(this, args).catch((err) => {
      err.startedAt = startedAt;
      throw err;
    });
  };
  process.on("unhandledRejection", (err) => {
    const pouchProgressInfo = /HttpPouch\.api\._info/.test(err?.startedAt ?? "") && err?.cause?.code === "ECONNREFUSED";
    if (serverDown && pouchProgressInfo) return;
    console.error(`UNHANDLED REJECTION: ${err?.message} ${err?.cause?.code ?? ""}`);
    console.error("STARTED AT:", err?.startedAt ?? "(not a fetch)");
    console.error("REJECTION STACK:", err?.stack);
    process.exit(1);
  });
}

const crypto = require("node:crypto");
const PouchDB = require("../integration/pouchdb.js");
const { check, finish, sleep, spawnServer } = require("../lib/harness.js");
const { signedFetch } = require("../lib/signed.js");

const PORT = Number(process.env.OFFLOG_PORT || 8296);
const OLD = Number(process.env.OFFLOG_DELETED || 5000);
const DB = "offlog-e-0123456789abcdef";
const sid = (i) => "x:" + crypto.createHash("sha256").update("id" + i).digest("base64url");
const sealed = (bytes = 450) => crypto.randomBytes(bytes).toString("base64");

async function until(what, test, ms = 15000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await test()) return check(what, true);
    await sleep(50);
  }
  check(what, false, `not within ${ms / 1000} s`);
}

async function main() {
  const start = (dataDir) => spawnServer({ port: PORT, user: "offlog", password: "pw", dataDir });
  let server = await start();
  const { url, auth, dataDir } = server;
  const admin = (path, method = "GET", body) => fetch(`${url}/${path}`, { method, headers: { Authorization: auth, "Content-Type": "application/json" }, body: body && JSON.stringify(body) }).then((r) => r.json());
  const open = [];
  const device = async (id, change = (u) => u) => {
    const { key } = await admin(`_devices/${id}`, "PUT", { name: id });
    const sign = signedFetch(id, key);
    let requests = 0;
    const remote = new PouchDB(`${url}/${DB}`, { skip_setup: true, fetch: async (u, i) => {
      requests++;
      const res = await sign(change(u), i);
      res.blob = async () => Buffer.from(await res.arrayBuffer()); // PouchDB in Node stores a Buffer
      return res;
    } });
    const local = new PouchDB(`offlog_${id}`, { auto_compaction: true });
    open.push(local);
    return { local, remote, requests: () => requests };
  };
  const live = (d) => d.local.sync(d.remote, { live: true, retry: true, back_off_function: () => 200, pull: { batch_size: 250 } }).on("error", () => {});
  try {
    await admin(DB, "PUT");
    const [pc, phone] = [await device("pc"), await device("phone")];
    let [a, b] = [live(pc), live(phone)];

    await pc.local.put({ _id: sid(1), e: sealed() });
    await until("a task made on the PC reaches the phone", () => phone.local.get(sid(1)).then(() => true, () => false));
    const photo = crypto.randomBytes(3e6);
    await phone.local.put({ _id: sid(2), e: sealed(), _attachments: { "att:1": { content_type: "application/octet-stream", data: photo } } });
    await until("a photo taken on the phone reaches the PC whole", () => pc.local.getAttachment(sid(2), "att:1").then((x) => photo.equals(x), () => false));

    // Away: both sides change the same task and others; the server restarts.
    b.cancel();
    const edit = async (d, i, e) => d.local.put({ ...(await d.local.get(sid(i))), e });
    await edit(pc, 1, "edited on the pc");
    await edit(phone, 1, "edited on the phone");
    await phone.local.put({ _id: sid(3), e: sealed() });
    await pc.local.remove(await pc.local.get(sid(2)));
    serverDown = true;
    await server.stop({ keepData: true });
    await sleep(600);
    server = await start(dataDir);
    serverDown = false;
    b = live(phone);
    await until("back home, the phone's new task reaches the PC by itself", () => pc.local.get(sid(3)).then(() => true, () => false));
    await until("and the PC's deletion reaches the phone", () => phone.local.get(sid(2)).then(() => false, (e) => e.reason === "deleted"));
    await until("the task both changed is the same on both, with the other version kept", async () => {
      const [x, y] = await Promise.all([pc, phone].map((d) => d.local.get(sid(1), { conflicts: true })));
      return x.e === y.e && x._conflicts?.length === 1 && y._conflicts?.[0] === x._conflicts[0];
    });
    a.cancel();
    b.cancel();

    // Years of History, removed; then a new phone.
    for (let n = 0; n < OLD; n += 500) {
      const rows = await admin(`${DB}/_bulk_docs`, "POST", { docs: Array.from({ length: 500 }, (_, i) => ({ _id: sid(`log${n + i}`), e: sealed(60) })) });
      await admin(`${DB}/_bulk_docs`, "POST", { docs: rows.map((r) => ({ _id: r.id, _rev: r.rev, _deleted: true })) });
    }
    const plain = await device("slow");
    await plain.local.replicate.from(plain.remote, { batch_size: 250 });

    const { update_seq } = await admin(DB);
    let during = false;
    const quick = await device("quick", (u) => (u.includes("/_changes?") ? `${u}&skip_deleted_to=${update_seq}` : u));
    // Something is deleted while the new phone is still downloading.
    await admin(`${DB}/_bulk_docs`, "POST", { docs: [{ _id: sid("late"), e: sealed() }] });
    await quick.local.replicate.from(quick.remote, { batch_size: 250 }).on("change", () => (during = true));
    const late = await admin(`${DB}/${sid("late")}`);
    await admin(`${DB}/_bulk_docs`, "POST", { docs: [{ ...late, _deleted: true }] });
    await quick.local.replicate.from(quick.remote, { batch_size: 250 });
    const docs = async (d) => JSON.stringify((await d.local.allDocs()).rows.map((r) => [r.id, r.value.rev]));
    await plain.local.replicate.from(plain.remote);
    check("a new phone that skips old deletions ends up with the same tasks", during && (await docs(quick)) === (await docs(plain)), `${await docs(quick)} / ${await docs(plain)}`);
    check(`and asks far less (${quick.requests()} requests, not ${plain.requests()})`, quick.requests() * 3 < plain.requests());
    check("a deletion after it was empty still arrives", (await quick.local.get(sid("late")).catch((e) => e.reason)) === "deleted");
  } finally {
    await Promise.all(open.map((db) => db.destroy().catch(() => {})));
    await server.stop();
  }
  finish("NyxDB serves Offlog the way Offlog uses it");
}

main().catch((err) => {
  console.error("ERROR:", err.stack || err);
  process.exit(1);
});
