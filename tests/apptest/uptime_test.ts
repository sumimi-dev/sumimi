// The uptime — **is the website answering.**
//
// The traffic says how much came; the uptime says whether the site answered
// at all — and that is a different question, with a different denominator
// (a check that could not say anything is left out of it).

import { assertEquals } from "@std/assert";

import { Browser } from "../lib/browser.ts";
import { startInstance } from "../lib/instance.ts";

/**
 * The session, planted before the dashboard reads it.
 *
 * **The clock is left alone** ⇒ ⇒ ⇒ (the checks are recorded by the
 * instance, which keeps the real time ⇒ ⇒ ⇒ — and a frozen clock in the
 * page would ask for a window the checks are not in ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
 */
function plant(token: string): string {
  return `
    try { localStorage.setItem('sumimi.token', ${JSON.stringify(token)}); } catch (e) {}
    try { localStorage.setItem('sumimi.lang', 'en'); } catch (e) {}
  `;
}

/** The uptime card, as the page drew it. */
async function card(browser: Browser) {
  return await browser.eval<{
    found: boolean;
    state: string;
    percent: string;
    facts: string;
    bars: number;
    down: number;
    probes: string[];
  }>(`(() => {
    const card = document.querySelector('.uptime-card');
    if (!card) return { found: false, state: '', percent: '', facts: '', bars: 0, down: 0, probes: [] };
    return {
      found: true,
      state: (card.querySelector('.uptime-state') || {}).textContent || '',
      percent: (card.querySelector('.uptime-percent-value') || {}).textContent || '',
      facts: (card.querySelector('.uptime-facts') || {}).textContent || '',
      bars: card.querySelectorAll('.uptime-bar-cell').length,
      down: card.querySelectorAll('.uptime-bar-cell.is-down').length,
      probes: Array.from(card.querySelectorAll('.uptime-probe-url')).map(n => n.textContent || '')
    };
  })()`);
}

