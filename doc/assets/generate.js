// Generates the README images as SVG, light and dark (the README picks one
// with <picture> and prefers-color-scheme):
//
//   logo.svg                       the mark alone
//   banner-{light,dark}.svg        mark, name, one line
//   how-it-works-{light,dark}.svg  devices <-> NyxDB <-> storage
//   benchmarks-{light,dark}.svg    NyxDB vs CouchDB
//   social-preview.svg             1280x640 card (render to PNG for GitHub)
//
// Type is HK Grotesk (Hanken Grotesk, SIL Open Font License), turned into
// outlines here: an SVG in a README can't load fonts, so the images carry
// shapes, not a font file, and look the same on every device. The font isn't
// stored in this repository; install it and opentype.js into any folder:
//
//   npm install --prefix <dir> opentype.js@1.3.4 @fontsource/hanken-grotesk@5
//   node doc/assets/generate.js <dir>
//
// Style: one typeface, dark green and cream, thin strokes, lots of space.
// The mark ("Exchange") is two half-discs turned opposite ways: the two
// sides of a sync forming one shape.
//
// Benchmark numbers come from doc/BENCHMARKS.md (same machine; NyxDB v0.2.0
// measured 2026-12-08, median of 9; CouchDB 3.5.2 measured 2026-10-11,
// median of 3). Update BENCHMARKS first, then the numbers here.

const fs = require("node:fs");
const path = require("node:path");

const fontDir = process.argv[2];
if (!fontDir) {
  console.error("usage: node doc/assets/generate.js <dir with opentype.js and @fontsource/hanken-grotesk installed>");
  process.exit(2);
}
const opentype = require(path.join(path.resolve(fontDir), "node_modules", "opentype.js"));
const files = path.join(path.resolve(fontDir), "node_modules", "@fontsource", "hanken-grotesk", "files");
const FONTS = {
  400: opentype.loadSync(path.join(files, "hanken-grotesk-latin-400-normal.woff")),
  700: opentype.loadSync(path.join(files, "hanken-grotesk-latin-700-normal.woff")),
};

// Dark green and cream. Contrast (WCAG): green on the light page 12:1,
// muted text 5.7:1; cream on the dark page 14.5:1, muted 8.1:1; cream on
// green (the tile, the social card) 10.9:1. CouchDB's bar clears 3:1 on
// its page and against NyxDB's bar in both modes. In dark mode the tile
// turns cream: a green tile would all but vanish on a dark page.
const THEMES = {
  light: { page: "#FBF7EE", ink: "#14382B", soft: "#55665B", faint: "#DCD3BE", accent: "#14382B", other: "#8C8571", tile: "#14382B", tileInk: "#F4ECD8" },
  dark: { page: "#0F1F18", ink: "#F4ECD8", soft: "#B9B39F", faint: "#2C3F35", accent: "#F4ECD8", other: "#6F7D72", tile: "#F4ECD8", tileInk: "#14382B" },
  brand: { page: "#14382B", ink: "#F4ECD8", soft: "#C8C0A8", faint: "#2C5443", accent: "#F4ECD8", other: "#8C8571", tile: "#F4ECD8", tileInk: "#14382B" },
};

const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/// Lays `text` out in HK Grotesk (kerning, `tracking` in em) and returns its
/// outlines as one <path>, plus its width. `anchor`: start, middle or end.
function text(str, x, y, { size, weight = 400, fill, anchor = "start", tracking = 0 }) {
  const font = FONTS[weight];
  const scale = size / font.unitsPerEm;
  const glyphs = font.stringToGlyphs(str);
  const spacing = tracking * size;
  const pos = [];
  let advance = 0;
  glyphs.forEach((g, i) => {
    pos.push(advance);
    advance += g.advanceWidth * scale + spacing;
    if (i < glyphs.length - 1) advance += font.getKerningValue(g, glyphs[i + 1]) * scale;
  });
  const width = advance - spacing;
  const x0 = anchor === "middle" ? x - width / 2 : anchor === "end" ? x - width : x;
  const d = glyphs.map((g, i) => g.getPath(x0 + pos[i], y, size).toPathData(1)).join("");
  return { svg: `<path d="${d}" fill="${fill}"/>`, width };
}

