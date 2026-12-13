// Make the dashboard's icon set.
//
// The geometry comes from x-cmd/iconbase (iconbase/iconbase) — the colours
// are rewritten so the icons sit on the dashboard's own surfaces: the light
// fills become the surface, the dark strokes become the current colour, and
// the accents stay.
//
// The browsers and the operating systems are the exception: they are **brand
// marks**, so they keep their own colours (BRANDS below) — a person reads
// "that yellow circle is Chrome" before they read the name beside it.
//
// **Some of them are the brand's own artwork** (scripts/brands) ⇒ ⇒ ⇒ — the
// ones whose colour lives inside the shape ⇒ ⇒ ⇒: a silhouette with colour
// poured on it is not the logo ⇒ ⇒ ⇒ (the wheel of Chrome is the proof ⇒ ⇒
// ⇒). The rest are iconbase's Simple Icons, painted in the brand's colour ⇒
// ⇒ ⇒.
//
//   node scripts/make-icons.mjs
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));

const ICONS = process.env.ICONBASE ||
  path.join(process.env.HOME || '/Users/l', '.x-repo/github.com/iconbase/iconbase/icons');
/** **The brand's own artwork** — the marks whose colour lives in the shape. */
const BRAND_FILES = path.join(HERE, 'brands');
const OUT = path.join(HERE, '..', 'js', 'sumimi-icons.js');

/** The icons the dashboard uses, and where they come from. */
const WANTED = {
  // the navigation
  wall: 'obs/v0/dashboard.svg',
  health: 'obs/v0/metrics.svg',
  // **The gear** ⇒ ⇒ — iconbase's own "gear" is a sun with rays around it
  // ⇒ ⇒ ⇒ (its own title says Gear ⇒ ⇒ ⇒) ⇒ ⇒ ⇒, so the one that is a
  // gear is taken from another set ⇒ ⇒.
  settings: 'iconpark/setting.svg',
  // the five numbers
  pageviews: 'common/v0/chart.svg',
  visitors: 'infra/v0/user.svg',
  views: 'vis/v0/area.svg',
  bounces: 'obs/v0/alert.svg',
  duration: 'common/v0/clock.svg',
  // the breakdowns
  pages: 'infra/v0/browser.svg',
  sources: 'network/v0/gateway.svg',
  browsers: 'infra/v0/browser.svg',
  os: 'infra/v0/desktop.svg',
  devices: 'infra/v0/phone.svg',
  regions: 'region/v0/map-area.svg',
  languages: 'region/v0/globe.svg',
  screens: 'infra/v0/monitor.svg',
  events: 'obs/v0/logs.svg',
  sessions: 'people/v0/crowd.svg',
  eventLog: 'obs/v0/logs.svg',
  // the tools
  csv: 'filetype/v0/csv.svg',
  debug: 'dev/v0/code-review.svg',
  tv: 'infra/v0/monitor.svg',
  clock: 'common/v0/clock.svg',
  sync: 'common/v0/sync.svg',
  marked: 'obs/v0/sampling.svg',
  map: 'vis/v0/map.svg',
  globe: 'region/v0/globe.svg',
  info: 'obs/v0/logs.svg',
  filter: 'dev/v0/risk.svg',
  // the browsers (one set, one size)
  chrome: 'bootstrap/browser-chrome.svg',
  firefox: 'bootstrap/browser-firefox.svg',
  safari: 'bootstrap/browser-safari.svg',
  edge: 'bootstrap/browser-edge.svg',
  // the devices
  phone: 'frame/v0/phone.svg',
  tablet: 'frame/v0/tablet.svg',
  laptop: 'frame/v0/laptop.svg',
};

/**
 * The brand marks — the browsers and the operating systems.
 *
 * **These keep their own colours** ⇒ ⇒ ⇒ (the outline set above tells a
 * person "a browser" ⇒ ⇒ ⇒, this set tells them *which* one ⇒ ⇒ ⇒ — and a
 * person reads the coloured circle before they read the word beside it ⇒ ⇒ ⇒).
 *
 * A brand mark is a **fixed colour** ⇒ ⇒ ⇒, so it never falls to
 * `currentColor` ⇒ ⇒ ⇒ (on the dark panel a black logo is nothing ⇒ ⇒ ⇒).
 * Each entry says:
 *
 *   - `from` — the iconbase file the geometry comes from;
 *   - `paint` — how the geometry is coloured:
 *       · `solid` — one colour for the whole mark;
 *       · `paths` — one colour per `<path>` of the source ⇒ ⇒ ⇒ (the source
 *         has several ⇒ ⇒ ⇒ and they are the brand's own layers ⇒ ⇒ ⇒);
 *       · `subs` — one colour per **sub-path** of the source's first path ⇒ ⇒
 *         ⇒ (a brand whose mark changes colour inside one path ⇒ ⇒ ⇒ — the
 *         wheel of Chrome ⇒ ⇒ ⇒, the apple and its leaf ⇒ ⇒ ⇒);
 *   - `back` — an optional disc of the brand's own ⇒ ⇒ ⇒ (a mark that is dark
 *     ⇒ ⇒ ⇒ — Tux is black ⇒ ⇒ ⇒ — needs a ground to stand on ⇒ ⇒ ⇒).
 *
 * The names carry a prefix ⇒ ⇒ ⇒ (`browser-chrome`, `os-macos`) ⇒ ⇒ ⇒ so they
 * never mix with the outline set above ⇒ ⇒ ⇒.
 */