Deno.test("the heartbeat bar is Kuma's shape", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token));

    // **A server that answers** ⇒ ⇒ ⇒ (the instance's own heartbeat ⇒ ⇒ ⇒).
    await instance.api("/api/uptime/targets", {
      method: "POST",
      body: JSON.stringify({ name: "The instance", url: `${instance.url}/api/heartbeat` }),
    });
    const targets = await instance.api<{ targets: { id: string; name: string }[] }>(
      "/api/uptime/targets",
    );
    // **The one we check** — the list is not in the order we made them.
    const mine = targets.targets.find((target) => target.name === "The instance");
    await instance.api(`/api/uptime/targets/${mine!.id}/check`, { method: "POST" });

    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=uptime`);
    await browser.waitForLog(/load the uptime/);
    await browser.waitForSettled();

    const bar = await browser.eval<{
      cells: number;
      width: string;
      height: string;
      gap: string;
      label: string;
      focusable: boolean;
      barWidth: number;
      cardWidth: number;
      figure: string;
      window: string;
    }>(`(() => {
      const el = document.querySelector('.uptime-bar');
      if (!el) {
        return { cells: 0, width: '', height: '', gap: '', label: '', focusable: false, barWidth: 0, cardWidth: 0, figure: '', window: '' };
      }
      const cell = el.querySelector('.uptime-bar-cell');
      const style = cell ? getComputedStyle(cell) : null;
      const barStyle = getComputedStyle(el);
      const card = document.querySelector('.uptime-summary');
      return {
        cells: el.querySelectorAll('.uptime-bar-cell').length,
        width: style ? style.width : '',
        height: style ? style.height : '',
        gap: barStyle.gap,
        label: el.getAttribute('aria-label') || '',
        focusable: el.getAttribute('tabindex') === '0',
        barWidth: Math.round(el.getBoundingClientRect().width),
        cardWidth: card ? Math.round(card.getBoundingClientRect().width) : 0,
        figure: (document.querySelector('.uptime-shape-value') || {}).textContent || '',
        window: (document.querySelector('.uptime-summary-window') || {}).textContent || ''
      };
    })()`);

    assertEquals(bar.cells > 0, true, "the bar has segments");
    // **The bar is the shape of the window** ⇒ ⇒ (and the window is wide ⇒
    // ⇒ — so the bar is as wide as the card it is in ⇒ ⇒) ⇒ ⇒.
    assertEquals(
      Math.abs(bar.barWidth - bar.cardWidth) < 40,
      true,
      `the bar fills the card: ${bar.barWidth} and ${bar.cardWidth}`,
    );
    // **The segments share the width** ⇒ ⇒ (they are the window, cut into
    // pieces ⇒ ⇒ — a fixed ten pixels each would not fit a week of hours
    // ⇒ ⇒) ⇒ ⇒.
    assertEquals(
      parseFloat(bar.width) > 0 && parseFloat(bar.width) < 12,
      true,
      `the segment takes what is left: ${bar.width}`,
    );
    // **A week is a week of hours** ⇒ ⇒ (a day is not enough ⇒ ⇒ — an
    // outage inside a day is invisible in it ⇒ ⇒) ⇒ ⇒ — so the strip is
    // thin and there are many of them ⇒ ⇒.
    assertEquals(bar.cells >= 100, true, `the bar is a week of hours: ${bar.cells}`);
    assertEquals(bar.height, "16px", "and the strip is thin");
    assertEquals(bar.gap, "1px", "with a hair between the pieces");
    // **One focus stop for the whole bar** ⇒ ⇒ (ninety would make the page
    // unusable ⇒ ⇒) ⇒ ⇒.
    assertEquals(bar.focusable, true, "the bar is one thing to focus");
    // **And it says what it holds** ⇒ ⇒ ⇒.
    assertEquals(bar.label.includes("checks"), true, `the label says it: ${bar.label}`);
    // **The number is the number, and the window is said once** ⇒ ⇒ ⇒.
    assertEquals(bar.figure.includes("%"), true, `the figure says it: ${bar.figure}`);
    assertEquals(bar.window.length > 0, true, `the window says it: ${bar.window}`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the uptime page says whether the servers answer", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token));

    // **A server that answers** ⇒ ⇒ ⇒ (the instance's own heartbeat ⇒ ⇒ ⇒ —
    // so the check succeeds without touching the internet ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    const url = `${instance.url}/api/heartbeat`;
    await instance.api("/api/uptime/targets", {
      method: "POST",
      body: JSON.stringify({ name: "The instance", url }),
    });
    await instance.api("/api/uptime/targets", {
      method: "POST",
      body: JSON.stringify({ name: "Second", url: `${instance.url}/api/heartbeat` }),
    });

    const targets = await instance.api<{ targets: { id: string; name: string; url: string }[] }>(
      "/api/uptime/targets",
    );
    // **The two servers, and the ungrouped** — the targets that are in no
    // group are a group of their own.
    assertEquals(targets.targets.length, 3, "the two servers and the ungrouped group");
    // **The one we check** — the list is not in the order we made them.
    const mine = targets.targets.find((target) => target.name === "The instance");
    await instance.api(`/api/uptime/targets/${mine!.id}/check`, { method: "POST" });

    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=uptime`);
    await browser.waitForLog(/load the uptime/);
    await browser.waitForSettled();

    // **The uptime is a category of its own** ⇒ ⇒ ⇒ (its own entry in the
    // bar ⇒ ⇒ ⇒ — and not the website's page ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    const nav = await browser.eval<string[]>(
      `Array.from(document.querySelectorAll('.side-link')).map(n => n.textContent.trim())`,
    );
    assertEquals(nav.includes("Uptime"), true, `the bar has the uptime: ${nav.join(", ")}`);

    const drawn = await browser.eval<{
      rows: number;
      names: string[];
      states: string[];
      percents: string[];
      bars: number;
      hasAdd: boolean;
    }>(`(() => {
      const rows = Array.from(document.querySelectorAll('.uptime-row'));
      return {
        rows: rows.length,
        names: rows.map(r => (r.querySelector('.uptime-row-title, .uptime-row-link') || {}).textContent || ''),
        states: rows.map(r => (r.querySelector('.uptime-state') || {}).textContent || ''),
        percents: rows.map(r => (r.querySelector('.uptime-percent-value') || {}).textContent || ''),
        bars: document.querySelectorAll('.uptime-bar-cell').length,
        hasAdd: !!document.querySelector('.uptime-add')
      };
    })()`);

    // **The global is the root** — its cards are the groups, and the
    // ungrouped is one of them.
    // **The list is on the left** — one line per monitor (Kuma's shape).
    const lines = await browser.eval<{
      rows: number;
      names: string[];
      pills: string[];
      strips: number;
      hasAdd: boolean;
    }>(`(() => {
      const rows = Array.from(document.querySelectorAll('#sumimi-uptime-views .uptime-view'));
      return {
        rows: rows.length,
        names: rows.map(r => (r.querySelector('.uptime-view-name') || {}).textContent || ''),
        pills: rows.map(r => (r.querySelector('.uptime-view-pill') || {}).textContent || ''),
        strips: document.querySelectorAll('#sumimi-uptime-views .uptime-strip-cell').length,
        hasAdd: !!document.querySelector('.uptime-add-button')
      };
    })()`);
    assertEquals(lines.rows >= 1, true, "the monitor is on the list");
    assertEquals(lines.names.includes("The instance"), true, `the names: ${lines.names.join(", ")}`);
    // **The pill of that row** — the list is not in the order we made them.
    const at = lines.names.indexOf("The instance");
    assertEquals(lines.pills[at], "100.00%", "the pill is the availability");
    assertEquals(lines.strips > 0, true, "and the row has a strip of the last day");
    assertEquals(lines.hasAdd, true, "the page has its own way to add one");

    // **And the events are on the right** — the changes, with the reason.
    // (They arrive on their own request, so the table is waited for.)
    await browser.waitFor(
      `document.querySelectorAll('.uptime-events-table tbody tr').length > 0`,
      10000,
    );
    const events = await browser.eval<{
      rows: number;
      names: string[];
      messages: string[];
    }>(`(() => {
      const rows = Array.from(document.querySelectorAll('.uptime-events-table tbody tr'));
      return {
        rows: rows.length,
        names: rows.map(r => (r.querySelector('.uptime-event-name') || {}).textContent || ''),
        messages: rows.map(r => (r.querySelector('.uptime-event-message') || {}).textContent || '')
      };
    })()`);
    assertEquals(events.names.includes("The instance"), true, `the events: ${events.names.join(", ")}`);
    assertEquals(events.messages.length > 0, true, "and each one says what happened");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the availability is over the window the reader is looking at", async () => {
  const instance = await startInstance();
  try {
    const url = `${instance.url}/api/heartbeat`;
    const added = await instance.api<{ target: { id: string } }>("/api/uptime/targets", {
      method: "POST",
      body: JSON.stringify({ name: "The instance", url }),
    });
    await instance.api(`/api/uptime/targets/${added.target.id}/check`, { method: "POST" });

    // **The question has a window** ⇒ ⇒ ⇒ (the availability of "the last
    // seven days" is the availability of the checks inside those seven days
    // ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    const now = Date.now();
    const inside = await instance.api<{ targets: { availability: { checks: number } }[] }>(
      `/api/uptime/targets?startAt=${now - 7 * 86400000}&endAt=${now + 60000}&limit=10000`,
    );
    assertEquals(inside.targets[0].availability.checks, 1, "the check is inside the window");

    const outside = await instance.api<{ targets: { availability: { checks: number } }[] }>(
      `/api/uptime/targets?startAt=${now - 60000}&endAt=${now - 30000}&limit=10000`,
    );
    assertEquals(outside.targets[0].availability.checks, 0, "the check is outside that window");
  } finally {
    await instance.stop();
  }
});
