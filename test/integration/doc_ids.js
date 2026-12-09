// `_changes` filtered to a list of doc ids (`filter=_doc_ids`), as CouchDB
// serves it: `POST /{db}/_changes?filter=_doc_ids` with `{"doc_ids": [...]}`
// in the body (what PouchDB sends for `replicate.from(remote, {doc_ids})`),
// or `GET` with `doc_ids` as a JSON array in the query. NyxDB used to
// answer 405 to the POST, so filtered replication failed outright.
//
// Checks, over HTTP: normal, longpoll and continuous feeds return only the
// listed docs; `last_seq` still moves past changes the filter leaves out; a
// filtered longpoll waits for a listed doc instead of waking on any write;
// bad requests and unsupported filters are 400s, never "send everything".
// Then a real PouchDB pulls with `doc_ids`, one-shot and live.
//
// Expects the server running at SERVER_URL (default http://127.0.0.1:8085)
// with NYXDB_USER/NYXDB_PASSWORD matching TEST_USER/TEST_PASSWORD.

const PouchDB = require("./pouchdb");
const { SERVER_URL, AUTH_HEADER, AUTH_OPT, check, finish } = require("../lib/harness.js");

const DB = "docids_" + Date.now();
const url = (path) => `${SERVER_URL}/${DB}${path}`;
const headers = { "Content-Type": "application/json", Authorization: AUTH_HEADER };

async function req(method, path, body) {
  const resp = await fetch(url(path), { method, headers, body: body === undefined ? undefined : typeof body === "string" ? body : JSON.stringify(body) });
  return { status: resp.status, body: await resp.json().catch(() => null) };
}

// Reads a streamed response for up to `ms`.
async function readFor(method, path, body, ms) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), ms);
  const started = Date.now();
  let text = "";
  let ended = false;
  try {
    const resp = await fetch(url(path), { method, headers, body: body && JSON.stringify(body), signal: controller.signal });
    const decoder = new TextDecoder();
    for await (const chunk of resp.body) text += decoder.decode(chunk, { stream: true });
    ended = true;
  } catch (err) {
    if (err.name !== "AbortError") throw err;
  } finally {
    clearTimeout(timer);
  }
  return { text, ended, elapsed: Date.now() - started };
}

const ids = (body) => (body?.results || []).map((r) => r.id).sort().join(",");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitFor(fn, timeoutMs = 8000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    if (await fn()) return true;
    await sleep(100);
  }
  return false;
}

