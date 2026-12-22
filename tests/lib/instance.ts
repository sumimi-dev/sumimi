// A throwaway instance — **seeded, served, and thrown away.**
//
// The app suite needs a product to talk to, and the numbers on the wall have
// to come from somewhere known ⇒ ⇒ — so the fixture makes an instance whose
// data the seed made (the same seed and the same clock give the same rows ✓)
// ⇒ ⇒, serves it on a port of its own ⇒ ⇒, and takes it away afterwards ⇒ ⇒.
//
// **The instance serves the frontend in this repository** ⇒ ⇒ — not the copy
// on the CDN ⇒ ⇒ — so the test drives the code that is being written ⇒ ⇒.

import { fileURLToPath } from "node:url";

/** The repository — the fixture needs the binary and the frontend. */
const ROOT = fileURLToPath(new URL("../..", import.meta.url));

/** The moment the seeded data is as of — the same on every machine. */
export const AS_OF = "2026-12-01T00:00:00Z";

/** A running instance, and everything the test needs to talk to it. */
export interface Instance {
  /** The base URL of the instance. */
  url: string;
  /** The token of the admin account. */
  token: string;
  /** The website the seed made. */
  websiteId: string;
  /** The moment the data is as of — milliseconds. */
  asOf: number;
  /** The moment the page's clock is frozen at — milliseconds. */
  clock: number;
  /** The window the wall asks for: `[start, end]`, in milliseconds. */
  window(days: number): { start: number; end: number };
  /** Ask the API something — the server's own answer. */
  api<T>(path: string, init?: RequestInit): Promise<T>;
  /** Take the instance away. */
  stop(): Promise<void>;
}

/**
 * The binary under test — the one this repository built.
 *
 * **The newest of the two** ⇒ ⇒ — a stale binary would answer with old rules
 * ⇒ ⇒, and the test would then be testing something that is not in the tree
 * ⇒ ⇒.
 */
function binary(): string {
  const given = Deno.env.get("SUMIMI_TEST_BIN");
  if (given) return given;
  let newest = "";
  let at = 0;
  for (const path of ["target/debug/sumimi", "target/release/sumimi"]) {
    try {
      const info = Deno.statSync(`${ROOT}/${path}`);
      const made = info.mtime?.getTime() ?? 0;
      if (made > at) {
        at = made;
        newest = `${ROOT}/${path}`;
      }
    } catch {
      // Not this one.
    }
  }
  if (!newest) {
    throw new Error("no sumimi binary — build it with `cargo build --workspace`");
  }
  return newest;
}

/** A port nothing is on. */
async function freePort(): Promise<number> {
  const listener = Deno.listen({ port: 0 });
  const address = listener.addr as Deno.NetAddr;
  listener.close();
  return address.port;
}

/** The options a fixture is made with. */
export interface Options {
  /** How many days of history. */
  days?: number;
  /** Roughly how many visitors per day. */
  visitors?: number;
  /** The seed of the generator. */
  seed?: number;
  /** The moment the history is as of. */
  asOf?: string;
  /**
   * The moment the page's clock is frozen at.
   *
   * **It defaults to the seed's clock** ⇒ ⇒ — the window the page asks for is
   * then the one the seeded data is in ⇒ ⇒ — and a test that needs the window
   * to cover the present says so ⇒ ⇒ (a site made a moment ago has to be
   * *inside* the window, or the test cannot tell "never visited" from "no
   * traffic in this window" ⇒ ⇒).
   */
  clock?: number;
  /** The name of the website. */
  website?: string;
  /** The domain of the website. */
  domain?: string;
  /**
   * The engine the instance runs on.
   *
   * **The product's own engine is DuckDB** ⇒ ⇒ — and the simpler one is
   * SQLite ⇒ ⇒ ⇒ — so a flow that is only run on one of them has only
   * proved one of them ⇒ ⇒ ⇒.
   */
  backend?: "sqlite" | "duckdb";
}

