// A client that signs its requests (db/src/devices.rs): what an app has to
// do, with nothing but WebCrypto, so it can be copied into a browser app.

const b64 = (bytes) => btoa(String.fromCharCode(...new Uint8Array(bytes)));
const hex = (bytes) => [...new Uint8Array(bytes)].map((b) => b.toString(16).padStart(2, "0")).join("");
const utf8 = (text) => new TextEncoder().encode(text);

/// A `fetch` that signs as device `id` with its base64 `key`. Corrects a
/// wrong clock from the server's answer, and signs again when a request was
/// sent twice (a browser may repeat one on a connection that just closed).
function signedFetch(id, key, { inner = fetch, clock = Date.now } = {}) {
  let offset = 0;
  const imported = crypto.subtle.importKey("raw", Uint8Array.from(atob(key), (c) => c.charCodeAt(0)), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  async function authorization(url, init) {
    const { pathname, search } = new URL(url);
    const body = init.body == null ? new Uint8Array() : typeof init.body === "string" ? utf8(init.body) : new Uint8Array(await new Response(init.body).arrayBuffer());
    const [ts, nonce, digest] = [clock() + offset, hex(crypto.getRandomValues(new Uint8Array(16))), hex(await crypto.subtle.digest("SHA-256", body))];
    const text = `NyxDB-HMAC\n${(init.method || "GET").toUpperCase()}\n${pathname}${search}\n${ts}\n${nonce}\n${digest}`;
    return `NyxDB-HMAC id=${id},ts=${ts},nonce=${nonce},body=${digest},sig=${b64(await crypto.subtle.sign("HMAC", await imported, utf8(text)))}`;
  }
  return async function (url, init = {}) {
    for (let again = 0; ; again++) {
      const headers = new Headers(init.headers);
      headers.set("Authorization", await authorization(url, init));
      const res = await inner(url, { ...init, headers });
      if (res.status !== 401 || again === 2) return res;
      const why = await res.clone().json().catch(() => ({}));
      if (why.error === "clock") offset = why.time - clock();
      else if (why.error !== "replayed") return res;
    }
  };
}

module.exports = { signedFetch };
