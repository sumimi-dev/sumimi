// The health page — **the numbers it says, and the picture it draws.**
//
// The page answers one question: *is the instance all right.* So every test
// here asks that question a different way: the verdict at the top, the
// gauges under it, the curves beside them, and the window the reader picks.

import { assertEquals } from "@std/assert";

import { Browser } from "../lib/browser.ts";
import { startInstance } from "../lib/instance.ts";

/** The session and the clock, planted before the dashboard reads them. */
function plant(token: string, asOf: number): string {
  return `
    try { localStorage.setItem('sumimi.token', ${JSON.stringify(token)}); } catch (e) {}
    try { localStorage.setItem('sumimi.lang', 'en'); } catch (e) {}
    (() => {
      const FIXED = ${asOf};
      const Real = Date;
      class Frozen extends Real {
        constructor(...args) { super(...(args.length ? args : [FIXED])); }
        static now() { return FIXED; }
      }
      globalThis.Date = Frozen;
    })();
  `;
}

/** Open the self-check and wait until it has settled. */
async function openHealth(browser: Browser, url: string): Promise<void> {
  await browser.goto(url);
  await browser.waitForLog(/load the health/);
  await browser.waitForSettled();
}

/** The three gauges, as the page drew them. */
async function gauges(browser: Browser): Promise<{ label: string; value: string; bar: string; note: string }[]> {
  return await browser.eval(`(() => {
    const out = [];
    for (const box of document.querySelectorAll('.gauge')) {
      out.push({
        label: box.querySelector('.tv-label').textContent.trim(),
        value: box.querySelector('.gauge-value').textContent.trim(),
        bar: box.querySelector('.gauge-bar span').style.width,
        note: box.querySelector('.gauge-note').textContent.trim()
      });
    }
    return out;
  })()`);
}

