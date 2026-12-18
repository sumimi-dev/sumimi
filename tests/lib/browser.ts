// The browser the app tests drive — **a real Chrome, over the debugging port.**
//
// The app suite is black-box: the test opens the dashboard, drives it, and then
// holds three things against each other ⇒ ⇒ ⇒ — **the console (what the product
// says it did), the page (what it drew), and the API (what the server said)**
// ⇒ ⇒ ⇒ — because a number that disagrees with itself is a bug ⇒ ⇒.
//
// **The browser is a real one** ⇒ ⇒ — headless when nobody is watching ⇒ ⇒,
// visible when the owner wants to see the test drive the dashboard ⇒ ⇒ — and it
// speaks the debugging protocol, the same way the owner's own tool does ⇒ ⇒.

/** One line of the console — the product's trace, or the browser's own words. */
export interface LogEntry {
  /** When it was said (milliseconds). */
  at: number;
  /** The console's own level: `log`, `warning`, `error`. */
  level: string;
  /** The line itself — the first argument, as a string. */
  text: string;
  /** The object that came with it, when there was one. */
  detail?: Record<string, unknown>;
}

/** Where Chrome is. */
function chromePath(): string {
  const given = Deno.env.get("CHROME") ?? Deno.env.get("CHROME_PATH");
  if (given) return given;
  const candidates = [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ];
  for (const path of candidates) {
    try {
      Deno.statSync(path);
      return path;
    } catch {
      // Not this one.
    }
  }
  throw new Error("no Chrome — set CHROME to the browser to drive");
}

/** A port nothing is on. */
async function freePort(): Promise<number> {
  const listener = Deno.listen({ port: 0 });
  const address = listener.addr as Deno.NetAddr;
  listener.close();
  return address.port;
}

/** Wait for something to become true — the test's only clock. */
export async function waitFor(
  probe: () => Promise<boolean>,
  timeoutMs = 15000,
  everyMs = 50,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    if (await probe()) return;
    if (Date.now() > deadline) throw new Error("the wait ran out");
    await new Promise((resolve) => setTimeout(resolve, everyMs));
  }
}

/** The browser, and the page it drives. */
export class Browser {
  #process: Deno.ChildProcess;
  #port: number;
  #profile: string;
  #socket!: WebSocket;
  #nextId = 0;
  #waiting = new Map<
    number,
    { method: string; resolve: (value: any) => void; reject: (error: Error) => void }
  >();
  /** Every line the console has said since the driver attached. */
  #entries: LogEntry[] = [];
  /** The objects that came with those lines — read when the test asks. */
  #objects: { entry: LogEntry; objectId: string }[] = [];

  private constructor(process: Deno.ChildProcess, port: number, profile: string) {
    this.#process = process;
    this.#port = port;
    this.#profile = profile;
  }

  /** Open a browser — headless unless the owner wants to watch. */
  static async launch(options: { headed?: boolean } = {}): Promise<Browser> {
    const port = await freePort();
    const profile = await Deno.makeTempDir({ prefix: "sumimi-test-chrome-" });
    const args = [
      `--remote-debugging-port=${port}`,
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-dev-shm-usage",
      "--window-size=1440,900",
    ];
    if (!options.headed) {
      // **Headless Chrome wants the sandbox off** ⇒ ⇒ — it is a throwaway
      // browser with a throwaway profile ⇒ ⇒, and the sandbox only gets in
      // the way in a container ⇒ ⇒.
      args.push("--headless=new", "--no-sandbox");
    }
    args.push("about:blank");

    const process = new Deno.Command(chromePath(), {
      args,
      stdin: "null",
      stdout: "null",
      stderr: "null",
    }).spawn();

    const browser = new Browser(process, port, profile);
    await waitFor(async () => {
      try {
        const response = await fetch(`http://127.0.0.1:${port}/json/version`);
        return response.ok;
      } catch {
        return false;
      }
    }, 20000);
    await browser.#attach();
    return browser;
  }

  /** The debugging port — the owner's own tool can watch the same window. */
  get port(): number {
    return this.#port;
  }

  /** Connect to the page, and turn the two domains on that the tests read. */
  async #attach(): Promise<void> {
    const list = await (await fetch(`http://127.0.0.1:${this.#port}/json/list`)).json();
    const target = list.find((entry: { type: string }) => entry.type === "page");
    if (!target) throw new Error("the browser has no page");

