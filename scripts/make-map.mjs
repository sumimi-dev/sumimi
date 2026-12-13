// Make the dashboard's world map.
//
// The geometry is x-cmd/draw's Natural Earth 50m map (world-ne.js), put
// through the same Natural Earth 1 projection the draw repo uses, then
// simplified ⇒ ⇒ ⇒ (d3-geo is a BUILD-TIME dependency only ⇒ ⇒ ⇒ — the
// dashboard gets plain SVG paths ⇒ ⇒ ⇒ and needs no d3 and no network ⇒
// ⇒ ⇒).
//
//   node scripts/make-map.mjs
//
// The old source (the ECharts world map) is missing Hong Kong, Taiwan and
// Singapore ⇒ ⇒ ⇒ — 7% of the visitors landed on nothing ⇒ ⇒ ⇒ — and its
// coastlines are rough ⇒ ⇒ ⇒. See mneme#359.
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DRAW = process.env.X_CMD_DRAW ||
  path.join(process.env.HOME || '/Users/l', '.x-repo/github.com/x-cmd/draw');
const VENDOR = path.join(DRAW, 'src/render/vendor');
const OUT = path.join(HERE, '..', 'js', 'sumimi-map.js');
const D3 = path.join(DRAW, 'node_modules/d3-geo/dist/d3-geo.mjs');

const { geoNaturalEarth1, geoPath } = await import(D3);

const V = VENDOR;
const src = readFileSync(V + '/world-ne.js', 'utf8');
const geo = JSON.parse(src.slice(src.indexOf('{"type":"FeatureCollection"'), src.lastIndexOf('}') + 1));

const TARGET_H = 360;
const proj = geoNaturalEarth1().rotate([0, 0]);
const pathGen = geoPath(proj);

function fitProjection(proj, geojson, targetHeight) {
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const f of geojson.features) {
    const b = pathGen.bounds(f);
    if (!isFinite(b[0][0])) continue;
    if (b[0][0] < minX) minX = b[0][0];
    if (b[0][1] < minY) minY = b[0][1];
    if (b[1][0] > maxX) maxX = b[1][0];
    if (b[1][1] > maxY) maxY = b[1][1];
  }
  const k = targetHeight / (maxY - minY);
  proj.scale(proj.scale() * k);
  proj.translate([proj.translate()[0] - (minX + maxX) / 2 * k, proj.translate()[1] - (minY + maxY) / 2 * k]);
}
fitProjection(proj, geo, TARGET_H);

function dpRing(ring, tol) {
  if (ring.length < 3) return ring;
  const keep = new Array(ring.length).fill(false);
  keep[0] = true; keep[ring.length - 1] = true;
  const stack = [[0, ring.length - 1]];
  while (stack.length) {
    const [first, last] = stack.pop();
    let maxD = 0, idx = -1;
    const [x1, y1] = ring[first], [x2, y2] = ring[last];
    const dx = x2 - x1, dy = y2 - y1, len = Math.hypot(dx, dy);
    for (let i = first + 1; i < last; i++) {
      const [px, py] = ring[i];
      const d = len === 0 ? Math.hypot(px - x1, py - y1) : Math.abs(dy * px - dx * py + x2 * y1 - y2 * x1) / len;
      if (d > maxD) { maxD = d; idx = i; }
    }
    if (maxD > tol && idx !== -1) { keep[idx] = true; stack.push([first, idx], [idx, last]); }
  }
  return ring.filter((_, i) => keep[i]);
}

/**
 * Cut a ring at the antimeridian BEFORE projecting. d3's geoPath closes the
 * sweep into a full-width ring, which fills the ocean.
 * (Same reason as the draw repo's vendor-world-ne.mjs.)
 */
function cutAntimeridian(ring) {
  const n = ring.length;
  const out = [];
  let cur = [];
  for (let i = 0; i < n; i++) {
    const a = ring[i];
    const b = ring[(i + 1) % n];
    if (!cur.length) cur.push(a);
    if (Math.abs(b[0] - a[0]) > 180) {
      const dir = a[0] > 0 ? 1 : -1;
      const t = Math.abs((dir * 180 - a[0]) / (b[0] - a[0]));
      const lat = a[1] + t * (b[1] - a[1]);
      cur.push([dir * 180, lat]);
      out.push(cur);
      cur = [[-dir * 180, lat]];
    } else {
      cur.push(b);
    }
  }
  if (cur.length >= 3) out.push(cur);
  return out.length ? out : [ring];
}

/** The polygon rings of a feature, cut at the antimeridian. */
function featurePolys(f) {
  const g = f.geometry;
  const polys = g.type === 'Polygon' ? [g.coordinates] : g.coordinates;
  const out = [];
  for (const poly of polys) for (const ring of poly) out.push(...cutAntimeridian(ring));
  return out;
}

const TOL = parseFloat(process.env.TOL || '0.6');
const DEC = parseInt(process.env.DEC || '1');
const out = {};
for (const f of geo.features) {
  const iso = f.properties.iso2 || f.properties.iso3 || f.properties.adm0;
  if (!iso) continue;
  let path = '';
  for (const ring of featurePolys(f)) {
    // project each point with d3's projection, then simplify in projected units
    const projRing = [];
    for (const c of ring) {
      const p = proj(c);
      if (!p || !isFinite(p[0]) || !isFinite(p[1])) continue;
      projRing.push([p[0], p[1]]);
    }
    if (projRing.length < 3) continue;
    const pts = dpRing(projRing, TOL);
    if (pts.length < 3) continue;
    path += 'M' + pts.map(([x, y], i) => `${i ? 'L' : ''}${x.toFixed(DEC)} ${y.toFixed(DEC)}`).join('') + 'Z';
  }
  if (path) out[iso] = path;
}
let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
for (const p of Object.values(out))
  for (const m of p.matchAll(/[ML](-?[\d.]+) (-?[\d.]+)/g)) {
    const x = parseFloat(m[1]), y = parseFloat(m[2]);
    if (x < minX) minX = x; if (x > maxX) maxX = x;
    if (y < minY) minY = y; if (y > maxY) maxY = y;
  }
const body = Object.entries(out).map(([k, v]) => `  ${k}: '${v}',`).join('\n');
const file = `(function(global){var MAP={width:${Math.round(maxX-minX)},height:${Math.round(maxY-minY)},viewBox:'${minX.toFixed(1)} ${minY.toFixed(1)} ${(maxX-minX).toFixed(1)} ${(maxY-minY).toFixed(1)}',countries:{\n${body}\n}};global.SUMIMI_MAP=MAP;})(typeof window!=='undefined'?window:globalThis);\n`;
writeFileSync(OUT, file);
console.log(`world map (Natural Earth 50m) tol=${TOL} countries=${Object.keys(out).length} bytes=${file.length} frame=${minX.toFixed(0)},${minY.toFixed(0)} ${(maxX-minX).toFixed(0)}x${(maxY-minY).toFixed(0)}`);
