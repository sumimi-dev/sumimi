// The panel's arithmetic, tested without a browser.
//
// The file the browser runs is the file this test runs: the dashboard hands
// its pure part to the window, and the test reads it from there. **A test
// that copies the code is a test of the copy** — so this one does not.
//
// The numbers here are the ones a reader sees: the tiles, the tables, the
// chart's axis. **A number that is wrong on the screen is wrong in the
// product** — and these are the numbers that are wrong without anybody
// noticing.

import { assertEquals } from "@std/assert";

/** The clock the test reads the times in. */
Deno.env.set("TZ", "UTC");

// **The file is imported for what it does** — the dashboard hands its pure
// part to the window, and the test reads it from there.
await import("../../js/sumimi-app.js");
// **The uptime is a file of its own** — and it hands out its own pure part.
await import("../../js/sumimi-uptime.js");

const core = (globalThis as unknown as {
  SUMIMI_CORE: Record<string, (...args: unknown[]) => unknown>;
}).SUMIMI_CORE;

const num = core.num as (value: unknown) => string;
const smartNum = core.smartNum as (value: unknown) => string;
const compactNum = core.compactNum as (value: unknown) => string;
const duration = core.duration as (value: unknown) => string;
const bytes = core.bytes as (value: unknown) => string;
const shortUrl = core.shortUrl as (value: unknown) => string;
const dateInput = core.dateInput as (value: Date) => string;
const granularityFor = core.granularityFor as (
  window: { start: number; end: number },
) => string;
const bucketText = core.bucketText as (at: number) => string;
const nextBucket = core.nextBucket as (at: number, kind: string) => number;
const bucketSpan = core.bucketSpan as (kind: string, at: number) => number;
const fillBuckets = core.fillBuckets as (
  series: { date: string; value: number }[],
  window: { start: number; end: number; everything?: boolean },
) => { date: string; name: string; value: number }[];
// **The uptime file is mounted** — the app does it in the browser, and the
// test does it here, with the same kit (the pure part of the app, and
// nothing else).
const uptimeModule = (globalThis as unknown as {
  SumimiUptime: { mount: (kit: Record<string, unknown>) => void };
  SUMIMI_UPTIME_CORE: Record<string, (...args: unknown[]) => unknown>;
}).SumimiUptime;

uptimeModule.mount({
  el: () => ({}),
  t: (key: string) => key,
  request: () => Promise.resolve({}),
  state: {},
  trace: () => {},
  num: core.num,
  latency: () => "",
  clear: () => {},
  writeHashState: () => {},
  renderShell: () => {},
  syncTitle: () => {},
  scheduleRefresh: () => {},
  rangeWindow: () => ({ start: 0, end: 0 }),
  granularityFor: core.granularityFor,
  bucketStart: core.bucketStart,
  nextBucket: core.nextBucket,
  momentLabel: core.bucketText,
  errorMessage: (error: unknown) => String(error),
  getWallRoot: () => null,
  ready: () => {}
});

const uptimeCore = (globalThis as unknown as {
  SUMIMI_UPTIME_CORE: Record<string, (...args: unknown[]) => unknown>;
}).SUMIMI_UPTIME_CORE;

const uptimeBuckets = uptimeCore.uptimeBuckets as (
  checks: { at: string; status: number; networkOk?: boolean | null }[],
  window: { start: number; end: number },
) => { start: number; count: number; up: number; down: number; unknown: number; state: string }[];
const niceScale = core.niceScale as (
  values: number[],
  fromZero?: boolean,
) => { max: number; step: number };

Deno.test("a number is written out in full", () => {
  assertEquals(num(0), "0");
  assertEquals(num(999), "999");
  assertEquals(num(1234), "1,234");
  assertEquals(num(1234567), "1,234,567");
  assertEquals(num("not a number"), "0");
  assertEquals(num(null), "0");
});

Deno.test("a small number is written out, a big one is not", () => {
  // **Under ten thousand it is written out** — a reader can count on it.
  assertEquals(smartNum(9999), "9,999");
  assertEquals(smartNum(10000), "10K");
  assertEquals(smartNum(12345), "12.3K");
  assertEquals(smartNum(999999), "1000K");
  assertEquals(smartNum(1000000), "1M");
  assertEquals(smartNum(2247853), "2.2M");
});

Deno.test("the abbreviation keeps four digits", () => {
  assertEquals(compactNum(999), "999");
  assertEquals(compactNum(1000), "1K");
  assertEquals(compactNum(1234), "1.2K");
  assertEquals(compactNum(99999), "100K");
  assertEquals(compactNum(100000), "100K");
  assertEquals(compactNum(999999), "1000K");
  assertEquals(compactNum(1234567890), "1.2B");
});