    const socket = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise<void>((resolve, reject) => {
      socket.addEventListener("open", () => resolve(), { once: true });
      socket.addEventListener(
        "error",
        () => reject(new Error("the browser refused the connection")),
        { once: true },
      );
    });
    socket.addEventListener("message", (event) => this.#onMessage(String(event.data)));
    this.#socket = socket;

    // **The console is asked for while the page is still quiet** ⇒ ⇒ — and the
    // browser sends again what it already has ⇒ ⇒ (a trace written before the
    // driver attached is still readable ✓).
    await this.#send("Page.enable");
    await this.#send("Runtime.enable");
  }

  /** One command, one answer. */
  #send(method: string, params: Record<string, unknown> = {}): Promise<any> {
    const id = ++this.#nextId;
    return new Promise((resolve, reject) => {
      this.#waiting.set(id, { method, resolve, reject });
      this.#socket.send(JSON.stringify({ id, method, params }));
    });
  }

  /** What the browser says — an answer, or an event. */
  #onMessage(text: string): void {
    const message = JSON.parse(text);
    if (typeof message.id === "number") {
      const waiter = this.#waiting.get(message.id);
      if (!waiter) return;
      this.#waiting.delete(message.id);
      if (message.error) {
        waiter.reject(new Error(`${waiter.method}: ${message.error.message}`));
      } else {
        waiter.resolve(message.result);
      }
      return;
    }

    if (message.method === "Runtime.consoleAPICalled") {
      const params = message.params;
      const args = params.args ?? [];
      const first = args[0] ?? {};
      const entry: LogEntry = {
        at: Date.now(),
        level: params.type ?? "log",
        text: String(first.value ?? first.description ?? ""),
      };
      this.#entries.push(entry);
      // **The object that came with the line is worth keeping** ⇒ ⇒ — the trace
      // says how many rows came back, and the test asks about it ⇒ ⇒.
      const second = args[1];
      if (second && second.objectId) {
        this.#objects.push({ entry, objectId: second.objectId });
      }
      return;
    }

    if (message.method === "Runtime.exceptionThrown") {
      const details = message.params.exceptionDetails;
      this.#entries.push({
        at: Date.now(),
        level: "exception",
        text: details?.exception?.description ?? details?.text ?? "the page threw",
      });
    }
  }

  /** Go somewhere — and wait until the page is there. */
  async goto(url: string): Promise<void> {
    await this.#send("Page.navigate", { url });
    await waitFor(async () => {
      const state = await this.eval<string>("document.readyState");
      return state === "complete";
    }, 20000);
  }

  /** Run something in the page, and get its answer. */
  async eval<T>(expression: string): Promise<T> {
    const result = await this.#send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.exceptionDetails) {
      const details = result.exceptionDetails;
      throw new Error(details.exception?.description ?? details.text ?? "the page threw");
    }
    return result.result?.value as T;
  }

  /**
   * Put a script into every page that loads from now on.
   *
   * **It runs before the page's own scripts** ⇒ ⇒ — so the test's clock and
   * the test's session are in place before the dashboard reads them ⇒ ⇒.
   */
  async initScript(source: string): Promise<void> {
    await this.#send("Page.addScriptToEvaluateOnNewDocument", { source });
  }

  /** Everything the console has said — the product's trace, line by line. */
  async logs(): Promise<LogEntry[]> {
    for (const pending of this.#objects.splice(0)) {
      try {
        const properties = await this.#send("Runtime.getProperties", {
          objectId: pending.objectId,
          ownProperties: true,
        });
        const detail: Record<string, unknown> = {};
        for (const property of properties.result ?? []) {
          if (!property.enumerable) continue;
          detail[property.name] = property.value?.value;
        }
        pending.entry.detail = detail;
      } catch {
        // The object is gone — the line itself is still worth reading.
      }
    }
    return this.#entries.slice();
  }

  /** The trace's lines that say something — the ones that match. */
  async logsMatching(pattern: RegExp): Promise<LogEntry[]> {
    const logs = await this.logs();
    return logs.filter((entry) => pattern.test(entry.text));
  }

  /** Wait until the page says so — an expression that becomes true. */
  async waitFor(expression: string, timeoutMs = 15000): Promise<void> {
    await waitFor(async () => await this.eval<boolean>(expression), timeoutMs);
  }

  /** Wait until the console says something that matches. */
  async waitForLog(pattern: RegExp, timeoutMs = 20000): Promise<LogEntry> {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const found = (await this.logsMatching(pattern)).pop();
      if (found) return found;
      if (Date.now() > deadline) {
        throw new Error(`the console never said ${pattern}`);
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }

  /** Forget the console — so the next test step starts from nothing. */
  async clearLogs(): Promise<void> {
    this.#entries = [];
    this.#objects = [];
    await this.#send("Runtime.discardConsoleEntries");
  }

  /** Wait until the console stops talking — the page has settled. */
  async waitForSettled(idleMs = 400, timeoutMs = 20000): Promise<void> {
    const deadline = Date.now() + timeoutMs;
    let last = -1;
    let quietSince = Date.now();
    while (Date.now() < deadline) {
      const count = this.#entries.length;
      if (count !== last) {
        last = count;
        quietSince = Date.now();
      } else if (Date.now() - quietSince >= idleMs) {
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }

  /** The text of a thing on the page. */
  async text(selector: string): Promise<string> {
    return await this.eval<string>(
      `((document.querySelector(${JSON.stringify(selector)}) || {}).textContent || '').trim()`,
    );
  }

  /**
   * Put the pointer on a thing — **so the page can answer "what does
   * hovering look like".**
   *
   * @param {string} selector
   */
  async hover(selector: string): Promise<void> {
    const box = await this.eval<{ x: number; y: number } | null>(`(() => {
      const node = document.querySelector(${JSON.stringify(selector)});
      if (!node) return null;
      const rect = node.getBoundingClientRect();
      return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
    })()`);
    if (!box) return;
    await this.#send("Input.dispatchMouseEvent", { type: "mouseMoved", x: box.x, y: box.y });
  }

  /**
   * Be another screen — **a phone, a wall, a small laptop.**
   *
   * **The size is the point** ⇒ ⇒ ⇒ (the stylesheet answers the screen ⇒ ⇒
   * ⇒ — so a page that is read on a phone is read on a phone here ⇒ ⇒ ⇒).
   *
   * @param {object} size  `{ width, height }`
   */
  async screen(size: { width: number; height: number }): Promise<void> {
    await this.#send("Emulation.setDeviceMetricsOverride", {
      width: size.width,
      height: size.height,
      deviceScaleFactor: 1,
      mobile: size.width < 700,
    });
  }

  /** Click a thing on the page. */
  async click(selector: string): Promise<void> {
    const clicked = await this.eval<boolean>(`(() => {
      const element = document.querySelector(${JSON.stringify(selector)});
      if (!element) return false;
      element.click();
      return true;
    })()`);
    if (!clicked) throw new Error(`nothing to click: ${selector}`);
  }

  /**
   * Click the thing that **says** this — not the thing at that position.
   *
   * **The bar's items have names** ⇒ ⇒ ⇒ ⇒ and the list grows ⇒ ⇒ ⇒ ⇒ (the
   * telemetry page, the organizations page) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
   * ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ a test that counts positions breaks every time
   * somebody adds a page** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  async clickText(text: string, selector = "a, button"): Promise<void> {
    const clicked = await this.eval<boolean>(`(() => {
      const wanted = ${JSON.stringify(text)};
      const nodes = Array.from(document.querySelectorAll(${JSON.stringify(selector)}));
      const element = nodes.find(n => (n.textContent || '').trim() === wanted);
      if (!element) return false;
      element.click();
      return true;
    })()`);
    if (!clicked) throw new Error(`nothing says: ${text}`);
  }

  /** The page's own state — what the dashboard thinks is in force. */
  async state(): Promise<Record<string, unknown> | null> {
    return await this.eval<Record<string, unknown> | null>(
      "window.SUMIMI_DEBUG ? window.SUMIMI_DEBUG.state : null",
    );
  }

  /** A picture of the page — the whole page, or a part of it. */
  async screenshot(file: string, clip?: { x: number; y: number; width: number; height: number }): Promise<void> {
    const params: Record<string, unknown> = { format: "png" };
    if (clip) params.clip = { ...clip, scale: 2 };
    const result = await this.#send("Page.captureScreenshot", params);
    await Deno.writeFile(file, Uint8Array.from(atob(result.data), (c) => c.charCodeAt(0)));
  }

  /** Close the browser and take its profile away. */
  async close(): Promise<void> {
    try {
      this.#socket?.close();
    } catch {
      // Already gone.
    }
    try {
      this.#process.kill("SIGKILL");
      await this.#process.status;
    } catch {
      // Already gone.
    }
    try {
      await Deno.remove(this.#profile, { recursive: true });
    } catch {
      // Already gone.
    }
  }
}
