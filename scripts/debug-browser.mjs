// The browser I drive — **a visible Chrome, over the debugging port.**
//
// It is the other half of the developer's tool (mneme#369): the picker says
// what is wrong, this one lets me look at the same page the owner is looking
// at — and let the owner watch while I move.
//
//   node scripts/debug-browser.mjs launch                     open a window
//   node scripts/debug-browser.mjs goto <url>                 go somewhere
//   node scripts/debug-browser.mjs click <x> <y>               click a point
//   node scripts/debug-browser.mjs move <x> <y>                move the pointer
//   node scripts/debug-browser.mjs type <text>                type into the page
//   node scripts/debug-browser.mjs eval <js>                  run something, print it
//   node scripts/debug-browser.mjs state                      what the page knows
//   node scripts/debug-browser.mjs shot <out.png> [x,y,w,h]   a screenshot (a clip)
//   node scripts/debug-browser.mjs dom <selector>             the markup of a thing
//   node scripts/debug-browser.mjs text <selector>            the text of a thing
//   node scripts/debug-browser.mjs console                    what the page said
//
// Options: --port <n> (the debugging port, 9222), --profile <dir>.
//
// **The window is visible on purpose** ⇒ ⇒ — the owner watches it, and takes
// the mouse whenever they want ⇒ ⇒.
import { spawn } from 'node:child_process';
import { mkdtempSync, writeFileSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const argv = process.argv.slice(2);
const arg = (name, fallback) => {
  const i = argv.indexOf(`--${name}`);
  return i === -1 ? fallback : argv[i + 1];
};

const PORT = Number(arg('port', 9222));
const PROFILE = arg('profile', path.join(tmpdir(), 'sumimi-debug-browser'));
const CHROME = process.env.CHROME ||
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';

// --- the browser ---------------------------------------------------------------

/** Start the window and leave it open. */
function launch() {
  mkdirSync(PROFILE, { recursive: true });
  const child = spawn(CHROME, [
    `--remote-debugging-port=${PORT}`,
    `--user-data-dir=${PROFILE}`,
    '--no-first-run',
    '--no-default-browser-check',
    '--window-size=1440,900',
    'about:blank',
  ], { detached: true, stdio: 'ignore' });
  child.unref();
  console.log(`chrome: ${CHROME} (port ${PORT}, profile ${PROFILE}) pid ${child.pid}`);
}

/** The pages the browser has open. */
async function targets() {
  const response = await fetch(`http://127.0.0.1:${PORT}/json/list`);
  const list = await response.json();
  return list.filter((t) => t.type === 'page');
}

/** The page we work on — the first one, unless a title is given. */
async function target() {
  const list = await targets();
  if (!list.length) throw new Error('no page is open (run `launch` first)');
  return list[0];
}

// --- the connection ------------------------------------------------------------

/**
 * A CDP connection — **one command, one connection.**
 *
 * @param {string} method
 * @param {object} params
 * @returns {Promise<object>}
 */
async function send(method, params = {}, { collect = 0 } = {}) {
  const page = await target();
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  const events = [];

  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve, { once: true });
    socket.addEventListener('error', reject, { once: true });
  });

  const answer = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${method}: no answer`)), 30000);
    socket.addEventListener('message', (event) => {
      const message = JSON.parse(event.data);
      if (message.id && message.id === 1) {
        clearTimeout(timer);
        if (message.error) reject(new Error(`${method}: ${message.error.message}`));
        else resolve(message.result);
      } else if (message.method) {
        events.push(message);
      }
    });
  });

  socket.send(JSON.stringify({ id: 1, method, params }));

  // **The console is asked for while we wait** ⇒ ⇒ — the entries it already
  // has are sent again when it is enabled ⇒ ⇒.
  if (collect) {
    socket.send(JSON.stringify({ id: 2, method: 'Runtime.enable' }));
    socket.send(JSON.stringify({ id: 3, method: 'Log.enable' }));
    await new Promise((resolve) => setTimeout(resolve, collect));
  }

  const result = await answer;
  socket.close();
  return { result, events };
}

// --- the commands --------------------------------------------------------------

const commands = {
  async launch() {
    launch();
  },

  async goto(args) {
    const url = args[0];
    if (!url) throw new Error('goto: what url?');
    await send('Page.enable');
    await send('Page.navigate', { url });
    await new Promise((resolve) => setTimeout(resolve, 2500));
    const { result } = await send('Runtime.evaluate', {
      expression: 'location.href', returnByValue: true,
    });
    console.log(result.result.value);
  },

  async click(args) {
    const x = Number(args[0]);
    const y = Number(args[1]);
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', clickCount: 1 });
    await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', clickCount: 1 });
    console.log(`clicked ${x},${y}`);
  },

  async drag(args) {
    const x1 = Number(args[0]);
    const y1 = Number(args[1]);
    const x2 = Number(args[2]);
    const y2 = Number(args[3]);
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1 });
    await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button: 'left', clickCount: 1 });
    // **The way across, in steps** ⇒ ⇒ — a drag that jumps does not look
    // like a drag to the page ⇒ ⇒.
    const steps = 12;
    for (let i = 1; i <= steps; i++) {
      await send('Input.dispatchMouseEvent', {
        type: 'mouseMoved',
        x: Math.round(x1 + ((x2 - x1) * i) / steps),
        y: Math.round(y1 + ((y2 - y1) * i) / steps),
        button: 'left',
        buttons: 1,
      });
    }
    await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: x2, y: y2, button: 'left', clickCount: 1 });
    console.log(`dragged ${x1},${y1} → ${x2},${y2}`);
  },

  async move(args) {
    const x = Number(args[0]);
    const y = Number(args[1]);
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    console.log(`moved to ${x},${y}`);
  },

  async type(args) {
    const text = args.join(' ');
    for (const char of text) {
      await send('Input.dispatchKeyEvent', { type: 'keyDown', text: char });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', text: char });
    }
    console.log(`typed ${text.length} characters`);
  },

  async eval(args) {
    const expression = args.join(' ');
    const { result } = await send('Runtime.evaluate', {
      expression, returnByValue: true, awaitPromise: true,
    });
    if (result.exceptionDetails) {
      console.log('threw:', result.exceptionDetails.text,
        result.exceptionDetails.exception?.description || '');
      return;
    }
    const value = result.result.value;
    console.log(typeof value === 'string' ? value : JSON.stringify(value, null, 2));
  },

  async state() {
    const { result } = await send('Runtime.evaluate', {
      expression: 'JSON.stringify(window.SUMIMI_DEBUG ? { state: SUMIMI_DEBUG.state, timing: SUMIMI_DEBUG.timing, requests: SUMIMI_DEBUG.requests.length, errors: SUMIMI_DEBUG.errors } : null, null, 2)',
      returnByValue: true,
    });
    console.log(result.result.value || '(the page did not hand over its state)');
  },

  async shot(args) {
    const out = args[0];
    if (!out) throw new Error('shot: what file?');
    const clip = args.slice(1).map(Number);
    const params = { format: 'png' };
    if (clip.length === 4 && clip.every((n) => !isNaN(n))) {
      params.clip = { x: clip[0], y: clip[1], width: clip[2], height: clip[3], scale: 2 };
    }
    const { result } = await send('Page.captureScreenshot', params);
    writeFileSync(out, Buffer.from(result.data, 'base64'));
    console.log(`${out} (${result.data.length} bytes of base64)`);
  },

  async dom(args) {
    const selector = args.join(' ');
    const { result } = await send('Runtime.evaluate', {
      expression: `(document.querySelector(${JSON.stringify(selector)}) || {}).outerHTML || '(nothing)'`,
      returnByValue: true,
    });
    console.log(result.result.value);
  },

  async text(args) {
    const selector = args.join(' ');
    const { result } = await send('Runtime.evaluate', {
      expression: `((document.querySelector(${JSON.stringify(selector)}) || {}).innerText || '(nothing)')`,
      returnByValue: true,
    });
    console.log(result.result.value);
  },

  async console(args) {
    const { events } = await send('Runtime.evaluate', {
      expression: '1', returnByValue: true,
    }, { collect: 1500 });
    for (const event of events) {
      if (event.method === 'Runtime.consoleAPICalled') {
        const text = (event.params.args || [])
          .map((a) => a.value ?? a.description ?? a.type)
          .join(' ');
        console.log(`[${event.params.type}] ${text}`);
      } else if (event.method === 'Log.entryAdded') {
        console.log(`[${event.params.entry.level}] ${event.params.entry.text}`);
      } else if (event.method === 'Runtime.exceptionThrown') {
        const d = event.params.exceptionDetails;
        console.log(`[exception] ${d.text} ${d.exception?.description || ''}`);
      }
    }
    if (!events.length) console.log('(nothing said)');
  },
};

// --- the entry point ------------------------------------------------------------

const name = argv[0];
if (!name || name.startsWith('--')) {
  console.log('usage: debug-browser.mjs <' + Object.keys(commands).join('|') + '> [args]');
  process.exit(1);
}

const command = commands[name];
if (!command) {
  console.log(`unknown command: ${name}`);
  process.exit(1);
}

// **The positional arguments** — the flags and their values are not among
// them ⇒ ⇒.
const positional = [];
for (let i = 1; i < argv.length; i++) {
  if (argv[i] === '--port' || argv[i] === '--profile') {
    i++;
    continue;
  }
  positional.push(argv[i]);
}

command(positional)
  .catch((error) => {
    console.error(String(error.message || error));
    process.exit(1);
  });
