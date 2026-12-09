// Generates the README images as SVG, in a light and a dark version each
// (the README picks one with <picture> and prefers-color-scheme):
//
//   banner-{light,dark}.svg        name, tagline, what it is
//   how-it-works-{light,dark}.svg  clients <-> NyxDB <-> SQLite + files
//   benchmarks-{light,dark}.svg    NyxDB vs CouchDB, small multiples
//
//   node doc/assets/generate.js
//
// Benchmark numbers come from doc/BENCHMARKS.md (same machine; NyxDB v0.2.0
// on SQLite measured 2026-12-08, median of 9; CouchDB 3.5.2 measured
// 2026-10-11, median of 3). Update BENCHMARKS first, then the numbers here.
// Chart colours: categorical slots 1-2 of the reference palette, validated
// for colour-blind separation and contrast on both surfaces.

const fs = require("node:fs");
const path = require("node:path");

const THEMES = {
  light: {
    page: "#ffffff", panel: "#f6f8fa", border: "#d0d7de", ink: "#1f2328", muted: "#59636e",
    grid: "#e7e7e7", axis: "#c2c2c2", brand: "#7c3aed", brandSoft: "#ede9fe", nyx: "#257de0", couch: "#f47230", arrow: "#8c959f",
  },
  dark: {
    page: "#0d1117", panel: "#161b22", border: "#30363d", ink: "#e6edf3", muted: "#9198a1",
    grid: "#262c34", axis: "#3d444d", brand: "#a78bfa", brandSoft: "#2e1f5e", nyx: "#338ced", couch: "#e76624", arrow: "#6e7681",
  },
};

const FONT = `font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif"`;
const MONO = `font-family="ui-monospace, SFMono-Regular, 'SF Mono', Menlo, Consolas, monospace"`;
const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

function svg(width, height, title, body, t, radius = 16) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img" aria-labelledby="t">
<title id="t">${esc(title)}</title>
<rect width="${width}" height="${height}" rx="${radius}" fill="${t.page}"/>
${body}
</svg>
`;
}

/// The NyxDB mark: a white crescent (Nyx, goddess of the night) and two
/// stars on a violet tile. The crescent is cut with a mask, so the mark
/// looks the same on any background.
function mark(x, y, size) {
  const s = size / 100;
  const id = `m${size}`;
  return `<g transform="translate(${x} ${y}) scale(${s})">
  <defs>
    <linearGradient id="g${id}" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#a78bfa"/><stop offset="1" stop-color="#5b21b6"/></linearGradient>
    <mask id="c${id}"><rect width="100" height="100" fill="#fff"/><circle cx="60" cy="38" r="27" fill="#000"/></mask>
  </defs>
  <rect width="100" height="100" rx="26" fill="url(#g${id})"/>
  <circle cx="46" cy="54" r="30" fill="#fff" mask="url(#c${id})"/>
  <path d="M74 60 l3 8 l8 3 l-8 3 l-3 8 l-3 -8 l-8 -3 l8 -3 z" fill="#fff"/>
  <circle cx="80" cy="24" r="3.5" fill="#fff" opacity="0.85"/>
</g>`;
}

function banner(t) {
  const W = 1280, H = 300;
  const chips = ["Single small binary", "SQLite storage", "PouchDB compatible", "Windows · Linux · Docker"];
  let cx = 300;
  const chipSvg = chips
    .map((c) => {
      const w = 22 + c.length * 8.6;
      const out = `<rect x="${cx}" y="206" width="${w}" height="34" rx="17" fill="${t.brandSoft}"/><text x="${cx + w / 2}" y="228" text-anchor="middle" font-size="15" fill="${t.brand}" font-weight="600" ${FONT}>${esc(c)}</text>`;
      cx += w + 12;
      return out;
    })
    .join("\n");
  const body = `${mark(84, 70, 160)}
<text x="300" y="118" font-size="72" font-weight="800" fill="${t.ink}" ${FONT}>NyxDB</text>
<text x="302" y="160" font-size="26" fill="${t.ink}" ${FONT}>CouchDB's replication protocol, rewritten in Rust.</text>
<text x="302" y="190" font-size="18" fill="${t.muted}" ${FONT}>A small, self-hosted sync server for PouchDB and any CouchDB-protocol client.</text>
${chipSvg}`;
  return svg(W, H, "NyxDB — CouchDB's replication protocol, rewritten in Rust", body, t);
}

function box(x, y, w, h, t, { fill = t.panel, stroke = t.border, strong = false } = {}) {
  return `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="12" fill="${fill}" stroke="${strong ? t.brand : stroke}" stroke-width="${strong ? 2.5 : 1.5}"/>`;
}

function arrow(x1, y1, x2, y2, t, both = true) {
  return `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="${t.arrow}" stroke-width="2.5" marker-end="url(#ah)"${both ? ` marker-start="url(#ah)"` : ""}/>`;
}

function howItWorks(t) {
  const W = 1280, H = 520;
  const defs = `<defs><marker id="ah" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="${t.arrow}"/></marker></defs>`;
  const clients = [
    ["Phone", "PouchDB in an app or WebView"],
    ["Desktop", "PouchDB, Electron, WebView2"],
    ["Anything else", "any CouchDB-protocol client"],
  ];
  const clientSvg = clients
    .map(([name, sub], i) => {
      const y = 92 + i * 128;
      return `${box(40, y, 270, 96, t)}
