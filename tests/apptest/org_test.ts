// The organizations — **the tenant, the people in it, and the websites.**
//
// The org is the tenant: the accounts that are its members are the ones who
// see its websites. The page is the account's own — the organizations it
// belongs to, the way into one, and the way to make one.

import { assertEquals } from "@std/assert";

import { Browser } from "../lib/browser.ts";
import { startInstance } from "../lib/instance.ts";

/** The session, planted before the dashboard reads it. */
function plant(token: string): string {
  return `
    try { localStorage.setItem('sumimi.token', ${JSON.stringify(token)}); } catch (e) {}
    try { localStorage.setItem('sumimi.lang', 'en'); } catch (e) {}
  `;
}

/** The organizations page, as the page drew it. */
async function orgPage(browser: Browser) {
  return await browser.eval<{
    headings: string[];
    items: string[];
    join: boolean;
    create: boolean;
  }>(`(() => {
    return {
      headings: Array.from(document.querySelectorAll('.page-body-inner h2, .page-body-inner h3'))
        .map(n => (n.textContent || '').trim()),
      items: Array.from(document.querySelectorAll('.org-list .org-item-name'))
        .map(n => (n.textContent || '').trim()),
      join: !!Array.from(document.querySelectorAll('.org-form h3'))
        .find(n => (n.textContent || '').includes('Join')),
      create: !!Array.from(document.querySelectorAll('.org-form h3'))
        .find(n => (n.textContent || '').includes('Create'))
    };
  })()`);
}

Deno.test("the organizations page is the account's own", async () => {
  const instance = await startInstance();
  const browser = await Browser.launch();
  try {
    await browser.initScript(plant(instance.token));

    // --- the page ---
    await browser.goto(`${instance.url}/?cb=${Date.now()}#view=org`);
    await browser.waitForSettled();
    const page = await orgPage(browser);

    // **The way in and the way to make one** ⇒ ⇒ (both are on the page
    // ⇒ ⇒ — they are the two things a reader who has no organization wants
    // ⇒ ⇒) ⇒ ⇒.
    assertEquals(page.join, true, "the page offers the join");
    assertEquals(page.create, true, "and the way to make one");
    assertEquals(
      page.items.length,
      1,
      `the instance's own organization is listed: ${page.items.join(", ")}`,
    );

    // --- the organization's own page ---
    await browser.click(".org-list .org-item");
    await browser.waitForSettled();
    const detail = await browser.eval<{
      code: string;
      members: string[];
      sites: string[];
      hash: string;
    }>(`(() => {
      return {
        code: (document.querySelector('.org-code-value') || {}).textContent || '',
        members: Array.from(document.querySelectorAll('.org-members tbody tr'))
          .map(r => (r.textContent || '').trim()),
        sites: Array.from(document.querySelectorAll('.org-sites .org-item-name'))
          .map(n => (n.textContent || '').trim()),
        hash: window.location.hash
      };
    })()`);

    // **The code** ⇒ ⇒ (the invitation ⇒ ⇒ — whoever has it may join ⇒ ⇒) ⇒ ⇒.
    assertEquals(detail.code.length > 0, true, "the organization has a code");
    // **The members** ⇒ ⇒ (the owner is one of them ⇒ ⇒) ⇒ ⇒.
    assertEquals(detail.members.length, 1, `one member: ${detail.members.join(", ")}`);
    assertEquals(detail.members[0].includes("Owner"), true, "and it is the owner");
    // **The websites** ⇒ ⇒ (the ones of the organization ⇒ ⇒ — the seeded
    // one and the instance's own ⇒ ⇒) ⇒ ⇒.
    assertEquals(detail.sites.includes("Example Blog"), true,
      `the seeded website is the organization's: ${detail.sites.join(", ")}`);
    // **And the address says which organization** ⇒ ⇒ (a link can be shared
    // ⇒ ⇒) ⇒ ⇒.
    assertEquals(detail.hash.includes("org="), true, `the address says it: ${detail.hash}`);
  } finally {
    await browser.close();
    await instance.stop();
  }
});
