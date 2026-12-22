// The e2e suite: **the whole path, once, from the outside.**
//
// The other e2e tests drive the **dashboard** — a real browser against a real
// instance ⇒ ⇒ ⇒ and they say whether the page reacts. ⇒ ⇒ ⇒ This one drives
// the **product's own path** ⇒ ⇒ ⇒:
//
//   log in → make a site → send an event → read the report back
//
// ⇒ ⇒ ⇒ and it is the only test that walks the whole path in one go ⇒ ⇒ ⇒ —
// the pieces are tested elsewhere (the collector in the service's tests, the
// reports in the engine's tests, the page in the browser's tests) ⇒ ⇒ ⇒ but
// the **seams** — the login, the site's own id, the writer's flush, the
// report's window — are only crossed here ⇒ ⇒ ⇒.
//
// ⇒ ⇒ ⇒ **It can be run again and again**: the instance is a throwaway (a
// temporary directory, a port of its own, and it is taken away at the end) ⇒
// ⇒ ⇒ and nothing in it depends on the wall clock or on the network ⇒ ⇒ ⇒.
//
// ⇒ ⇒ ⇒ **It runs on both engines** ⇒ ⇒ ⇒ — DuckDB is the product's own,
// SQLite is the simpler one ⇒ ⇒ ⇒ — because a flow that only runs on one of
// them has only proved one of them ⇒ ⇒ ⇒.

import { assertEquals } from "@std/assert";

import { startInstance } from "../lib/instance.ts";

/** The page the event is for — a path of its own, so it can be found. */
const PAGE = "/the-e2e-flow";

/** Sleep — the writer flushes on its own schedule. */
function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** The whole path, on the engine that is named. */
async function theFlow(backend: "sqlite" | "duckdb"): Promise<void> {
  const instance = await startInstance({ backend });
  try {
    // **The log in** — the fixture did it, and the token is what every other
    // call carries ⇒ ⇒ (a flow that logs in again proves nothing new, but a
    // flow that *uses* the session proves the session works ⇒ ⇒).
    const me = await instance.api<{ username: string }>("/api/me");
    assertEquals(me.username, "admin", "the session is the admin's");

    // **The site** — made through the API, so the id in the event is the id
    // the product gave it ⇒ ⇒ (not one the test made up ⇒ ⇒).
    const created = await instance.api<{ websiteId: string }>("/api/websites", {
      method: "POST",
      body: JSON.stringify({ name: "The Flow", domain: "flow.example.com" }),
    });
    assertEquals(typeof created.websiteId, "string", "the site has an id");

    // **The event** — sent the way a browser sends it ⇒ ⇒ (the Umami shape ⇒
    // ⇒ the same one the collector documents ⇒ ⇒).
    const sent = await fetch(`${instance.url}/api/send`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        type: "pageview",
        payload: {
          website: created.websiteId,
          url: PAGE,
          title: "The flow",
          hostname: "flow.example.com",
          language: "en-US",
          screen: "1920x1080",
          sessionId: "the-e2e-visitor",
        },
      }),
    });
    assertEquals(sent.status, 200, "the event was accepted");
    const answer = await sent.json();
    assertEquals(
      typeof answer.sessionId,
      "string",
      "the collector answered with the visitor's id",
    );

    // **The report** — the writer flushes on its own schedule ⇒ ⇒ ⇒ so the
    // report is asked again until the event is in it ⇒ ⇒ ⇒ (the wait is
    // bounded ⇒ ⇒ ⇒ and the test fails if the bound is passed ⇒ ⇒ ⇒ — it
    // never waits forever ⇒ ⇒ ⇒).
    //
    // ⇒ ⇒ ⇒ A request that fails on the way (a busy machine ⇒ ⇒ ⇒) is not
    // the answer ⇒ ⇒ ⇒ ⇒ so it is asked again ⇒ ⇒ ⇒ ⇒ — the bound is what
    // ends the waiting ⇒ ⇒ ⇒ ⇒.
    const deadline = Date.now() + 120000;
    let pageviews = 0;
    let last = "";
    for (;;) {
      try {
        const stats = await instance.api<{
          pageviews: { value: number };
        }>(`/api/websites/${created.websiteId}/stats`);
        pageviews = stats.pageviews.value;
        if (pageviews >= 1) break;
        last = `the report says ${pageviews} page views`;
      } catch (error) {
        last = `the report did not answer: ${error}`;
      }
      if (Date.now() > deadline) {
        throw new Error(`the event never showed up in the report — ${last}`);
      }
      await sleep(250);
    }
    assertEquals(pageviews, 1, "the report counts the one event that was sent");

    // **The breakdown** — and the page is in it ⇒ ⇒ (the report answered, but
    // the wrong report would answer too ⇒ ⇒).
    const pages = await instance.api<{ name: string; value: number }[]>(
      `/api/websites/${created.websiteId}/stats/pages`,
    );
    const found = pages.find((row) => row.name === PAGE);
    assertEquals(
      found !== undefined,
      true,
      `the page is in the breakdown: ${JSON.stringify(pages)}`,
    );
    assertEquals(found!.value, 1, "the page is counted once");

    // **And the instance is still the one it was** — the flow did not break
    // it ⇒ ⇒ (a site made through the API is a site of the instance ⇒ ⇒).
    const websites = await instance.api<{ id: string }[]>("/api/websites");
    assertEquals(
      websites.some((site) => site.id === created.websiteId),
      true,
      "the site is in the instance's list",
    );
  } finally {
    await instance.stop();
  }
}

Deno.test("the flow on SQLite: log in, send an event, read the report", async () => {
  await theFlow("sqlite");
});

Deno.test("the flow on DuckDB: log in, send an event, read the report", async () => {
  await theFlow("duckdb");
});