Deno.test("a duration is hours, minutes and seconds", () => {
  assertEquals(duration(0), "0s");
  assertEquals(duration(30), "30s");
  assertEquals(duration(90), "1m 30s");
  assertEquals(duration(3600), "1h 0m");
  assertEquals(duration(3661), "1h 1m");
  assertEquals(duration(-5), "0s");
});

Deno.test("a size is in bytes, in the units a reader knows", () => {
  assertEquals(bytes(0), "0 B");
  assertEquals(bytes(512), "512 B");
  assertEquals(bytes(1024), "1.0 KB");
  assertEquals(bytes(1536), "1.5 KB");
  assertEquals(bytes(1024 * 1024), "1.0 MB");
  assertEquals(bytes(1024 * 1024 * 1024), "1.0 GB");
});

Deno.test("a long url is shortened, and says so", () => {
  assertEquals(shortUrl("/a"), "/a");
  assertEquals(shortUrl(""), "—");
  const long = "/" + "x".repeat(80);
  assertEquals(shortUrl(long).length, 58);
  assertEquals(shortUrl(long).endsWith("…"), true);
});

Deno.test("a date is the day it is on", () => {
  assertEquals(dateInput(new Date(Date.UTC(2026, 10, 3, 18, 0, 0))), "2026-11-03");
});

Deno.test("the sampling follows the window", () => {
  // **Two days and less is by the hour**, ninety days and less by the day,
  // two years and less by the week, and longer by the month.
  const span = (days: number) => ({ start: 0, end: days * 86400000 });
  assertEquals(granularityFor(span(2)), "hour");
  assertEquals(granularityFor(span(90)), "day");
  assertEquals(granularityFor(span(730)), "week");
  assertEquals(granularityFor(span(731)), "month");
});

Deno.test("a bucket is a moment, and the next one is its neighbour", () => {
  const noon = Date.UTC(2026, 10, 3, 12, 0, 0);
  assertEquals(bucketText(noon), "2026-11-03T12:00:00Z");
  assertEquals(nextBucket(noon, "hour"), noon + 3600000);
  assertEquals(nextBucket(noon, "day"), noon + 86400000);
  assertEquals(nextBucket(noon, "week"), noon + 7 * 86400000);
  assertEquals(bucketSpan("hour", noon), 3600000);
  assertEquals(bucketSpan("day", noon), 86400000);
  assertEquals(bucketSpan("week", noon), 7 * 86400000);
});

Deno.test("the gaps in the series are filled with zeroes", () => {
  // **The server sends the buckets that have rows** — the chart needs one
  // strip, so the gaps are filled.
  const start = Date.UTC(2026, 10, 1, 0, 0, 0);
  const end = Date.UTC(2026, 10, 4, 0, 0, 0);
  const filled = fillBuckets([
    { date: "2026-11-01T00:00:00Z", value: 3 },
    { date: "2026-11-03T00:00:00Z", value: 5 },
  ], { start, end });

  assertEquals(filled.length, 3);
  assertEquals(filled.map((point) => point.value), [3, 0, 5]);
});

Deno.test("the strip is the window, not the part of it that has rows", () => {
  // **The chart says "the last thirty days"** — so its axis is thirty days
  // long, even when the traffic only came on one of them.
  const start = Date.UTC(2026, 10, 1, 0, 0, 0);
  const end = Date.UTC(2026, 10, 31, 0, 0, 0);
  const filled = fillBuckets([
    { date: "2026-11-10T00:00:00Z", value: 4 },
  ], { start, end });

  assertEquals(filled.length, 30, "thirty buckets, whatever the data says");
  assertEquals(filled[0].value, 0, "the days before the traffic are zero");
  assertEquals(filled[9].value, 4, "the day with the traffic has it");
  assertEquals(filled[29].value, 0, "the days after it are zero");
});

Deno.test("the window of everything is the data's own extent", () => {
  // **The reader asked for everything** — not for the years before the
  // instance existed. So the strip begins the bucket the first row was
  // written in. (Fifty-six years are read by the month — the server's own
  // rule for a window that long — so the buckets are months.)
  const end = Date.UTC(2026, 10, 31, 0, 0, 0);
  const filled = fillBuckets([
    { date: "2026-09-01T00:00:00Z", value: 4 },
    { date: "2026-10-01T00:00:00Z", value: 6 },
  ], { start: 0, end, everything: true });

  assertEquals(filled.length, 3, "from the first month to the last");
  assertEquals(filled[0].name, "2026-09-01T00:00:00Z", "the first month with a row");
  assertEquals(filled[0].value, 4);
  assertEquals(filled[1].value, 6);
  assertEquals(filled[2].name, "2026-11-01T00:00:00Z", "the month the window ends in");
  assertEquals(filled[2].value, 0, "the months after the traffic are zero");
});