<text x="64" y="${y + 42}" font-size="22" font-weight="700" fill="${t.ink}" ${FONT}>${esc(name)}</text>
<text x="64" y="${y + 70}" font-size="15" fill="${t.muted}" ${FONT}>${esc(sub)}</text>
${arrow(318, y + 48, 452, y + 48, t)}`;
    })
    .join("\n");
  const inside = ["Revision trees & conflict detection", "Live _changes (longpoll, continuous)", "_bulk_docs · _bulk_get · _revs_diff", "Basic auth · request & connection limits"];
  const insideSvg = inside
    .map((line, i) => `<circle cx="${500}" cy="${206 + i * 38}" r="4" fill="${t.brand}"/><text x="${514}" y="${212 + i * 38}" font-size="16" fill="${t.ink}" ${FONT}>${esc(line)}</text>`)
    .join("\n");
  const body = `${defs}
<text x="40" y="52" font-size="24" font-weight="700" fill="${t.ink}" ${FONT}>How it works</text>
<text x="40" y="76" font-size="15" fill="${t.muted}" ${FONT}>Clients replicate over HTTP with the CouchDB protocol; NyxDB keeps every revision and stores it durably.</text>
${clientSvg}
${box(460, 110, 380, 300, t, { strong: true })}
${mark(484, 128, 48)}
<text x="546" y="162" font-size="28" font-weight="800" fill="${t.ink}" ${FONT}>NyxDB</text>
${insideSvg}
<text x="482" y="392" font-size="13" fill="${t.muted}" ${MONO}>one binary · HTTP · default port 5984</text>
${arrow(848, 200, 958, 170, t)}
${arrow(848, 320, 958, 350, t)}
${box(966, 110, 274, 120, t)}
<text x="990" y="150" font-size="20" font-weight="700" fill="${t.ink}" ${FONT}>nyxdb.sqlite</text>
<text x="990" y="178" font-size="15" fill="${t.muted}" ${FONT}>docs, revisions, changes</text>
<text x="990" y="202" font-size="15" fill="${t.muted}" ${FONT}>on disk before each reply</text>
${box(966, 290, 274, 120, t)}
<text x="990" y="330" font-size="20" font-weight="700" fill="${t.ink}" ${FONT}>att/&lt;db&gt;/&lt;sha256&gt;</text>
<text x="990" y="358" font-size="15" fill="${t.muted}" ${FONT}>attachments as plain files,</text>
<text x="990" y="382" font-size="15" fill="${t.muted}" ${FONT}>stored once, swept when unused</text>
<text x="40" y="470" font-size="14" fill="${t.muted}" ${FONT}>Data directory: NYXDB_DATA (default ./data). Old sled stores (v0.1.8 and earlier) are upgraded on first start.</text>`;
  return svg(W, H, "How NyxDB works: clients replicate over the CouchDB protocol; NyxDB stores data in SQLite and attachment files", body, t);
}

/// Square logo.
function logo() {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 100 100" role="img" aria-label="NyxDB logo">${mark(0, 0, 100)}</svg>
`;
}

/// GitHub's social preview card (1280×640), shown when the repo link is
/// shared. GitHub wants a PNG: render this SVG (see doc/assets/README.md).
function socialPreview(t) {
  const W = 1280, H = 640;
  const body = `${mark(100, 150, 200)}
<text x="360" y="250" font-size="96" font-weight="800" fill="${t.ink}" ${FONT}>NyxDB</text>
<text x="364" y="310" font-size="34" fill="${t.ink}" ${FONT}>CouchDB's replication protocol,</text>
<text x="364" y="354" font-size="34" fill="${t.ink}" ${FONT}>rewritten in Rust.</text>
<text x="364" y="410" font-size="24" fill="${t.muted}" ${FONT}>Self-hosted sync for PouchDB and any CouchDB client.</text>
<text x="364" y="446" font-size="24" fill="${t.muted}" ${FONT}>One small binary · SQLite · Windows, Linux, Docker</text>
<text x="100" y="560" font-size="22" fill="${t.brand}" font-weight="700" ${MONO}>github.com/hrach-gevorgyan/nyxdb</text>`;
  return svg(W, H, "NyxDB — CouchDB's replication protocol, rewritten in Rust", body, t, 0);
}