const BRANDS = {
  // --- the browsers --------------------------------------------------------
  'browser-chrome': {
    // **The brand's own wheel** ⇒ ⇒ ⇒ (the colours live inside it ⇒ ⇒ ⇒ —
    // the Simple Icons silhouette has one path with four pieces ⇒ ⇒ ⇒, and
    // painting those four pieces by hand is not the logo ⇒ ⇒ ⇒).
    from: 'chrome.svg',
    dir: 'brands',
    paint: { keep: true },
  },
  'browser-firefox': {
    from: 'si/firefox.svg',
    paint: { solid: '#FF7139' },
  },
  'browser-safari': {
    // **The compass of Safari itself** ⇒ ⇒ ⇒ (the dial is a gradient ⇒ ⇒ ⇒
    // — the colour lives inside the shape ⇒ ⇒ ⇒).
    from: 'safari.svg',
    dir: 'brands',
    paint: { keep: true },
  },
  'browser-edge': {
    // **Edge's own swirl** ⇒ ⇒ ⇒ (the Bootstrap outline is a generic browser
    // shape ⇒ ⇒ ⇒ — nobody calls that Edge ⇒ ⇒ ⇒).
    from: 'edge.svg',
    dir: 'brands',
    paint: { keep: true },
  },
  'browser-opera': {
    from: 'si/opera.svg',
    paint: { solid: '#FF1B2D' },
  },
  'browser-brave': {
    from: 'si/brave.svg',
    paint: { solid: '#FB542B' },
  },
  'browser-vivaldi': {
    from: 'si/vivaldi.svg',
    paint: { solid: '#EF3939' },
  },
  'browser-generic': {
    // No brand ⇒ ⇒ ⇒ — the generic one keeps the panel's own colours ⇒ ⇒ ⇒.
    from: 'infra/v0/browser.svg',
    paint: { surface: true },
  },
  // --- the operating systems ----------------------------------------------
  'os-windows': {
    from: 'bootstrap/windows.svg',
    paint: { solid: '#0078D4' },
  },
  'os-macos': {
    from: 'si/apple.svg',
    // The apple in Apple's silver ⇒ ⇒ ⇒ (black is nothing on the dark panel
    // ⇒ ⇒ ⇒), the leaf in the green a leaf has.
    paint: { subs: ['#A2AAAD', '#34C759'] },
  },
  'os-linux': {
    from: 'si/linux.svg',
    // **Tux is black** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (nothing on the dark panel ⇒ ⇒ ⇒) ⇒ ⇒ ⇒
    // — so he stands on Linux's own yellow ⇒ ⇒ ⇒, and he is drawn a little
    // smaller ⇒ ⇒ ⇒ (a penguin that fills the disc touches its edge ⇒ ⇒ ⇒).
    back: { fill: '#FCC624', r: 11.4 },
    paint: { solid: '#111827', scale: 0.78, cy: 12.3 },
  },
  'os-android': {
    from: 'si/android.svg',
    paint: { solid: '#3DDC84' },
  },
  'os-ios': {
    // **Not the "iOS" wordmark** ⇒ ⇒ ⇒ (it is a word, not a mark ⇒ ⇒ ⇒ — at
    // sixteen pixels it is a smudge ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — a phone in Apple's blue
    // ⇒ ⇒ ⇒, the way the reference draws it ⇒ ⇒ ⇒.
    from: 'frame/v0/phone.svg',
    paint: { solid: '#007AFF' },
  },
  'os-generic': {
    from: 'infra/v0/desktop.svg',
    paint: { surface: true },
  },
};

/** The light fills become the surface of the panel. */
const LIGHT = ['#f8fafc', '#f1f5f9', '#e2e8f0', '#ffffff', '#ffffff'];
/** The dark strokes become the current colour. */
const DARK = ['#334155', '#1e293b', '#475569', '#64748b', '#0f172a'];

/**
 * Repaint a source for the panel.
 *
 * @param {string} text
 * @param {string} [dark] — what the dark strokes become ⇒ ⇒ ⇒ (the current
 *   colour by default ⇒ ⇒ ⇒; a fixed grey for a mark that is not a brand ⇒ ⇒
 *   ⇒ — the current colour would swing with the theme ⇒ ⇒ ⇒ and the generic
 *   marks would shout on the dark panel ⇒ ⇒ ⇒).
 * @returns {string}
 */