async function main() {
  await req("PUT", "");
  try {
    for (const id of ["a", "b", "c", "d"]) await req("PUT", `/${id}`, { v: 1 });
    const all = await req("GET", "/_changes");
    const want = { doc_ids: ["a", "c", "missing"] };

    const post = await req("POST", "/_changes?filter=_doc_ids", want);
    check("POST _changes?filter=_doc_ids returns only the listed docs", post.status === 200 && ids(post.body) === "a,c", `${post.status} ${JSON.stringify(post.body)}`);
    check("its last_seq still covers the docs it left out", post.body?.last_seq === all.body.last_seq, `${post.body?.last_seq} vs ${all.body.last_seq}`);

    const get = await req("GET", `/_changes?filter=_doc_ids&doc_ids=${encodeURIComponent(JSON.stringify(["b", "d"]))}`);
    check("GET with doc_ids in the query filters the same way", get.status === 200 && ids(get.body) === "b,d", `${get.status} ${JSON.stringify(get.body)}`);

    const limited = await req("POST", "/_changes?filter=_doc_ids&limit=1", want);
    check("limit counts filtered rows, and last_seq stops at the last one returned", ids(limited.body) === "a" && limited.body.last_seq === limited.body.results[0].seq, JSON.stringify(limited.body));

    const plain = await req("POST", "/_changes", {});
    check("POST without a filter is the whole feed", plain.status === 200 && ids(plain.body) === "a,b,c,d", JSON.stringify(plain.body));

    for (const [label, path, body] of [
      ["an unsupported filter", "/_changes?filter=app/by_type", {}],
      ["_selector (not supported)", "/_changes?filter=_selector", { selector: {} }],
      ["filter=_doc_ids without doc_ids", "/_changes?filter=_doc_ids", {}],
      ["doc_ids that isn't an array", "/_changes?filter=_doc_ids", { doc_ids: "a" }],
      ["doc_ids with a non-string", "/_changes?filter=_doc_ids", { doc_ids: ["a", 1] }],
      ["a body that isn't JSON", "/_changes?filter=_doc_ids", "{not json"],
    ]) {
      const r = await req("POST", path, body);
      check(`${label} is a 400 with a JSON reason`, r.status === 400 && r.body?.error === "bad_request", `${r.status} ${JSON.stringify(r.body)}`);
    }

    // Longpoll: a write to an unlisted doc must not end it; a listed one must.
    const since = all.body.last_seq;
    const pending = readFor("POST", `/_changes?filter=_doc_ids&feed=longpoll&since=${since}&timeout=5000`, want, 8000);
    await sleep(300);
    await req("PUT", "/b", { _rev: (await req("GET", "/b")).body._rev, v: 2 });
    await sleep(500);
    await req("PUT", "/c", { _rev: (await req("GET", "/c")).body._rev, v: 2 });
    const lp = await pending;
    let lpBody = null;
    try {
      lpBody = JSON.parse(lp.text);
    } catch {}
    check(
      "filtered longpoll ignores an unlisted doc and wakes for a listed one",
      lp.ended && ids(lpBody) === "c" && lp.elapsed >= 700 && lp.elapsed < 3000,
      `elapsed=${lp.elapsed}ms ${lp.text}`
    );

    const hb = readFor("POST", `/_changes?filter=_doc_ids&feed=longpoll&since=${lpBody?.last_seq}&heartbeat=200`, want, 6000);
    await sleep(300);
    await req("PUT", "/d", { _rev: (await req("GET", "/d")).body._rev, v: 2 });
    await sleep(500);
    await req("PUT", "/a", { _rev: (await req("GET", "/a")).body._rev, v: 2 });
    const hbResult = await hb;
    let hbBody = null;
    try {
      hbBody = JSON.parse(hbResult.text);
    } catch {}
    check("the same with a heartbeat: newlines, then only the listed doc", hbResult.ended && hbResult.text.startsWith("\n") && ids(hbBody) === "a", JSON.stringify(hbResult.text.slice(0, 300)));

    // Continuous: catch-up and live rows both filtered.
    const contP = readFor("POST", "/_changes?filter=_doc_ids&feed=continuous", want, 1500);
    await sleep(400);
    await req("PUT", "/b", { _rev: (await req("GET", "/b")).body._rev, v: 3 });
    await req("PUT", "/missing", { v: 1 });
    const cont = await contP;
    const rows = cont.text.split("\n").filter((l) => l.trim()).map((l) => JSON.parse(l).id);
    // In seq order: c and a were edited (in that order) by the longpoll checks above.
    check("continuous sends only listed docs, catch-up and live, in seq order", rows.join(",") === "c,a,missing", JSON.stringify(rows));

    // Real PouchDB.
    const remote = new PouchDB(url(""), AUTH_OPT);
    const local = new PouchDB("docids_local_" + Date.now());
    try {
      await local.replicate.from(remote, { doc_ids: ["a", "c"] });
      const got = (await local.allDocs()).rows.map((r) => r.id).join(",");
      check("PouchDB replicate.from with doc_ids pulls exactly those docs", got === "a,c", got);

      const live = local.replicate.from(remote, { doc_ids: ["a", "c", "e"], live: true, retry: true });
      await req("PUT", "/e", { v: 1 });
      await req("PUT", "/f", { v: 1 });
      const arrived = await waitFor(async () => (await local.get("e").catch(() => null)) !== null);
      await sleep(500);
      live.cancel();
      const after = (await local.allDocs()).rows.map((r) => r.id).join(",");
      check("live doc_ids replication brings the new listed doc and nothing else", arrived && after === "a,c,e", after);
    } finally {
      await local.destroy().catch(() => {});
    }
  } finally {
    await req("DELETE", "");
  }
  finish("_changes with filter=_doc_ids works like CouchDB, for HTTP clients and PouchDB");
}

main().catch((err) => {
  console.error("ERROR:", err.stack || err);
  process.exit(1);
});
