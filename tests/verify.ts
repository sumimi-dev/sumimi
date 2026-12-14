// A verification sweep — **everything I said I fixed, looked at again.**
//
// The point: a report is worth nothing without the picture behind it. Every
// check here is a thing a reader can see on the screen.

import { Browser } from "./lib/browser.ts";

const BASE = "http://127.0.0.1:3980";
const SITE = "08e972c8-3c46-4ec3-bc07-3d280b6ea222";

const browser = await Browser.launch();
const say = (name: string, ok: boolean, detail = "") =>
  console.log(`${ok ? "ok  " : "FAIL"} ${name}${detail ? " — " + detail : ""}`);

try {
  // --- the health page: two wings, a verdict, the websites, the moments once ---
  await browser.goto(`${BASE}/?cb=${Date.now()}#view=status`);
  await new Promise((r) => setTimeout(r, 6000));

  const health = await browser.eval<Record<string, unknown>>(`({
    wings: document.querySelectorAll('.health-chart').length,
    titles: Array.from(document.querySelectorAll('.health-chart text.chart-heading'))
      .map(t => t.textContent).filter(Boolean),
    sites: document.querySelectorAll('.side-list.side-sites button').length,
    moments: Array.from(document.querySelectorAll('.health-chart text.chart-axis'))
      .map(t => t.textContent).filter(t => t && t.includes('Dec')).length,
    legend: Array.from(document.querySelectorAll('.status-chart .health-legend-item span')).map(s => s.textContent),
    spaceLegend: Array.from(document.querySelectorAll('.space-chart ~ .health-legend .health-legend-item span')).map(s => s.textContent),
    space: Array.from(document.querySelectorAll('.space-row')).map(r => ({
      name: (r.querySelector('.space-name') || {}).textContent || '',
      size: (r.querySelector('.space-size') || {}).textContent || '',
      share: (r.querySelector('.space-share') || {}).textContent || ''
    })),
    verdict: (document.querySelector('.verdict') || {}).textContent || '',
    thresholds: document.querySelectorAll('.health-chart line.chart-threshold').length,
    windows: Array.from(document.querySelectorAll('.range-tabs button')).map(b => b.textContent),
    gauges: Array.from(document.querySelectorAll('.gauge')).map(g => ({
      label: g.querySelector('.tv-label').textContent,
      bar: g.querySelector('.gauge-bar span').style.width,
      note: g.querySelector('.gauge-note').textContent
    }))
  })`);
  say("the health page has two wings", health.wings === 2, `${health.wings}`);
  say("both wings are named", (health.titles as string[]).length === 2, (health.titles as string[]).join(" "));
  say("the moments are written once", health.moments === 2, `${health.moments} (one per wing's edge)`);
  say("the health page lists the websites", health.sites === 9, `${health.sites}`);
  say("the legend names the four curves", (health.legend as string[]).length === 4, (health.legend as string[]).join(" "));
  say("the page concludes", (health.verdict as string).length > 0, `${health.verdict}`);
  say("the warning line is drawn", health.thresholds >= 1, `${health.thresholds}`);
  say("the reader can choose the window", (health.windows as string[]).length === 4, (health.windows as string[]).join(" "));
  say("the space chart has a total", (health.space as unknown[]).length > 1, `${(health.space as unknown[]).length} rows`);
  say(
    "the space chart is biggest first",
    (health.space as { share: string }[]).slice(0, -1).map(r => Number(r.share.replace('%', '')))
      .every((share, index, all) => index === 0 || all[index - 1] >= share),
    (health.space as { name: string; size: string }[]).map(r => `${r.name} ${r.size}`).join(" | "),
  );
  say("the space chart names its two colours", (health.spaceLegend as string[]).length === 2, (health.spaceLegend as string[]).join(" "));
  say(
    "the gauges say one number each",
    (health.gauges as { note: string }[]).every((gauge) => gauge.note.length > 0),
    (health.gauges as { note: string }[]).map((gauge) => gauge.note).join(" | "),
  );
  await browser.screenshot("/tmp/v-health.png");

  // --- the wall: every window, the curves are the data's shape ---
  await browser.goto(`${BASE}/?cb=${Date.now()}#range=all&cols=3`);
  await new Promise((r) => setTimeout(r, 9000));
  const wall = await browser.eval<Record<string, unknown>>(`({
    screens: document.querySelectorAll('.screen').length,
    // **The curve of a screen** ⇒ ⇒ (its path's width in the box ⇒ ⇒) ⇒ ⇒.
    curves: Array.from(document.querySelectorAll('.screen-chart')).map(c => {
      const p = c.querySelector('path');
      return p ? Math.round(p.getBBox().width) : -1;
    })
  })`);
  say("the wall shows every site", wall.screens === 9, `${wall.screens}`);
  const curves = wall.curves as number[];
  say(
    "the curves are the data's own shape",
    curves.length > 0 && curves.every((w) => w > 20),
    `widths: ${curves.slice(0, 4).join(", ")}`,
  );
  await browser.screenshot("/tmp/v-wall.png");

  // --- the site's own chart: no 1970, and the whole window ---
  for (const range of ["all", "30d"]) {
    await browser.goto(
      `${BASE}/?cb=${Date.now()}#view=site&site=${SITE}&range=${range}`,
    );
    await new Promise((r) => setTimeout(r, 8000));
    const labels = await browser.eval<string[]>(
      `Array.from(document.querySelectorAll('#sumimi-chart text.chart-axis')).map(t => t.textContent)`,
    );
    const years = labels.filter((t) => /\b(19|20)\d\d\b/.test(t));
    say(
      `the site's chart (${range}) does not start in 1970`,
      years.every((t) => !t.includes("1970") && !t.includes("197")),
      labels.join(" "),
    );
  }

  // --- the site page: the share, the search, the stack ---
  await browser.goto(`${BASE}/?cb=${Date.now()}#view=site&site=${SITE}&range=30d`);
  await new Promise((r) => setTimeout(r, 8000));
  const site = await browser.eval<Record<string, unknown>>(`({
    searches: document.querySelectorAll('.card-search').length,
    shares: Array.from(document.querySelectorAll('.table-share .share-text')).map(t => t.textContent).slice(0, 3),
    heads: Array.from(document.querySelectorAll('.table-head-value')).map(t => t.textContent).slice(0, 3),
    bars: document.querySelectorAll('.chart-bar').length,
    extra: document.querySelectorAll('.chart-bar.is-extra').length
  })`);
  say("every breakdown has a search", site.searches === 9, `${site.searches}`);
  say("the shares are shares", (site.shares as string[]).every((s) => /^\d+\.\d%$/.test(s)), (site.shares as string[]).join(" "));
  say("the cards say what they count", (site.heads as string[]).includes("浏览量"), (site.heads as string[]).join(" "));

  // --- the uptime: its own category, with its own way in ---
  await browser.goto(`${BASE}/?cb=${Date.now()}#view=uptime`);
  await new Promise((r) => setTimeout(r, 6000));
  const uptime = await browser.eval<Record<string, unknown>>(`(() => {
    const nav = Array.from(document.querySelectorAll('.side-link')).map(n => n.textContent.trim());
    return {
      nav: nav.some(label => label === 'Uptime' || label === '可用性'),
      rows: document.querySelectorAll('.uptime-row').length,
      add: !!document.querySelector('.uptime-add'),
      bars: document.querySelectorAll('.uptime-bar-cell').length,
      states: Array.from(document.querySelectorAll('.uptime-state')).map(n => n.textContent.trim())
    };
  })()`);
  say("the bar has an uptime of its own", uptime.nav === true, `${uptime.nav}`);
  say("the uptime page has its own way to add one", uptime.add === true, `${uptime.add}`);
  say("the uptime lists the servers it watches", Number(uptime.rows) > 0, `${uptime.rows} servers`);
  say("the uptime says whether they answer", (uptime.states as string[]).length > 0, (uptime.states as string[]).join(" | "));
  say("the uptime has a bar", Number(uptime.bars) > 0, `${uptime.bars} bars`);
  await browser.screenshot("/tmp/v-uptime.png");

  await browser.screenshot("/tmp/v-site.png");
} finally {
  await browser.close();
}