function recolour(text, dark) {
  let out = text;
  for (const colour of LIGHT) out = out.split(colour).join('var(--icon-bg)');
  for (const colour of DARK) out = out.split(colour).join(dark || 'currentColor');
  // **A shape with no colour of its own takes the current one** ⇒ ⇒ ⇒ (the
  // brand logos are one path ⇒ ⇒ ⇒ — without this they are black ⇒ ⇒ ⇒, and
  // black on the dark panel is nothing).
  out = out.replace(/<(path|circle|rect|polygon|ellipse|line|g|polyline)(?![^>]*\bfill=)/g, '<$1 fill="currentColor"');
  // The group around them ⇒ ⇒ ⇒ (the group carries the fill for the shapes
  // inside it ⇒ ⇒ ⇒).
  out = out.replace(/<g(?![^>]*\bfill=)/g, '<g fill="currentColor"');
  if (dark) {
    // **A mark that is not a brand** ⇒ ⇒ ⇒ — the shapes that had no colour
    // take the fixed grey ⇒ ⇒ ⇒ (the current colour would swing with the
    // theme ⇒ ⇒ ⇒).
    out = out.replace(/fill="currentColor"/g, `fill="${dark}"`);
  }
  return out;
}

/**
 * Split a path's `d` into its sub-paths — each one begins with a move.
 *
 * A brand mark that changes colour inside one path (the wheel of Chrome, the
 * apple and its leaf) is split here ⇒ ⇒ ⇒, so each colour gets its own
 * `<path>` ⇒ ⇒ ⇒.
 *
 * **The text is kept as it is** ⇒ ⇒ ⇒ (the numbers of a path are separated by
 * spaces ⇒ ⇒ ⇒ and dropping them changes the shape ⇒ ⇒ ⇒).
 *
 * @param {string} d
 * @returns {string[]}
 */
function subpaths(d) {
  const out = [];
  let cur = '';
  let i = 0;
  const space = (c) => c === ' ' || c === ',' || c === '\n' || c === '\r' || c === '\t';
  const letter = (c) => c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z';
  while (i < d.length) {
    const c = d[i];
    if (letter(c)) {
      // **A sub-path ends at its close** ⇒ ⇒ ⇒ — the next command starts the
      // next one ⇒ ⇒ ⇒.
      if (cur && /[zZ]\s*$/.test(cur)) { out.push(cur); cur = ''; }
      cur += c;
      i++;
      continue;
    }
    // A number ⇒ ⇒ ⇒ (with the spaces around it ⇒ ⇒ ⇒).
    let j = i;
    while (j < d.length && !letter(d[j])) j++;
    cur += d.slice(i, j);
    i = j;
  }
  if (cur) out.push(cur);
  return out;
}

/** The `<path>` elements of a source, with their `d`. */
function pathsOf(source) {
  return [...source.matchAll(/<path[^>]*\/>/g)].map((m) => /d="([^"]+)"/.exec(m[0])?.[1] || '');
}

/**
 * The body of a brand mark — every shape carries an explicit colour.
 *
 * @param {object} brand
 * @returns {{viewBox: string, body: string}}
 */
