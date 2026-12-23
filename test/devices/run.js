// A login per device (db/src/devices.rs): requests signed with a key that is
// never sent, a removed device cut off at once, and NYXDB_BASIC_AUTH=local.
// Owns its server (port 8293, on every address, so 127.0.0.1 is "this
// computer" and this machine's own network address is "the network").

const os = require("node:os");
const http = require("node:http");
const { check, finish, sleep, spawnServer } = require("../lib/harness.js");
const { signedFetch } = require("../lib/signed.js");

const PORT = Number(process.env.DEVICES_PORT || 8293);
const LAN = Object.values(os.networkInterfaces()).flat().find((a) => a.family === "IPv4" && !a.internal)?.address;

async function main() {
  const env = { NYXDB_ADDR: `0.0.0.0:${PORT}`, NYXDB_BASIC_AUTH: "local" };
  let server = await spawnServer({ port: PORT, user: "a", password: "secret-pass", env });
  const { url, auth, dataDir } = server;
  const admin = (path, init = {}) => fetch(url + path, { ...init, headers: { Authorization: auth, "Content-Type": "application/json" } });
  const add = async (id, name) => (await (await admin(`/_devices/${id}`, { method: "PUT", body: JSON.stringify({ name }) })).json()).key;
  const list = async () => (await (await admin("/_devices")).json()).devices;
  try {
    await admin("/db", { method: "PUT" });
    const key = await add("phone", "My phone");
    check("a new device gets a 32-byte key", Buffer.from(key || "", "base64").length === 32, String(key));

    // Everything a phone sends is kept, to look for secrets in it.
    const sent = [];
    const phone = signedFetch("phone", key, { inner: (u, i) => (sent.push([u, i]), fetch(u, i)) });
    const json = { "Content-Type": "application/json" };
    const put = await phone(`${url}/db/doc%201`, { method: "PUT", body: '{"é":1}', headers: json });
    const got = await phone(`${url}/db/doc%201/`); // PouchDB's trailing slash
    check("signed reads and writes work, with odd ids and a trailing slash", put.ok && (await got.json())["é"] === 1, `${put.status} ${got.status}`);
    const photo = await phone(`${url}/db/doc%201/a.jpg?rev=${(await put.json()).rev}`, { method: "PUT", body: new Uint8Array(300000).fill(7), headers: { "Content-Type": "image/jpeg" } });
    check("so does a photo", photo.ok, String(photo.status));
    check("the key is in nothing that was sent", !JSON.stringify(sent.map(([u, i]) => [u, [...i.headers]])).includes(key));

    // Someone who recorded a request.
    const [seenUrl, seen] = sent.find(([, i]) => i.method === "PUT");
    const replay = await fetch(seenUrl, seen);
    check("the same request a second time is refused", replay.status === 401 && (await replay.json()).error === "replayed", String(replay.status));
    const auth1 = seen.headers.get("Authorization");
    const tries = {
      "with another body": [seenUrl, { ...seen, body: '{"é":2}' }],
      "for another document": [`${url}/db/other`, seen],
      "as a delete": [seenUrl, { method: "DELETE", headers: seen.headers }],
      "with a wrong key": [`${url}/db`, { headers: { Authorization: auth1.replace(/sig=.*/, "sig=" + Buffer.alloc(32).toString("base64")) } }],
      "malformed": [`${url}/db`, { headers: { Authorization: "NyxDB-HMAC id=phone" } }],
    };
    for (const [how, [u, init]] of Object.entries(tries)) check(`a recorded request ${how} is refused`, (await fetch(u, init)).status === 401);
    // Signed for one body, never seen by the server, sent with another.
    let swapped = 0;
    await signedFetch("phone", key, { inner: async (u, i) => { const r = await fetch(u, { ...i, body: '{"evil":1}' }); swapped = r.status; return r; } })(`${url}/db/swap`, { method: "PUT", body: "{}", headers: json });
    check("a body changed on the way is refused, and not stored", swapped === 401 && (await admin("/db/swap")).status === 404, String(swapped));

    for (const [name, off] of [["an hour behind", -3600e3], ["a day ahead", 86400e3]]) {
      const wrong = signedFetch("phone", key, { clock: () => Date.now() + off });
      check(`a phone whose clock is ${name} still gets in`, (await wrong(`${url}/db`)).status === 200);
    }

    const forbidden = await Promise.all([
      phone(`${url}/_devices`), phone(`${url}/_devices/tablet`, { method: "PUT", body: "{}" }), phone(`${url}/db`, { method: "DELETE" }), phone(`${url}/newdb`, { method: "PUT" }), phone(`${url}/db/`, { method: "DELETE" }),
    ]);
    check("a device can't manage devices or databases", forbidden.every((r) => r.status === 403), forbidden.map((r) => r.status).join(" "));

    if (LAN) {
      const net = `http://${LAN}:${PORT}`;
      check("NYXDB_BASIC_AUTH=local: the password works here and not from the network", (await admin("/db")).status === 200 && (await fetch(`${net}/db`, { headers: { Authorization: auth } })).status === 401);
      check("a signature works from the network", (await phone(`${net}/db`)).status === 200);
    } else console.log("(no network address here: skipped the checks from the network)");

    // Removed while connected: its live feed ends at once.
    let feedEnded = null;
    const at = Date.now();
    let signedHeader;
    await signedFetch("phone", key, { inner: async (_u, i) => ((signedHeader = i.headers.get("Authorization")), new Response("{}")) })(`${url}/db/_changes?feed=continuous&since=now&heartbeat=1000`);
    await new Promise((resolve, reject) => http.get(`${url}/db/_changes?feed=continuous&since=now&heartbeat=1000`, { agent: false, headers: { Authorization: signedHeader } }, (r) => { r.on("data", () => {}); r.on("close", () => (feedEnded = Date.now())); r.on("error", () => {}); r.statusCode === 200 ? resolve() : reject(new Error("feed " + r.statusCode)); }).on("error", reject));
    const [before] = await list();
    check("the list shows it connected, by name, without its key", before.connected && before.name === "My phone" && Math.abs(before.last_seen - at) < 60000 && !JSON.stringify(before).includes(key), JSON.stringify(before));
    const removed = Date.now();
    await admin("/_devices/phone", { method: "DELETE" });
    await sleep(500);
    check("removing it ends its live feed at once", feedEnded !== null && feedEnded - removed < 500, String(feedEnded && feedEnded - removed));
    check("and its key stops working", (await phone(`${url}/db`)).status === 401 && (await list()).length === 0);

    // Kept across a restart; a request recorded before it doesn't work after.
    const tablet = await add("tablet", "Tablet");
    let recorded;
    await signedFetch("tablet", tablet, { inner: async (u, i) => { recorded = [u, i]; return fetch(u, i); } })(`${url}/db`);
    await server.stop({ keepData: true });
    server = await spawnServer({ port: PORT, user: "a", password: "secret-pass", env, dataDir });
    check("a request recorded before a restart is refused after it", (await fetch(...recorded)).status === 401);
    check("a device's login survives a restart", (await signedFetch("tablet", tablet)(`${url}/db`)).status === 200);
    await server.stop({ keepData: true });
    server = await spawnServer({ port: PORT, user: "a", password: "secret-pass", env: { ...env, NYXDB_BASIC_AUTH: "all" }, dataDir });
    if (LAN) {
      const from = (path) => fetch(`http://${LAN}:${PORT}${path}`, { headers: { Authorization: auth } });
      check("by default the password works from the network, but never for managing devices", (await from("/db")).status === 200 && (await from("/_devices")).status === 403);
    }
  } finally {
    await server.stop();
  }
  finish("Device logins hold");
}

main().catch((err) => {
  console.error("ERROR:", err.stack || err);
  process.exit(1);
});
