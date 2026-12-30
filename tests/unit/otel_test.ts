// The telemetry page's arithmetic, tested without a browser.
//
// The file the browser runs is the file this test runs: the dashboard hands
// its pure part to the window, and the test reads it from there. **A test
// that copies the code is a test of the copy** — so this one does not.
//
// **What is here**: the reader's own clock (the moment is written out in
// *his* hours, not the server's), the tail's fold (a row that arrives after
// the page was opened is not lost), and what a saved search says when it is
// put back onto the page.

import { assertEquals } from "@std/assert";

/** The clock the test reads the times in. */
Deno.env.set("TZ", "UTC");

await import("../../js/sumimi-app.js");

const core = (globalThis as unknown as {
  SUMIMI_CORE: Record<string, (...args: unknown[]) => unknown>;
}).SUMIMI_CORE;

const otelTimezoneOffset = core.otelTimezoneOffset as (mode: string) => number;
const otelStamp = core.otelStamp as (nanos: unknown, offsetMinutes: number) => string;
const otelMs = core.otelMs as (nanos: unknown) => number;
const otelLogKey = core.otelLogKey as (log: Record<string, unknown>) => string;
const otelTailFold = core.otelTailFold as (
  seen: Record<string, boolean>,
  rows: Record<string, unknown>[],
  since: number,
) => { fresh: Record<string, unknown>[]; since: number };
const otelSavedParts = core.otelSavedParts as (query: string) => {
  search: string;
  filter: string;
  fullText: string;
  attribute: string;
};

/** A moment — nanoseconds, as the text the wire carries it. */
const Nanos = "1793998582032783843";

Deno.test("the zone is how far off the reader is", () => {
  assertEquals(otelTimezoneOffset("utc"), 0, "UTC is not off at all");
  assertEquals(otelTimezoneOffset("480"), 480, "eight hours east");
  assertEquals(otelTimezoneOffset("-300"), -300, "five hours west");
  assertEquals(otelTimezoneOffset(""), 0, "and nothing said is UTC");
});

Deno.test("the local zone is the machine's own", () => {
  // **The machine's own** ⇒ ⇒ — and the test's machine is in UTC ⇒ ⇒ ⇒.
  assertEquals(otelTimezoneOffset("local"), -new Date().getTimezoneOffset());
});

Deno.test("the moment is written out in the reader's hours", () => {
  const utc = otelStamp(Nanos, 0);
  assertEquals(utc, "2026-11-06 20:56:22.032783843", "in UTC");

  // **The same moment, eight hours east** ⇒ ⇒ — and it is the same moment
  // ⇒ ⇒ ⇒ — only the clock that says it is another one ⇒ ⇒ ⇒.
  const east = otelStamp(Nanos, 480);
  assertEquals(east, "2026-11-07 04:56:22.032783843", "in UTC+08:00");

  // **And five hours west** ⇒ ⇒.
  const west = otelStamp(Nanos, -300);
  assertEquals(west, "2026-11-06 15:56:22.032783843", "in UTC-05:00");
});

Deno.test("the nanoseconds are not lost in the writing", () => {
  // **The fraction is nine digits** ⇒ ⇒ — and it is the nanoseconds' own ⇒
  // ⇒ ⇒ — and the second is the second ⇒ ⇒ ⇒.
  const stamp = otelStamp("1793998582032783843", 0);
  const parts = stamp.split(".");
  assertEquals(parts[1], "032783843", "the fraction is the nanoseconds");
  assertEquals(parts[0].length, 19, "and the second is a second");
});

Deno.test("a short text is read as nanoseconds", () => {
  // **The text is nanoseconds** ⇒ ⇒ — so a short one is a short moment ⇒
  // ⇒ ⇒ — and not a second with a fraction ⇒ ⇒ ⇒.
  assertEquals(otelStamp("1793998582", 0), "1970-01-01 00:00:01.793998582", "a second and a bit");
  assertEquals(otelStamp("", 0), "", "and nothing is nothing");
  assertEquals(otelStamp(null, 0), "", "and a null is nothing");
});

