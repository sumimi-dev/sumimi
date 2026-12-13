// The debug layer — **the picker that points at a piece of the page.**
//
// It is not part of the dashboard: the local proxy injects it into the page
// (scripts/debug-proxy.mjs --debug), and the instance's debug page puts it in
// the outer layer around an iframe of the dashboard (mneme#370). The product
// itself hands over what it knows through `window.SUMIMI_DEBUG` and nothing
// else.
//
//   Press Alt+Shift+D (or click the button in the corner) to pick a region.
//   Drag a rectangle over what is wrong; let go and the region is collected:
//   the elements in it, the numbers they show, the state of the page, every
//   request that was made, and the errors the page saw.
//
// The result is copied to the clipboard and written to the instance's log
// (`POST /api/logs`) — the instance already has that endpoint, so the server
// does not change.
//
// **The window it works on** is `window.SUMIMI_DEBUG_TARGET` when there is
// one, the only iframe on the page when there is one (the debug page), and
// the page it is injected into otherwise.
(function () {
  'use strict';

  /** Put the picker on a window — the page's, or a frame's. */
  function boot(target) {
    var doc = target.document;

    // --- the button ------------------------------------------------------------

    var button = doc.createElement('button');
    button.type = 'button';
    button.textContent = '调试';
    button.title = 'Alt+Shift+D — 框一块区域';
    button.style.cssText = [
      'position:fixed', 'right:10px', 'bottom:10px', 'z-index:2147483647',
      'padding:5px 10px', 'border:1px solid #2b4066', 'border-radius:6px',
      'background:#101a2d', 'color:#9db0cc', 'font:12px system-ui',
      'cursor:pointer', 'opacity:.55'
    ].join(';');
    button.addEventListener('mouseenter', function () { button.style.opacity = '1'; });
    button.addEventListener('mouseleave', function () { if (!picking) button.style.opacity = '.55'; });

    // --- the picking -----------------------------------------------------------

    var picking = false;
    var shade = null;

    /** The overlay that shows the rectangle being dragged. */
    function overlay() {
      if (shade) return shade;
      shade = doc.createElement('div');
      shade.style.cssText = [
        'position:fixed', 'z-index:2147483646', 'pointer-events:none',
        'border:1px dashed #ff8a3d', 'background:rgba(255,138,61,.12)'
      ].join(';');
      doc.body.appendChild(shade);
      return shade;
    }

    function startPicking() {
      picking = true;
      button.style.opacity = '1';
      button.style.borderColor = '#ff8a3d';
      doc.body.style.cursor = 'crosshair';
    }

    function stopPicking() {
      picking = false;
      button.style.borderColor = '#2b4066';
      button.style.opacity = '.55';
      doc.body.style.cursor = '';
      if (shade) {
        shade.remove();
        shade = null;
      }
    }

    doc.addEventListener('mousedown', function (event) {
      if (!picking || event.button !== 0) return;
      event.preventDefault();
      var box = overlay();
      var x = event.clientX;
      var y = event.clientY;
      box.style.left = x + 'px';
      box.style.top = y + 'px';
      box.style.width = '0px';
      box.style.height = '0px';

      function move(moveEvent) {
        var left = Math.min(x, moveEvent.clientX);
        var top = Math.min(y, moveEvent.clientY);
        box.style.left = left + 'px';
        box.style.top = top + 'px';
        box.style.width = Math.abs(moveEvent.clientX - x) + 'px';
        box.style.height = Math.abs(moveEvent.clientY - y) + 'px';
      }

      function up(upEvent) {
        doc.removeEventListener('mousemove', move, true);
        doc.removeEventListener('mouseup', up, true);
        var rect = {
          x: Math.min(x, upEvent.clientX),
          y: Math.min(y, upEvent.clientY),
          width: Math.abs(upEvent.clientX - x),
          height: Math.abs(upEvent.clientY - y)
        };
        stopPicking();
        if (rect.width < 4 && rect.height < 4) return;
        deliver(rect);
      }

      doc.addEventListener('mousemove', move, true);
      doc.addEventListener('mouseup', up, true);
    }, true);

    // --- collecting ------------------------------------------------------------

    /** The path of an element from the root — the way a person would say it. */
    function pathOf(node) {
      var parts = [];
      var current = node;
      while (current && current.nodeType === 1 && parts.length < 6) {
        var part = current.tagName.toLowerCase();
        if (current.id) {
          part += '#' + current.id;
          parts.unshift(part);
          break;
        }
        var cls = (current.getAttribute('class') || '').trim().split(/\s+/).filter(Boolean);
        if (cls.length) part += '.' + cls.join('.');
        var parent = current.parentElement;
        if (parent) {
          var same = 0;
          var index = 0;
          for (var i = 0; i < parent.children.length; i++) {
            if (parent.children[i].tagName === current.tagName) {
              same++;
              if (parent.children[i] === current) index = same;
            }
          }
          if (same > 1) part += ':nth-of-type(' + index + ')';
        }
        parts.unshift(part);
        current = current.parentElement;
      }
      return parts.join(' > ');
    }

    /** The text of an element, short. */
    function textOf(node) {
      var text = (node.innerText || node.textContent || '').replace(/\s+/g, ' ').trim();
      return text.length > 120 ? text.slice(0, 120) + '…' : text;
    }

    /** The card an element belongs to — its title and the numbers on it. */
    function cardOf(node) {
      var card = node.closest ? node.closest('.card, .screen, .panel') : null;
      if (!card) return null;
      var title = card.querySelector('.card-title, .screen-name, .panel-title');
      var numbers = [];
      var values = card.querySelectorAll('.table-value, .tile-value, .screen-value, .mini-value');
      for (var i = 0; i < values.length && i < 8; i++) {
        numbers.push((values[i].innerText || values[i].textContent || '').trim());
      }
      return {
        title: title ? (title.innerText || title.textContent || '').replace(/\s+/g, ' ').trim() : '(no title)',
        numbers: numbers
      };
    }

    /** The name of a control — the row it is in, or what it says about itself. */
    function labelOf(node) {
      var row = node.closest ? node.closest('.config-switch, .tile, .card, .screen') : null;
      if (row) {
        var name = row.querySelector('.config-switch-name, .tile-label, .card-title, .screen-name');
        if (name) return textOf(name);
      }
      return node.getAttribute('title') || node.getAttribute('aria-label') || '';
    }

    /** The attributes that say what an element is — **besides its text.** */
    function attrsOf(node) {
      var out = [];
      ['title', 'aria-label', 'name', 'placeholder', 'type'].forEach(function (key) {
        var value = node.getAttribute ? node.getAttribute(key) : null;
        if (value) out.push(key + '=' + JSON.stringify(value));
      });
      return out.length ? '   [' + out.join(' ') + ']' : '';
    }

    /**
     * The controls in the region — **the selects with their options, the
     * inputs with their values.**
     *
     * An option has no box of its own ⇒ ⇒ (a dropdown's options are drawn
     * by the system, not by the page ⇒ ⇒) ⇒ ⇒ ⇒ — so the only way to say
     * "this option" is to say what the dropdown holds ⇒ ⇒ ⇒.
     */
    function controlsIn(rect) {
      var out = [];
      elementsIn(rect).forEach(function (node) {
        if (node.tagName === 'SELECT') {
          var options = [];
          var empty = 0;
          Array.prototype.forEach.call(node.options, function (option, index) {
            var text = (option.textContent || '').trim();
            if (!text) empty++;
            options.push((index + 1) + '. ' + (text || '(no text)') + '  value=' + JSON.stringify(option.value));
          });
          out.push({
            kind: 'select',
            path: pathOf(node),
            label: labelOf(node),
            value: node.value,
            empty: empty,
            options: options
          });
        } else if (node.tagName === 'INPUT' || node.tagName === 'TEXTAREA') {
          out.push({
            kind: 'input',
            path: pathOf(node),
            label: labelOf(node),
            type: node.type || '',
            value: node.value,
            placeholder: node.placeholder || ''
          });
        }
      });
      return out;
    }

    /** Every element that touches the rectangle. */
    function elementsIn(rect) {
      var out = [];
      var all = doc.querySelectorAll('body *');
      for (var i = 0; i < all.length; i++) {
        var node = all[i];
        if (!node.getBoundingClientRect) continue;
        var box = node.getBoundingClientRect();
        if (box.width < 2 || box.height < 2) continue;
        // **The element has to be inside the rectangle** ⇒ ⇒ — the ones that
        // merely touch it are the ones behind it ⇒ ⇒.
        if (box.right < rect.x || box.left > rect.x + rect.width) continue;
        if (box.bottom < rect.y || box.top > rect.y + rect.height) continue;
        out.push(node);
      }
      return out;
    }

    /** The rows of a table that the rectangle covers — the numbers in it. */
    function rowsIn(rect) {
      var out = [];
      var rows = doc.querySelectorAll('tbody tr');
      for (var i = 0; i < rows.length; i++) {
        var box = rows[i].getBoundingClientRect();
        if (box.right < rect.x || box.left > rect.x + rect.width) continue;
        if (box.bottom < rect.y || box.top > rect.y + rect.height) continue;
        var cells = rows[i].querySelectorAll('td');
        var label = cells.length ? (cells[0].innerText || cells[0].textContent || '').replace(/\s+/g, ' ').trim() : '';
        var value = cells.length > 1 ? (cells[1].innerText || cells[1].textContent || '').trim() : '';
        var share = cells.length > 2 ? (cells[2].innerText || cells[2].textContent || '').trim() : '';
        out.push({ label: label, value: value, share: share });
      }
      return out;
    }

    /** The debug object of the target window. */
    function debugOf() {
      try {
        return target.SUMIMI_DEBUG || null;
      } catch (e) {
        return null;
      }
    }

    function iso(ms) {
      return new Date(ms).toISOString();
    }

    /** The text that is handed over — the whole thing, in one block. */
    function compose(rect) {
      var debug = debugOf();
      var lines = [];
      lines.push('=== sumimi debug ===');
      lines.push('at: ' + iso(Date.now()));
      lines.push('url: ' + target.location.href);

      lines.push('');
      lines.push('--- 页面 (state) ---');
      if (debug && debug.state) {
        var s = debug.state;
        lines.push('view: ' + s.view + '   site: ' + (s.site || '(the wall)'));
        lines.push('window: ' + iso(s.window.start) + ' → ' + iso(s.window.end) + '   bucket: ' + s.granularity);
        lines.push('range: ' + s.range + ' (offset ' + s.offset + ')   compare: ' + s.compare + '   bars: ' + s.bars);
        lines.push('filters: ' + (Object.keys(s.filters || {}).length ? JSON.stringify(s.filters) : '(none)'));
        lines.push('language: ' + s.language + '   theme: ' + s.theme);
      } else {
        lines.push('(the page did not hand over its state)');
      }

      lines.push('');
      lines.push('--- 选中的区域 (selection) ---');
      lines.push('rect: ' + rect.x + ',' + rect.y + ' ' + rect.width + '×' + rect.height);
      var rows = rowsIn(rect);
      if (rows.length) {
        lines.push('rows:');
        rows.forEach(function (row) {
          lines.push('  ' + row.label + '   ' + row.value + '   ' + row.share);
        });
      }
      var cards = [];
      elementsIn(rect).forEach(function (node) {
        var card = cardOf(node);
        if (!card) return;
        if (cards.some(function (c) { return c.title === card.title; })) return;
        cards.push(card);
      });
      cards.forEach(function (card) {
        lines.push('card: ' + card.title + (card.numbers.length ? '   ' + card.numbers.join(' · ') : ''));
      });

      // **The numbers of the tiles in the region** ⇒ ⇒ (a tile is not a table
      // row ⇒ ⇒ — and it is the tiles that carry the headline numbers ⇒ ⇒).
      var tiles = [];
      elementsIn(rect).forEach(function (node) {
        if (!node.classList || !node.classList.contains('tile')) return;
        var label = node.querySelector('.tile-label');
        var value = node.querySelector('.tile-value');
        tiles.push({
          label: label ? textOf(label) : '',
          value: value ? textOf(value) : ''
        });
      });
      if (tiles.length) {
        lines.push('tiles:');
        tiles.forEach(function (tile) {
          lines.push('  ' + tile.label + '   ' + tile.value);
        });
      }

    lines.push('');
    lines.push('--- 控件 (controls) ---');
    var controls = controlsIn(rect);
    if (controls.length) {
      controls.forEach(function (control) {
        if (control.kind === 'select') {
          lines.push('select ' + control.path +
            (control.label ? '   (' + control.label + ')' : '') +
            '   value=' + JSON.stringify(control.value));
          control.options.forEach(function (option) {
            lines.push('    ' + option);
          });
          if (control.empty) {
            lines.push('    ** ' + control.empty + ' option(s) have no text **');
          }
        } else {
          lines.push('input ' + control.path +
            (control.label ? '   (' + control.label + ')' : '') +
            '   type=' + control.type +
            '   value=' + JSON.stringify(control.value) +
            (control.placeholder ? '   placeholder=' + JSON.stringify(control.placeholder) : ''));
        }
      });
    } else {
      lines.push('(none)');
    }

      // **The leaves are the ones with the words** ⇒ ⇒ — the containers only
      // say where they are ⇒ ⇒ (the path says that too ⇒ ⇒).
      var picked = elementsIn(rect).filter(function (node) {
        return !node.querySelector('*') && textOf(node);
      }).slice(0, 20);
      if (picked.length) {
        lines.push('elements:');
        picked.forEach(function (node) {
          lines.push('  ' + pathOf(node) + '   "' + textOf(node) + '"' + attrsOf(node));
        });
      }

      lines.push('');
      lines.push('--- 请求 (requests) ---');
      if (debug && debug.requests && debug.requests.length) {
        // **Only the last forty** ⇒ ⇒ (a page that loaded the wall first made
        // seventy requests ⇒ ⇒ — the recent ones are the ones that matter ⇒ ⇒).
        var all = debug.requests;
        var from = Math.max(0, all.length - 40);
        if (from > 0) lines.push('(' + from + ' older ones before these)');
        all.slice(from).forEach(function (r) {
          lines.push(r.status + ' ' + r.path + '   ' + r.bytes + ' B' +
            (r.rows === null || r.rows === undefined ? '' : '   ' + r.rows + ' rows'));
        });
      } else {
        lines.push('(none)');
      }

      lines.push('');
      lines.push('--- 计时 (timing) ---');
      if (debug && debug.timing) {
        var t = debug.timing;
        lines.push(t.count + ' requests · the slowest ' + (t.serverMs || 0) + ' ms on the server · ' + (t.totalMs || 0) + ' ms here');
      }

      lines.push('');
      lines.push('--- 报错 (errors) ---');
      if (debug && debug.errors && debug.errors.length) {
        debug.errors.forEach(function (e) {
          lines.push(e.what + ': ' + e.message + (e.where ? '   (' + e.where + ')' : ''));
        });
      } else {
        lines.push('(none)');
      }

      lines.push('');
      lines.push('--- 浏览器 (browser) ---');
      if (debug && debug.browser) {
        var b = debug.browser;
        lines.push(b.userAgent);
        lines.push(b.width + '×' + b.height + '   ratio ' + b.ratio + '   ' + b.language);
      }

      return lines.join('\n');
    }

    /** Hand the text over: the clipboard, and the instance's log. */
    function deliver(rect) {
      var text = compose(rect);

      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).catch(function () {});
      }

      // **The instance's log** ⇒ ⇒ — the endpoint is already there ⇒ ⇒.
      try {
        var token = target.localStorage.getItem('sumimi.token');
        var headers = { 'Content-Type': 'application/json' };
        if (token) headers.Authorization = 'Bearer ' + token;
        fetch(target.location.origin + '/api/logs', {
          method: 'POST',
          headers: headers,
          body: JSON.stringify({
            at: iso(Date.now()).slice(0, 19),
            level: 'info',
            kind: 'debug',
            actor: null,
            websiteId: (debugOf() && debugOf().state) ? debugOf().state.site : null,
            message: 'a region of the dashboard was picked',
            data: text
          })
        }).catch(function () {});
      } catch (e) {
        /* the log is a convenience; the clipboard is the thing */
      }

      // **And it is shown** ⇒ ⇒ — so a person can read it without pasting it
      // anywhere ⇒ ⇒.
      var panel = doc.createElement('pre');
      panel.textContent = text;
      panel.style.cssText = [
        'position:fixed', 'inset:20px', 'z-index:2147483647', 'overflow:auto',
        'margin:0', 'padding:16px', 'border:1px solid #2b4066', 'border-radius:8px',
        'background:#0b1220', 'color:#cfe0f5', 'font:12px/1.5 ui-monospace,monospace',
        'white-space:pre-wrap'
      ].join(';');
      panel.addEventListener('click', function () { panel.remove(); });
      doc.body.appendChild(panel);
    }

    button.addEventListener('click', function () {
      if (picking) stopPicking();
      else startPicking();
    });

    doc.addEventListener('keydown', function (event) {
      if (event.altKey && event.shiftKey && (event.key === 'D' || event.key === 'd')) {
        event.preventDefault();
        if (picking) stopPicking();
        else startPicking();
      }
    });

    // **The button waits for the body** ⇒ ⇒ — the layer is injected into the
    // head, and there is no body yet at that point ⇒ ⇒.
    function mount() {
      doc.body.appendChild(button);
    }
    if (doc.readyState === 'loading') {
      doc.addEventListener('DOMContentLoaded', mount, { once: true });
    } else {
      mount();
    }
  }

  // --- the window to work on ------------------------------------------------

  var started = false;
  function once(target) {
    if (started) return;
    started = true;
    boot(target);
  }

  if (window.SUMIMI_DEBUG_TARGET) {
    once(window.SUMIMI_DEBUG_TARGET);
  } else {
    var frame = document.querySelector('iframe');
    if (!frame) {
      once(window);
    } else {
      // **A frame's document arrives with the frame** ⇒ ⇒ — so the picker
      // waits for it ⇒ ⇒ (and the frame may already be there ⇒ ⇒).
      frame.addEventListener('load', function () { once(frame.contentWindow); }, { once: true });
      if (frame.contentDocument && frame.contentDocument.readyState !== 'loading') {
        once(frame.contentWindow);
      }
    }
  }
})();