/** Start an instance, and hand it to the test. */
export async function startInstance(options: Options = {}): Promise<Instance> {
  const days = options.days ?? 3;
  const visitors = options.visitors ?? 5;
  const seed = options.seed ?? 4242;
  const asOf = options.asOf ?? AS_OF;
  const website = options.website ?? "Example Blog";
  const domain = options.domain ?? "example.com";

  const backend = options.backend ?? "sqlite";
  const dir = await Deno.makeTempDir({ prefix: "sumimi-test-" });
  const db = `${dir}/data.${backend === "duckdb" ? "duckdb" : "sqlite"}`;
  const bin = binary();

  // **The seed writes the data** ⇒ ⇒ — the same seed and the same clock give
  // the same rows, so the numbers the test expects are the numbers everywhere
  // ⇒ ⇒.
  const seeded = await new Deno.Command(bin, {
    args: [
      "seed",
      "--backend",
      backend,
      "--db",
      db,
      "--website",
      website,
      "--domain",
      domain,
      "--days",
      String(days),
      "--visitors",
      String(visitors),
      "--seed",
      String(seed),
      "--as-of",
      asOf,
    ],
    stdout: "piped",
    stderr: "piped",
  }).output();
  if (!seeded.success) {
    throw new Error(`the seed failed: ${new TextDecoder().decode(seeded.stderr)}`);
  }
  const seededText = new TextDecoder().decode(seeded.stdout);
  const websiteId = seededText.match(/website:\s*(\S+)/)?.[1];
  if (!websiteId) throw new Error(`the seed said nothing about the website: ${seededText}`);

  const port = await freePort();
  const log = await Deno.open(`${dir}/server.log`, { create: true, write: true });
  const server = new Deno.Command(bin, {
    args: ["serve"],
    env: {
      SUMIMI_DIR: dir,
      SUMIMI_DB: db,
      SUMIMI_BACKEND: backend,
      SUMIMI_PORT: String(port),
      SUMIMI_HOST: "127.0.0.1",
      SUMIMI_ADMIN_USER: "admin",
      SUMIMI_ADMIN_PASSWORD: "sumimi-test",
      // **The cache serves nothing stale** ⇒ ⇒ — the answer is either the one
      // the current data gives, or it is not given at all ⇒ ⇒ ⇒ (a test that
      // waits for a write to show up would otherwise wait out the stale
      // window before it saw the row ⇒ ⇒ ⇒).
      SUMIMI_CACHE_STALE_SECS: "0",
      // **The frontend comes from this repository** ⇒ ⇒ — the test drives the
      // code that is being written, not the copy on the CDN ⇒ ⇒.
      SUMIMI_APP_URL: "/app",
      SUMIMI_JS_DIR: `${ROOT}/js`,
    },
    stdout: "piped",
    stderr: "piped",
  }).spawn();

  const url = `http://127.0.0.1:${port}`;
  const stop = async () => {
    try {
      server.kill("SIGKILL");
      await server.status;
    } catch {
      // Already gone.
    }
    try {
      await Deno.remove(dir, { recursive: true });
    } catch {
      // Already gone.
    }
  };

  // **The server says when it is up** ⇒ ⇒ — the heartbeat is the one endpoint
  // that answers without a token ⇒ ⇒.
  const deadline = Date.now() + 30000;
  for (;;) {
    try {
      const response = await fetch(`${url}/api/heartbeat`);
      if (response.ok) break;
    } catch {
      // Not yet.
    }
    if (Date.now() > deadline) {
      await stop();
      throw new Error("the instance did not come up");
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }

  const login = await fetch(`${url}/api/login`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ username: "admin", password: "sumimi-test" }),
  });
  const session = await login.json();
  if (!session.token) {
    await stop();
    throw new Error(`the instance did not let the admin in: ${JSON.stringify(session)}`);
  }

  // **The trace is the log the test reads** ⇒ ⇒ — so the instance's debug mode
  // is on while the test drives it ⇒ ⇒ (it is the instance's own switch, and
  // the test turns it on the way a reader would ✓).
  await fetch(`${url}/api/debug`, {
    method: "PUT",
    headers: {
      "content-type": "application/json",
      authorization: `Bearer ${session.token}`,
    },
    body: JSON.stringify({ enabled: true }),
  });

  const asOfMs = Date.parse(asOf);
  let clock = options.clock ?? asOfMs;
  return {
    url,
    token: session.token,
    websiteId,
    asOf: asOfMs,
    /** The moment the page's clock is frozen at — a test may move it. */
    get clock() {
      return clock;
    },
    set clock(moment: number) {
      clock = moment;
    },
    window(days: number) {
      return { start: clock - days * 86400000, end: clock };
    },
    async api<T>(path: string, init?: RequestInit): Promise<T> {
      const response = await fetch(`${url}${path}`, {
        ...init,
        headers: {
          "content-type": "application/json",
          authorization: `Bearer ${session.token}`,
          ...(init?.headers ?? {}),
        },
      });
      if (!response.ok) {
        throw new Error(`${path}: ${response.status} ${await response.text()}`);
      }
      // **Some answers have no body** ⇒ ⇒ ⇒ (a 204 says "done" ⇒ ⇒ ⇒ — and
      // there is nothing to parse ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
      const text = await response.text();
      if (!text) return null as T;
      return JSON.parse(text) as T;
    },
    stop,
  };
}