function paintBrand(brand) {
  const from = brand.dir === 'brands' ? BRAND_FILES : ICONS;
  const source = readFileSync(`${from}/${brand.from}`, 'utf8');
  const head = source.slice(source.indexOf('<svg'), source.indexOf('>', source.indexOf('<svg')) + 1);
  const viewBox = /viewBox="([^"]+)"/.exec(head)?.[1] || '0 0 24 24';
  const inner = source.slice(source.indexOf('>', source.indexOf('<svg')) + 1, source.lastIndexOf('</svg>'));
  const paths = pathsOf(inner);

  let out = '';
  const plan = brand.paint || {};

  if (plan.keep) {
    // **The mark is the brand's own artwork** ⇒ ⇒ ⇒ (its colours are already
    // in it ⇒ ⇒ ⇒ — including the gradients ⇒ ⇒ ⇒, which are the dial of
    // Safari and the light on the wheel of Chrome ⇒ ⇒ ⇒).
    out = inner
      .replace(/<title>.*?<\/title>/gs, '')
      .replace(/<desc>.*?<\/desc>/gs, '')
      .replace(/<metadata.*?<\/metadata>/gs, '');
  } else if (plan.parts) {
    // The geometry is given — the brand's own colours, in the order drawn.
    out = plan.parts.map((p) => `<path d="${p.d}" fill="${p.fill}"/>`).join('');
  } else if (plan.surface) {
    // **Not a brand** ⇒ ⇒ ⇒ — the generic mark wears the panel's colours ⇒ ⇒
    // ⇒ (the accents of the source stay ⇒ ⇒ ⇒) ⇒ ⇒ ⇒, and the frame is a
    // **fixed grey** ⇒ ⇒ ⇒ (the current colour would swing with the theme ⇒
    // ⇒ ⇒ and the generic mark would shout on the dark panel ⇒ ⇒ ⇒).
    out = recolour(inner, plan.neutral || '#64748B')
      .replace(/<title>.*?<\/title>/gs, '')
      .replace(/<desc>.*?<\/desc>/gs, '')
      .replace(/<metadata.*?<\/metadata>/gs, '');
  } else if (plan.paths) {
    // One colour per `<path>` of the source ⇒ ⇒ ⇒ (the brand's own layers).
    out = paths.map((d, i) => `<path d="${d}" fill="${plan.paths[i] || plan.paths[0]}"/>`).join('');
  } else if (plan.subs) {
    // **The source is one path** ⇒ ⇒ ⇒ ⇒ ⇒ (the brand's colours change
    // inside it ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — so it is split into its sub-paths ⇒ ⇒ ⇒.
    const subs = subpaths(paths[0]);
    if (subs.length !== plan.subs.length) {
      throw new Error(`${brand.from}: ${subs.length} sub-paths, ${plan.subs.length} colours`);
    }
    out = subs.map((d, i) => `<path d="${d}" fill="${plan.subs[i]}"/>`).join('');
  } else {
    // One colour for the whole mark ⇒ ⇒ ⇒ — and it may sit **smaller** than
    // the space it is given ⇒ ⇒ ⇒ (a mark that fills the whole square
    // touches the marks beside it ⇒ ⇒ ⇒).
    const scale = plan.scale
      ? ` transform="translate(12 ${plan.cy || 12}) scale(${plan.scale}) translate(-12 -12)"`
      : '';
    out = paths.map((d) => `<path d="${d}" fill="${plan.solid}"${scale}/>`).join('');
  }

  if (brand.back) {
    // **The ground of the mark** ⇒ ⇒ ⇒ (a disc of its own colour ⇒ ⇒ ⇒).
    out = `<circle cx="12" cy="12" r="${brand.back.r}" fill="${brand.back.fill}"/>` + out;
  }

  return { viewBox, body: out.replace(/\s+/g, ' ').trim() };
}

const entries = [];
for (const [name, path] of Object.entries(WANTED)) {
  const source = readFileSync(`${ICONS}/${path}`, 'utf8');
  const head = source.slice(source.indexOf('<svg'), source.indexOf('>', source.indexOf('<svg')) + 1);
  const viewBox = /viewBox="([^"]+)"/.exec(head)?.[1] || '0 0 24 24';
  const inner = source.slice(source.indexOf('>', source.indexOf('<svg')) + 1, source.lastIndexOf('</svg>'));
  const clean = recolour(inner)
    .replace(/<title>.*?<\/title>/gs, '')
    .replace(/<desc>.*?<\/desc>/gs, '')
    .replace(/<metadata.*?<\/metadata>/gs, '')
    .replace(/\s+/g, ' ')
    .trim();
  entries.push([name, { viewBox, body: clean }]);
}

for (const [name, brand] of Object.entries(BRANDS)) {
  entries.push([name, paintBrand(brand)]);
}

const body = entries
  // **A name that is not a plain word is quoted** ⇒ ⇒ ⇒ (a brand's name has a
  // hyphen in it ⇒ ⇒ ⇒ and a hyphen is not a name a JavaScript object may
  // carry unquoted ⇒ ⇒ ⇒).
  .map(([name, icon]) => {
    const key = /^[A-Za-z_$][A-Za-z0-9_$]*$/.test(name) ? name : `'${name}'`;
    return `    ${key}: { viewBox: '${icon.viewBox}', body: '${icon.body.replace(/'/g, "\\'")}' },`;
  })
  .join('\n');

const file = `/*!
 * The icons — from x-cmd/iconbase, recoloured for the dashboard's surfaces.
 *
 * The geometry is x-cmd/iconbase's (iconbase/iconbase) ⇒ ⇒ ⇒ (the colours
 * are rewritten: the light fills become the surface, the dark strokes the
 * current colour ⇒ ⇒ ⇒). Generated by scripts/make-icons.mjs.
 *
 * The browsers and the operating systems are the brand marks ⇒ ⇒ ⇒ (they
 * keep their own colours ⇒ ⇒ ⇒).
 *
 * Do not edit by hand.
 */
(function (global) {
  var ICONS = {
${body}
  };
  global.SUMIMI_ICONS = ICONS;
})(typeof window !== 'undefined' ? window : globalThis);
`;

writeFileSync(OUT, file);
console.log(`icons: ${entries.length} · file: ${file.length} bytes`);