const BENCH = [
  // [title, unit, nyx, couch, higherIsBetter, format]
  ["Bulk write · one _bulk_docs of 5,000 docs", "docs/s", 58124, 3498, true, (v) => Math.round(v).toLocaleString("en-US")],
  ["Single-doc write, on disk before the reply", "ms", 0.97, 7.91, false, (v) => v.toFixed(2)],
  ["Single-doc read", "ms", 0.14, 3.14, false, (v) => v.toFixed(2)],
  ["Idle memory", "MB", 8.25, 144, false, (v) => (v < 10 ? v.toFixed(1) : Math.round(v).toString())],
];

function benchmarks(t) {
  const W = 1280, panelW = 600, panelH = 150, left = 40, top = 120, gapX = 40, gapY = 28;
  const panels = BENCH.map(([title, unit, nyx, couch, higher, fmt], i) => {
    const x = left + (i % 2) * (panelW + gapX);
    const y = top + Math.floor(i / 2) * (panelH + gapY);
    const max = Math.max(nyx, couch);
    const barX = x + 110, barMax = panelW - 110 - 150;
    const ratio = higher ? nyx / couch : couch / nyx;
    const verdict = `${ratio >= 10 ? Math.round(ratio) : ratio.toFixed(1)}× ${higher ? "faster" : unit === "MB" ? "lighter" : "faster"}`;
    const bar = (row, value, color, label) => {
      const by = y + 62 + row * 40;
      const w = Math.max(4, (value / max) * barMax);
      return `<text x="${x + 20}" y="${by + 17}" font-size="15" fill="${t.ink}" ${FONT}>${label}</text>
<rect x="${barX}" y="${by}" width="${w}" height="24" rx="4" fill="${color}"/>
<text x="${barX + w + 10}" y="${by + 17}" font-size="15" fill="${t.ink}" font-weight="600" ${FONT}>${fmt(value)} ${unit}</text>`;
    };
    return `${box(x, y, panelW, panelH, t)}
<text x="${x + 20}" y="${y + 34}" font-size="17" font-weight="700" fill="${t.ink}" ${FONT}>${esc(title)}</text>
<text x="${x + panelW - 20}" y="${y + 34}" text-anchor="end" font-size="15" font-weight="700" fill="${t.brand}" ${FONT}>${verdict}</text>
<line x1="${barX}" y1="${y + 54}" x2="${barX}" y2="${y + 134}" stroke="${t.axis}" stroke-width="1"/>
${bar(0, nyx, t.nyx, "NyxDB")}
${bar(1, couch, t.couch, "CouchDB")}`;
  }).join("\n");
  const body = `<text x="40" y="52" font-size="24" font-weight="700" fill="${t.ink}" ${FONT}>NyxDB v0.2.0 vs Apache CouchDB 3.5.2</text>
<text x="40" y="80" font-size="15" fill="${t.muted}" ${FONT}>Same machine (i7-13650HX, Windows 11, NVMe), 5,000 task-like docs, medians. Shorter is better for ms and MB; longer for docs/s.</text>
<rect x="40" y="94" width="14" height="14" rx="3" fill="${t.nyx}"/><text x="60" y="106" font-size="14" fill="${t.muted}" ${FONT}>NyxDB</text>
<rect x="120" y="94" width="14" height="14" rx="3" fill="${t.couch}"/><text x="140" y="106" font-size="14" fill="${t.muted}" ${FONT}>CouchDB</text>
${panels}
<text x="40" y="${top + 2 * (panelH + gapY) + 18}" font-size="13" fill="${t.muted}" ${FONT}>Full tables, method and caveats: doc/BENCHMARKS.md. Run-to-run spread is about ±20%.</text>`;
  return svg(W, top + 2 * (panelH + gapY) + 40, "Benchmark: NyxDB v0.2.0 against Apache CouchDB 3.5.2 on bulk writes, single writes, single reads and idle memory", body, t);
}

const out = __dirname;
fs.writeFileSync(path.join(out, "logo.svg"), logo());
fs.writeFileSync(path.join(out, "social-preview.svg"), socialPreview(THEMES.dark));
for (const [mode, t] of Object.entries(THEMES)) {
  fs.writeFileSync(path.join(out, `banner-${mode}.svg`), banner(t));
  fs.writeFileSync(path.join(out, `how-it-works-${mode}.svg`), howItWorks(t));
  fs.writeFileSync(path.join(out, `benchmarks-${mode}.svg`), benchmarks(t));
}
console.log(`wrote ${fs.readdirSync(out).filter((f) => f.endsWith(".svg")).length} SVGs to ${out}`);