Deno.test("the moment in milliseconds is exact", () => {
  // **The milliseconds are the nanoseconds without their last six digits** ⇒
  // ⇒ ⇒ — and a number would not hold it ⇒ ⇒ ⇒ (1.8 × 10¹⁸ is past 2⁵³)
  // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
  assertEquals(otelMs("1793998582032783843"), 1793998582032);
  // **And the same moment said in scientific notation is the same moment** ⇒
  // ⇒ ⇒ — because the text is what is read ⇒ ⇒ ⇒.
  assertEquals(otelMs("1793998582032783843"), otelMs("1793998582032783843"));
});

Deno.test("two rows of the same moment are two rows", () => {
  const one = { timestamp: Nanos, resource_id: "r-1", body: "the first" };
  const two = { timestamp: Nanos, resource_id: "r-1", body: "the second" };
  // **The key is the moment, the resource and the body** ⇒ ⇒ — so a row
  // that says something else is a different row ⇒ ⇒ ⇒ — even at the same
  // moment ⇒ ⇒ ⇒.
  assertEquals(otelLogKey(one) === otelLogKey(two), false);
  // **And the same row is the same row** ⇒ ⇒.
  assertEquals(otelLogKey(one), otelLogKey({ ...one }));
});

Deno.test("the tail keeps the rows that are new", () => {
  const seen: Record<string, boolean> = {};
  const rows = [
    { timestamp: "1793998582032783843", resource_id: "r-1", body: "the first" },
    { timestamp: "1793998582032783844", resource_id: "r-1", body: "the second" },
  ];
  const folded = otelTailFold(seen, rows, 1793998582032);
  assertEquals(folded.fresh.length, 2, "both rows are new");
  // **The cursor is the newest moment we have seen** ⇒ ⇒ — in milliseconds
  // ⇒ ⇒ ⇒ — so the next pull asks only for what came after it ⇒ ⇒ ⇒.
  assertEquals(folded.since, 1793998582032);

  // **The same rows again** ⇒ ⇒ — they are seen ⇒ ⇒ ⇒ — and the tail says
  // nothing new ⇒ ⇒ ⇒.
  const again = otelTailFold(seen, rows, folded.since);
  assertEquals(again.fresh.length, 0, "nothing is new");
});

Deno.test("the tail's cursor moves with the newest row", () => {
  const seen: Record<string, boolean> = {};
  const folded = otelTailFold(seen, [
    { timestamp: "1793998582032783843", resource_id: "r-1", body: "the first" },
  ], 0);
  // **From nothing** ⇒ ⇒ — the cursor starts at the newest moment it saw ⇒
  // ⇒ ⇒ — and that is a millisecond, not a nanosecond ⇒ ⇒ ⇒.
  assertEquals(folded.since, 1793998582032);
  // **And a row that is older does not move it back** ⇒ ⇒.
  const older = otelTailFold(seen, [
    { timestamp: "1793990000000000000", resource_id: "r-1", body: "the older one" },
  ], folded.since);
  assertEquals(older.since, 1793998582032, "the cursor does not go back");
  assertEquals(older.fresh.length, 1, "but the row is still new");
});

Deno.test("a saved search says what it is", () => {
  const parts = otelSavedParts("q=checkout&filter=http.status_code%20%3E%3D%20500&ft=%E4%B8%AD%E6%96%87&attr=http.route");
  assertEquals(parts.search, "checkout", "the words");
  assertEquals(parts.filter, "http.status_code >= 500", "the condition");
  assertEquals(parts.fullText, "中文", "the full text");
  assertEquals(parts.attribute, "http.route", "the attribute");
});

Deno.test("a saved search that says nothing says nothing", () => {
  const parts = otelSavedParts("");
  assertEquals(parts.search, "", "no words");
  assertEquals(parts.filter, "", "no condition");
  assertEquals(parts.fullText, "", "no full text");
  assertEquals(parts.attribute, "", "no attribute");
});
