// The proxy that gives a browser a session — **and, with --debug, the picker.**
//
// The dashboard keeps its token in localStorage, so a browser that starts
// fresh sees the login form instead of the wall. This proxy injects one line
// into the HTML shell — the token goes into localStorage before the app's own
// script runs — and forwards everything else untouched.
//
//   node scripts/debug-proxy.mjs --port 3998 --upstream 3996 --token <jwt>
//
// Options:
//   --slow <ms>    hold the page's "complete" state for this long, so a
//                  linter that waits for the page to settle measures the
//                  page *after* the app has fetched its data
//   --lang <code>  set the dashboard's language
//   --theme <t>    set the dashboard's theme
//   --inject <js>  run this file's code in the page
//   --debug        run the picker as well (service/src/debug_layer.js) — the
//                  region that is picked is collected, copied to the
//                  clipboard and written to the instance's log
//
// **The token is the instance's own** — the dashboard's own API needs it, and
// this proxy only plants it in the browser that is already on the owner's
// machine.
import http from 'node:http';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));

const argv = process.argv.slice(2);
const arg = (name, fallback) => {
  const i = argv.indexOf(`--${name}`);
  return i === -1 ? fallback : argv[i + 1];
};
const has = (name) => argv.includes(`--${name}`);

const port = Number(arg('port', 3998));
const upstream = Number(arg('upstream', 3996));
const token = arg('token', '');
const extraFile = arg('inject', '');
const slowMs = Number(arg('slow', 0));
const lang = arg('lang', '');
const theme = arg('theme', '');

const extraCode = extraFile ? readFileSync(extraFile, 'utf8') : '';

// **The picker** — it lives with the instance, not in the product ⇒ ⇒ (the
// instance's own debug page carries the same file ⇒ ⇒).
const debugCode = has('debug')
  ? readFileSync(path.join(HERE, '..', 'service', 'src', 'debug_layer.js'), 'utf8')
  : '';

// The script that plants the session. It runs before the app's own script.
const seed = [
  'try {',
  `  localStorage.setItem('sumimi.token', ${JSON.stringify(token)});`,
  lang ? `  localStorage.setItem('sumimi.lang', ${JSON.stringify(lang)});` : '',
  theme ? `  localStorage.setItem('sumimi.theme', ${JSON.stringify(theme)});` : '',
  '} catch (e) {}',
].join('\n');

const inject =
  `<script>${seed}</script>` +
  (extraCode ? `<script>${extraCode}</script>` : '');

const server = http.createServer((req, res) => {
  // A deliberately slow stylesheet: it keeps document.readyState at
  // "loading" for a while, so a linter that waits for the page to be
  // "complete" measures the page after the app has fetched its data.
  if (req.url && req.url.startsWith('/__slow.css')) {
    const ms = Number((req.url.split('ms=')[1] || '4000').split('&')[0]) || 4000;
    setTimeout(() => {
      res.writeHead(200, { 'content-type': 'text/css' });
      res.end('');
    }, ms);
    return;
  }

  const proxied = http.request(
    {
      host: '127.0.0.1',
      port: upstream,
      method: req.method,
      path: req.url,
      headers: { ...req.headers, host: `127.0.0.1:${upstream}` },
    },
    (up) => {
      const type = String(up.headers['content-type'] || '');
      if (!type.includes('text/html')) {
        res.writeHead(up.statusCode, up.headers);
        up.pipe(res);
        return;
      }
      const chunks = [];
      up.on('data', (c) => chunks.push(c));
      up.on('end', () => {
        let body = Buffer.concat(chunks).toString('utf8');
        // **The instance's own debug page carries the picker already** ⇒ ⇒ —
        // injecting it again would put two of them on the same page ⇒ ⇒.
        const here = debugCode && !req.url.startsWith('/debug');
        const block = (here ? `<script>${debugCode}</script>` : '') +
          (slowMs > 0 ? `<link rel="stylesheet" href="/__slow.css?ms=${slowMs}">` : '');
        if (body.includes('</head>')) body = body.replace('</head>', `${block}</head>`);
        else body = block + body;
        const headers = { ...up.headers };
        delete headers['content-length'];
        headers['content-length'] = Buffer.byteLength(body);
        res.writeHead(up.statusCode, headers);
        res.end(body);
      });
    },
  );
  proxied.on('error', (error) => {
    res.writeHead(502, { 'content-type': 'text/plain' });
    res.end(String(error));
  });
  req.pipe(proxied);
});

server.listen(port, '127.0.0.1', () => {
  console.log(`proxy ${port} -> ${upstream}${debugCode ? ' (with the picker)' : ''}`);
});