Deno.test("the page says whether the instance is all right", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await openHealth(browser, `${instance.url}/#view=status`);

    // **The page concludes** ⇒ ⇒ (a page that only describes leaves the
    // reader to do the concluding ⇒ ⇒ — and the conclusion is one line ⇒ ⇒).
    const verdict = await browser.text('.verdict');
    assertEquals(verdict.length > 0, true, "the page says something at the top");

    // **And the line is one of the answers** ⇒ ⇒ (the instance's own ⇒ ⇒ —
    // the machine is fine ⇒ ⇒, so the page says so ⇒ ⇒).
    const status = await instance.api<{ warnings: { kind: string; message: string }[] }>("/api/status");
    if (!status.warnings.length) {
      assertEquals(verdict, "Everything is OK");
    } else {
      assertEquals(verdict, "Something needs attention");
    }
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the disk gauge is how full the disk is", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await openHealth(browser, `${instance.url}/#view=status`);

    const status = await instance.api<{ disk: { free: number; total: number } }>("/api/status");
    const used = Math.round(((status.disk.total - status.disk.free) / status.disk.total) * 100);

    const drawn = await gauges(browser);
    const disk = drawn.find((gauge) => gauge.label.includes("disk"));
    assertEquals(disk !== undefined, true, "the disk has a gauge");

    // **The bar and the note are the same number** ⇒ ⇒ (the bar was the free
    // space and the note said free ⇒ ⇒ — so a bar that was half full and a
    // note that said "free" were the same fact told twice, and only one of
    // them read as trouble ⇒ ⇒).
    assertEquals(disk!.bar, used + "%", "the bar is the disk's used part");
    assertEquals(disk!.note.includes(used + "%"), true, `the note says the same: ${disk!.note}`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the load is a number of cores", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await openHealth(browser, `${instance.url}/#view=status`);

    const status = await instance.api<{ load: { one: number | null; cores: number } }>("/api/status");
    const drawn = await gauges(browser);
    const busy = drawn.find((gauge) => gauge.label.includes("busy"));
    assertEquals(busy !== undefined, true, "the machine has a gauge");

    // **The note is the load and the cores, with a space between them**
    // ⇒ ⇒ (they were glued together ⇒ ⇒ — "2.59" + "16" + " cores" ⇒ ⇒ —
    // so the note read "2.5916 cores" ⇒ ⇒).
    assertEquals(
      /^[\d.]+ of \d+ cores$/.test(busy!.note),
      true,
      `the note reads: ${busy!.note}`,
    );
    if (status.load.one !== null) {
      assertEquals(busy!.note.startsWith(status.load.one.toFixed(2)), true, busy!.note);
    }
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the chart has two wings, and its axes do not lie", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await openHealth(browser, `${instance.url}/#view=status`);

    const wings = await browser.eval<{ title: string; left: string[]; right: string[]; curves: number; thresholds: number }[]>(
      `(() => {
        const out = [];
        for (const svg of document.querySelectorAll('.health-chart')) {
          const labels = Array.from(svg.querySelectorAll('text.chart-axis'));
          out.push({
            title: svg.getAttribute('aria-label'),
            left: labels.filter(t => t.getAttribute('text-anchor') === 'end').map(t => t.textContent.trim()),
            right: labels.filter(t => t.getAttribute('text-anchor') === 'start').map(t => t.textContent.trim()),
            curves: svg.querySelectorAll('path.chart-line').length,
            thresholds: svg.querySelectorAll('line.chart-threshold').length
          });
        }
        return out;
      })()`,
    );

    // **Two wings, two curves each** ⇒ ⇒ (the page's shape ⇒ ⇒ — the work on
    // top ⇒ ⇒, the machine below ⇒ ⇒).
    assertEquals(wings.length, 2, "the chart has two wings");
    wings.forEach((wing) => {
      assertEquals(wing.curves, 2, `${wing.title}: two curves`);
      assertEquals(wing.title.length > 0, true, "the wing is named");
    });

    // **The axis does not say the same number twice** ⇒ ⇒ (rounding the
    // middle into the top made it read "0, 1, 1" ⇒ ⇒ — a scale that lies
    // about itself ⇒ ⇒).
    wings.forEach((wing) => {
      [wing.left, wing.right].forEach((axis) => {
        const numbers = axis.filter((text) => /^[-\d.]+%?$/.test(text));
        const unique = new Set(numbers);
        assertEquals(unique.size, numbers.length, `${wing.title}: ${axis.join(" ")}`);
      });
    });

    // **The line where it warns is drawn** ⇒ ⇒ (the thresholds are in the
    // answer the instance gave ⇒ ⇒ — and a curve can be over a line that is
    // not on the screen only in the reader's head ⇒ ⇒).
    const machine = wings[1];
    assertEquals(machine.thresholds, 2, "the machine's wing has the two warning lines");
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the reader can read a number off the chart", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await openHealth(browser, `${instance.url}/#view=status`);

    // **The pointer over the curve says what the bucket holds** ⇒ ⇒ (the
    // values were written for this ⇒ ⇒ — and nobody called them ⇒ ⇒) ⇒ ⇒.
    const tip = await browser.eval<{ on: boolean; text: string }>(`(() => {
      const svg = document.querySelector('.health-chart');
      if (!svg) return { on: false, text: '' };
      const box = svg.getBoundingClientRect();
      svg.dispatchEvent(new MouseEvent('mousemove', {
        clientX: box.left + box.width / 2,
        clientY: box.top + box.height / 2,
        bubbles: true
      }));
      const node = document.querySelector('.chart-tip');
      return { on: !!node && node.classList.contains('is-on'), text: node ? node.textContent : '' };
    })()`);

    assertEquals(tip.on, true, "the tip is on");
    assertEquals(tip.text.length > 0, true, "the tip says something");
    assertEquals(/\d/.test(tip.text), true, `the tip carries a number: ${tip.text}`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});

Deno.test("the reader chooses the window", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token, instance.clock));
    await openHealth(browser, `${instance.url}/#view=status`);

    // **The window is named** ⇒ ⇒ (the page says which window it shows ⇒ ⇒).
    const windows = await browser.eval<string[]>(
      `Array.from(document.querySelectorAll('.range-tabs button')).map(b => b.textContent.trim())`,
    );
    assertEquals(windows.length, 4, "four windows to choose from");
    assertEquals(await browser.text('.status-chart-head .tv-label'), "The last day");

    // **And choosing one changes it** ⇒ ⇒ (the samples for a month are in
    // the table ⇒ ⇒ — so the window is the reader's ⇒ ⇒).
    await browser.eval(`(() => {
      const buttons = Array.from(document.querySelectorAll('.range-tabs button'));
      const seven = buttons.find(b => b.textContent.trim() === '7 d');
      seven.click();
      return true;
    })()`);
    await browser.waitFor(`(() => {
      const label = document.querySelector('.status-chart-head .tv-label');
      return label && label.textContent.trim() === 'The last seven days';
    })()`);
    assertEquals(await browser.text('.status-chart-head .tv-label'), "The last seven days");
  } finally {
    await browser.close();
    await instance.stop();
  }
});