const T = (...args) => text(...args).svg;

function svg(width, height, title, body, t) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img" aria-labelledby="t">
<title id="t">${esc(title)}</title>
<rect width="${width}" height="${height}" fill="${t.page}"/>
${body}
</svg>
`;
}

/// The mark, "Exchange", in a 100×100 box: two half-discs turned opposite
/// ways and offset, the two sides of a sync forming one shape, on a tile.
function mark(x, y, size, t) {
  const s = size / 100;
  return `<g transform="translate(${x} ${y}) scale(${s})">
  <rect width="100" height="100" rx="24" fill="${t.tile}"/>
  <path d="M18 47 A20 20 0 0 1 58 47 Z" fill="${t.tileInk}"/>
  <path d="M42 53 A20 20 0 0 0 82 53 Z" fill="${t.tileInk}"/>
</g>`;
}

function logo() {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 100 100" role="img" aria-label="NyxDB logo">${mark(0, 0, 100, THEMES.light)}</svg>
`;
}

const wordmark = (x, y, size, t, anchor) => T("NyxDB", x, y, { size, weight: 700, fill: t.ink, tracking: -0.035, anchor });
const kicker = (s, x, y, t) => T(s, x, y, { size: 14, weight: 700, fill: t.soft, tracking: 0.14 });

function banner(t) {
  const body = `${mark(96, 70, 120, t)}
${wordmark(250, 140, 66, t)}
${T("Sync server for PouchDB and the CouchDB replication protocol.", 252, 182, { size: 22, fill: t.soft })}`;
  return svg(1280, 260, "NyxDB — sync server for PouchDB and the CouchDB replication protocol", body, t);
}

function label(x, y, title, sub, t, anchor = "start") {
  return `${T(title, x, y, { size: 19, weight: 700, fill: t.ink, anchor })}
${T(sub, x, y + 24, { size: 14, fill: t.soft, anchor })}`;
}

/// A quiet dashed link with a dot on each end: sync in the background.
function link(x1, y1, x2, y2, t) {
  return `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="${t.faint}" stroke-width="2" stroke-dasharray="2 7" stroke-linecap="round"/>
<circle cx="${x1}" cy="${y1}" r="3.5" fill="${t.soft}"/><circle cx="${x2}" cy="${y2}" r="3.5" fill="${t.soft}"/>`;
}

function howItWorks(t) {
  const cx = 640, cy = 210;
  const devices = [
    ["Phone", "PouchDB in an app", 150],
    ["Desktop", "PouchDB, Electron", 210],
    ["Browser", "any CouchDB client", 270],
  ];
  const left = devices.map(([name, sub, y]) => `${label(330, y - 6, name, sub, t, "end")}\n${link(350, y - 12, cx - 90, cy, t)}`).join("\n");
  const body = `${kicker("HOW IT WORKS", 80, 64, t)}
${left}
${mark(cx - 56, cy - 66, 112, t)}
${T("NyxDB", cx, cy + 92, { size: 22, weight: 700, fill: t.ink, anchor: "middle", tracking: -0.02 })}
${T("revisions · conflicts · live changes", cx, cy + 116, { size: 14, fill: t.soft, anchor: "middle" })}
${link(cx + 90, cy, 930, 170, t)}
${link(cx + 90, cy, 930, 250, t)}
${label(950, 176, "nyxdb.sqlite", "every write on disk before the reply", t)}
${label(950, 256, "att/<db>/<sha256>", "attachments as plain files", t)}
${T("Clients sync over HTTP with the CouchDB replication protocol. One binary, port 5984, data in NYXDB_DATA.", 80, 398, { size: 14, fill: t.soft })}`;
  return svg(1280, 440, "How NyxDB works: devices sync over the CouchDB protocol; NyxDB keeps revisions and stores them in SQLite, attachments as files", body, t);
}

