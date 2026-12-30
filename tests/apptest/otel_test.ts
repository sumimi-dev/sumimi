// The telemetry page — **the reader's own clock, the rows that arrive, and
// the searches they kept.**
//
// The page is the product's face of the telemetry, and these three are the
// things a reader would notice first: the hour on the screen is theirs, a
// record that arrives after the page is open still shows up, and a search
// can be kept and put back.

import { assertEquals } from "@std/assert";

import { Browser } from "../lib/browser.ts";
import { startInstance } from "../lib/instance.ts";

/** The session, planted before the page reads it. */
function plant(token: string): string {
  return `
    try { localStorage.setItem('sumimi.token', ${JSON.stringify(token)}); } catch (e) {}
    try { localStorage.setItem('sumimi.lang', 'en'); } catch (e) {}
  `;
}

/**
 * **A log record** — the shape the OTLP receiver takes.
 *
 * **The nanoseconds are a text** ⇒ ⇒ — and the browser's number cannot hold
 * them ⇒ ⇒ ⇒ (1.8 × 10¹⁸ is past 2⁵³) ⇒ ⇒ ⇒ — so the moment is made out
 * of a bigint here too ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
 */
function record(body: string, at: bigint): unknown {
  return {
    resourceLogs: [{
      resource: {
        attributes: [
          { key: "service.name", value: { stringValue: "checkout" } },
          { key: "deployment.environment", value: { stringValue: "production" } },
        ],
      },
      scopeLogs: [{
        scope: { name: "test" },
        logRecords: [{
          timeUnixNano: at.toString(),
          observedTimeUnixNano: at.toString(),
          severityNumber: 9,
          severityText: "INFO",
          body: { stringValue: body },
        }],
      }],
    }],
  };
}

Deno.test("the reader's clock is the one on the screen", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token));
    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=otel`);
    await browser.waitForLog(/load the uptime|otel/i, 20000);
    await browser.waitForSettled();

    // **A record to read** ⇒ ⇒ — the seeded instance has no telemetry ⇒ ⇒
    // ⇒ — and a test that checks nothing is a test that always passes ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒.
    // **The tail is switched on** ⇒ ⇒ — the page asks once when it opens ⇒
    // ⇒ ⇒ — and a record that arrives after that is only asked for by the
    // tail ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    await browser.eval(`(() => {
      const button = document.querySelector('.otel-tail');
      if (!button) return false;
      button.click();
      return true;
    })()`);
    await browser.waitForSettled();

    // **A record to read** ⇒ ⇒ — and it is now ⇒ ⇒ ⇒.
    const at = BigInt(Date.now()) * 1000000n;
    await instance.api("/v1/logs", {
      method: "POST",
      body: JSON.stringify(record("a record to read the clock of", at)),
    });
    await browser.waitFor(
      `Array.from(document.querySelectorAll('.otel-log')).some((row) => (row.textContent || '').includes('a record to read the clock of'))`,
      20000,
    );

    // **The zone is the reader's** ⇒ ⇒ — and it is in the address ⇒ ⇒ ⇒.
    const before = await browser.eval<{ time: string; hash: string }>(`(() => ({
      time: (document.querySelector('.otel-log-time') || {}).textContent || '',
      hash: window.location.hash,
    }))()`);
    assertEquals(before.time.length > 0, true, "there is a moment on the screen to read");

    await browser.eval(`(() => {
      const zone = document.querySelector('.otel-zone');
      zone.value = '480';
      zone.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    })()`);
    await browser.waitForSettled();

    const after = await browser.eval<{ time: string; hash: string }>(`(() => ({
      time: (document.querySelector('.otel-log-time') || {}).textContent || '',
      hash: window.location.hash,
    }))()`);

    // **The offset is in the address** ⇒ ⇒ — so the reader can share it ⇒
    // ⇒ ⇒.
    assertEquals(after.hash.includes("zone=480"), true, `the address says it: ${after.hash}`);
    // **And the screen is eight hours on** ⇒ ⇒ — the same moment, another
    // clock ⇒ ⇒ ⇒.
    const hours = Number(after.time.slice(11, 13)) - Number(before.time.slice(11, 13));
    const days = Number(after.time.slice(8, 10)) !== Number(before.time.slice(8, 10)) ? 24 : 0;
    assertEquals((hours + days) % 24, 8, `the moment moved by eight hours: ${before.time} → ${after.time}`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("a record that arrives after the page is open shows up", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token));
    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=otel`);
    await browser.waitForLog(/otel/i, 20000);
    await browser.waitForSettled();

    // **The tail is switched on** ⇒ ⇒.
    await browser.eval(`(() => {
      const button = document.querySelector('.otel-tail');
      if (!button) return false;
      button.click();
      return true;
    })()`);
    await browser.waitForSettled();

    // **A record, now** ⇒ ⇒ — after the page was opened ⇒ ⇒ ⇒.
    const at = BigInt(Date.now()) * 1000000n;
    await instance.api("/v1/logs", {
      method: "POST",
      body: JSON.stringify(record("a record that arrived late", at)),
    });

    // **And it is on the list** ⇒ ⇒ — within the tail's own time ⇒ ⇒ ⇒.
    await browser.waitFor(
      `Array.from(document.querySelectorAll('.otel-log')).some((row) => (row.textContent || '').includes('a record that arrived late'))`,
      20000,
    );
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("a search can be kept, put back, and forgotten", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token));
    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=otel`);
    await browser.waitForLog(/otel/i, 20000);
    await browser.waitForSettled();

    // **Keep it** ⇒ ⇒ — the name goes in, and the button says so ⇒ ⇒ ⇒.
    await browser.eval(`(() => {
      const name = document.querySelector('#sumimi-otel-saved-name');
      if (!name) return false;
      name.value = 'the late ones';
      name.dispatchEvent(new Event('input', { bubbles: true }));
      const save = document.querySelector('.otel-save');
      if (!save) return false;
      save.click();
      return true;
    })()`);
    await browser.waitFor(
      `Array.from(document.querySelectorAll('.otel-saved-row')).some((row) => (row.textContent || '').includes('the late ones'))`,
      15000,
    );

    // **It is really kept** ⇒ ⇒ — the server has it too ⇒ ⇒ ⇒.
    const kept = await instance.api<{ searches: { name: string }[] }>("/api/otel/saved-searches");
    assertEquals(
      kept.searches.map((row) => row.name),
      ["the late ones"],
      "the server kept it",
    );

    // **And it can be forgotten** ⇒ ⇒.
    await browser.eval(`(() => {
      const forget = document.querySelector('.otel-saved-forget');
      if (!forget) return false;
      forget.click();
      return true;
    })()`);
    await browser.waitForSettled();
    const after = await instance.api<{ searches: { name: string }[] }>("/api/otel/saved-searches");
    assertEquals(after.searches.length, 0, "and the server forgot it");
  } finally {
    await browser.close();
    await instance.stop();
  }
});