Deno.test("a site nobody has visited has no strip", () => {
  // **Nothing is not zero** — a site with no rows at all has no extent, so
  // the window of everything draws nothing (and not fifty-six years of
  // zeroes, which would claim the years before the instance existed).
  const end = Date.UTC(2026, 10, 31, 0, 0, 0);
  assertEquals(fillBuckets([], { start: 0, end, everything: true }).length, 0);
});

Deno.test("the strip of a week starts on Monday", () => {
  // **The server's week starts on Monday** — so the strip does too, and the
  // first bucket is the Monday of the week the window opens in.
  const start = Date.UTC(2026, 0, 1, 0, 0, 0);   // the first of January
  const end = Date.UTC(2026, 5, 1, 0, 0, 0);     // the first of June
  const filled = fillBuckets([], { start, end });

  assertEquals(filled.length, 22, "twenty-two Mondays");
  assertEquals(filled[0].name, "2025-12-29T00:00:00Z", "the Monday of the first week");
  assertEquals(filled[1].name, "2026-01-05T00:00:00Z", "the Monday of the second");
  assertEquals(filled[filled.length - 1].name, "2026-05-25T00:00:00Z", "the last Monday");
});

Deno.test("the uptime bar is one bar per bucket", () => {
  // **The buckets are the window's** ⇒ ⇒ (a day is a day and an hour is an
  // hour ⇒ ⇒ — the same rule the chart's strip uses ⇒ ⇒).
  const start = Date.UTC(2026, 10, 1, 0, 0, 0);
  const end = Date.UTC(2026, 10, 4, 0, 0, 0);
  const buckets = uptimeBuckets([
    { at: "2026-11-01T01:00:00", status: 1 },
    { at: "2026-11-01T05:00:00", status: 0 },
    { at: "2026-11-02T06:00:00", status: 1 },
  ], { start, end });

  assertEquals(buckets.length, 3, "three days — the window");
  assertEquals(buckets[0].count, 2, "the first day has two checks");
  assertEquals(buckets[0].state, "down", "a day in which the site was down is down");
  assertEquals(buckets[1].state, "up", "the second day was up");
  assertEquals(buckets[2].state, "unknown", "the third day had no checks at all — it says nothing");
});

Deno.test("a bucket in which we were offline is not a bucket in which the site was down", () => {
  const start = Date.UTC(2026, 10, 1, 0, 0, 0);
  const end = Date.UTC(2026, 10, 4, 0, 0, 0);
  const buckets = uptimeBuckets([
    { at: "2026-11-01T01:00:00", status: 0, networkOk: false },
  ], { start, end });

  assertEquals(buckets.length, 3, "three days — the window");
  assertEquals(buckets[0].state, "unknown", "we were offline — it says nothing about the site");
  assertEquals(buckets[0].unknown, 1);
  assertEquals(buckets[1].state, "unknown", "and a day with no checks says nothing either");
});

Deno.test("a pending row is not a day in which the site was down", () => {
  const start = Date.UTC(2026, 10, 1, 0, 0, 0);
  const end = Date.UTC(2026, 10, 4, 0, 0, 0);
  const buckets = uptimeBuckets([
    // A round that tried twice and then answered: the tries are pending.
    { at: "2026-11-01T01:00:00", status: 2, networkOk: null },
    { at: "2026-11-01T01:00:05", status: 2, networkOk: null },
    { at: "2026-11-01T01:00:10", status: 1, networkOk: null },
  ], { start, end });

  assertEquals(buckets[0].state, "up", "the round answered, so the day was up");
  assertEquals(buckets[0].count, 1, "only the verdict is a check");
  assertEquals(buckets[0].down, 0, "and nothing was down");
});

Deno.test("a day we could not read is not a day in which the site was down", () => {
  const start = Date.UTC(2026, 10, 1, 0, 0, 0);
  const end = Date.UTC(2026, 10, 4, 0, 0, 0);
  const buckets = uptimeBuckets([
    // A kind of monitor we have no probe for: we cannot say anything.
    { at: "2026-11-01T01:00:00", status: 4, networkOk: null },
  ], { start, end });

  assertEquals(buckets[0].state, "unknown", "we could not ask, so it says nothing");
  assertEquals(buckets[0].unknown, 1);
  assertEquals(buckets[0].down, 0, "and nothing was down");
});

Deno.test("the axis is a round number", () => {
  // **The axis is a number a reader can read** — the top is round, and the
  // step divides it.
  const scale = niceScale([0, 7, 23], true);
  assertEquals(scale.max % scale.step, 0, `${scale.max} is not a multiple of ${scale.step}`);
  assertEquals(scale.max >= 23, true, "the top is above the biggest bar");
});