const BENCH = [
  // [title, unit, nyx, couch, higherIsBetter, format]
  ["Bulk write", "docs/s", 58124, 3498, true, (v) => Math.round(v).toLocaleString("en-US")],
  ["Single write", "ms", 0.97, 7.91, false, (v) => v.toFixed(2)],
  ["Single read", "ms", 0.14, 3.14, false, (v) => v.toFixed(2)],
  ["Idle memory", "MB", 8.25, 144, false, (v) => (v < 10 ? v.toFixed(1) : Math.round(v).toString())],
];

function benchmarks(t) {
  const W = 1280, rowH = 92, top = 130, barX = 310, barMax = 620;
  const rows = BENCH.map(([title, unit, nyx, couch, higher, fmt], i) => {
    const y = top + i * rowH;
    const max = Math.max(nyx, couch);
    const ratio = higher ? nyx / couch : couch / nyx;
    const verdict = `${ratio >= 10 ? Math.round(ratio) : ratio.toFixed(1)}× ${unit === "MB" ? "less" : "faster"}`;
    const bar = (dy, value, color, who) => {
      const w = Math.max(3, (value / max) * barMax);
      const value_ = text(`${fmt(value)} ${unit}`, barX + w + 12, y + dy + 10, { size: 14, fill: t.ink });
      return `<rect x="${barX}" y="${y + dy}" width="${w}" height="10" rx="5" fill="${color}"/>
${value_.svg}
${T(who, barX + w + 12 + value_.width + 8, y + dy + 10, { size: 14, fill: t.soft })}`;
    };
    return `${T(title, 80, y + 14, { size: 18, weight: 700, fill: t.ink })}
${T(verdict, 80, y + 38, { size: 14, fill: t.soft })}
${bar(2, nyx, t.accent, "NyxDB")}
${bar(28, couch, t.other, "CouchDB")}
<line x1="80" y1="${y + rowH - 22}" x2="${W - 80}" y2="${y + rowH - 22}" stroke="${t.faint}" stroke-width="1"/>`;
  }).join("\n");
  const H = top + BENCH.length * rowH + 40;
  const body = `${kicker("BENCHMARKS", 80, 64, t)}
${T("NyxDB 0.2.0 against Apache CouchDB 3.5.2, same machine", 80, 98, { size: 22, weight: 700, fill: t.ink, tracking: -0.01 })}
${rows}
${T("5,000 docs, medians. Method and full tables: doc/BENCHMARKS.md", 80, H - 22, { size: 13, fill: t.soft })}`;
  return svg(W, H, "Benchmarks: NyxDB 0.2.0 against Apache CouchDB 3.5.2 — bulk write, single write, single read, idle memory", body, t);
}

function socialPreview(t) {
  const body = `${mark(120, 210, 200, t)}
${wordmark(380, 300, 108, t)}
${T("Sync server for PouchDB and the", 384, 360, { size: 32, fill: t.soft })}
${T("CouchDB replication protocol.", 384, 402, { size: 32, fill: t.soft })}
${T("github.com/hrach-gevorgyan/nyxdb", 120, 560, { size: 22, fill: t.soft })}`;
  return svg(1280, 640, "NyxDB — sync server for PouchDB and the CouchDB replication protocol", body, t);
}

const out = __dirname;
fs.writeFileSync(path.join(out, "logo.svg"), logo());
fs.writeFileSync(path.join(out, "social-preview.svg"), socialPreview(THEMES.brand));
for (const mode of ["light", "dark"]) {
  const t = THEMES[mode];
  fs.writeFileSync(path.join(out, `banner-${mode}.svg`), banner(t));
  fs.writeFileSync(path.join(out, `how-it-works-${mode}.svg`), howItWorks(t));
  fs.writeFileSync(path.join(out, `benchmarks-${mode}.svg`), benchmarks(t));
}
console.log(`wrote ${fs.readdirSync(out).filter((f) => f.endsWith(".svg")).length} SVGs to ${out}`);
