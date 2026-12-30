/*!
 * The uptime page — **the targets and their own pages**.
 *
 * What this is:
 *   The monitoring half of the dashboard, in one file of its own. It is the
 *   list of the targets (the view column, the level's shape, the members),
 *   and a target's own page (its settings, its addresses, its heartbeats).
 *
 * How it is served:
 *   The Rust backend serves a tiny HTML shell that loads
 *   `<base>/sumimi-app.js`, `<base>/sumimi-uptime.js` and `<base>/sumimi.css`.
 *   The app mounts this file at boot and hands it what it needs — the DOM
 *   helper, the translator, the API, the state — so neither file reaches into
 *   the other's innards.
 */
(function (global) {
  'use strict';

  // **What the app gives us** — set when it mounts this file.
  var kit = null;
  var el, t, request, state, trace, num, latency, clear, writeHashState;
  var renderShell, syncTitle, scheduleRefresh, rangeWindow, granularityFor;
  var bucketStart, nextBucket, momentLabel, errorMessage;

  /**
   * **Mount** — the app hands over what this file needs, and gets back the
   * few things the app itself calls (the page, the loader, the buckets).
   */
  function mount(theKit) {
    kit = theKit;
    el = theKit.el;
    t = theKit.t;
    request = theKit.request;
    state = theKit.state;
    trace = theKit.trace;
    num = theKit.num;
    latency = theKit.latency;
    clear = theKit.clear;
    writeHashState = theKit.writeHashState;
    renderShell = theKit.renderShell;
    syncTitle = theKit.syncTitle;
    scheduleRefresh = theKit.scheduleRefresh;
    rangeWindow = theKit.rangeWindow;
    granularityFor = theKit.granularityFor;
    bucketStart = theKit.bucketStart;
    nextBucket = theKit.nextBucket;
    momentLabel = theKit.momentLabel;
    errorMessage = theKit.errorMessage;
    theKit.ready({
      openUptime: openUptime,
      loadUptime: loadUptime,
      paintUptime: paintUptime,
      renderUptime: renderUptime,
      uptimeBuckets: uptimeBuckets
    });
  }

  function openUptime() {
    state.view = 'uptime';
    state.openSiteId = null;
    // **The view's own filters come back** — they were there when the reader
    // was last on this view.
    uptimeLoadViewState();
    writeHashState();
    syncTitle();
    renderUptime();
    loadUptime();
    scheduleRefresh();
  }

  function uptimeTargets() {
    return state.uptimeTargets || [];
  }

  function renderUptime() {
    var wallRoot = kit.getWallRoot();
    if (!wallRoot) return;
    clear(wallRoot);
    wallRoot.className = 'wall is-uptime';

    var body = el('div', { class: 'page-body' });
    wallRoot.appendChild(body);
    var inner = el('div', { class: 'page-body-inner' });
    body.appendChild(inner);

    // **The head** — the five numbers (Kuma's headline).
    inner.appendChild(uptimeHead());

    // **The column** — the target's own page, or the whole picture.
    var col = el('section', { class: 'uptime-col' });
    var target = state.uptimeTargetId ? uptimeTargetById(state.uptimeTargetId) : null;
    if (target) {
      // **The monitor's own page** — its settings, its addresses, its recent
      // checks, and what can be done to it (Kuma's monitor page).
      col.appendChild(uptimeTargetPage(target));
    } else {
      // **The shape of the whole** — its number and its bar.
      col.appendChild(el('div', { class: 'uptime-shape', id: 'sumimi-uptime-shape' }));
      // **The events** — the changes, across everything (Kuma's table).
      col.appendChild(el('div', { class: 'uptime-events', id: 'sumimi-uptime-events' }));
      col.appendChild(el('div', { class: 'uptime-add-holder', id: 'sumimi-uptime-add' }));
    }
    inner.appendChild(col);

    paintUptime();
    loadUptimeEvents();
  }

  /**
   * **The events** — the changes, across every target.
   *
   * **Kuma's table**: the name, the state, the moment, and what happened.
   */
  function loadUptimeEvents() {
    var window = rangeWindow();
    return request('/api/uptime/events?startAt=' + window.start + '&endAt=' + window.end + '&limit=50')
      .then(function (answer) {
        state.uptimeEvents = (answer && answer.events) || [];
        paintUptimeEvents();
      })
      .catch(function () {
        state.uptimeEvents = [];
        paintUptimeEvents();
      });
  }

  /** **The table of the changes.** */
  function paintUptimeEvents() {
    var holder = document.getElementById('sumimi-uptime-events');
    if (!holder) return;
    clear(holder);
    var events = state.uptimeEvents || [];
    var rows = events.map(function (event) {
      var kind = event.status === 1 ? 'up' : event.status === 4 ? 'unknown' : event.status === 2 ? 'pending' : 'down';
      return el('tr', {}, [
        el('td', {}, [el('a', {
          class: 'uptime-event-name',
          href: '/uptime/' + encodeURIComponent(event.targetId),
          text: event.name || event.targetId
        })]),
        el('td', { class: 'uptime-event-state is-' + kind, text: uptimeStateWord(event.status) }),
        el('td', { class: 'uptime-event-at', text: event.at ? String(event.at).replace('T', ' ').slice(0, 19) : '' }),
        el('td', { class: 'uptime-event-message', text: event.message || '' })
      ]);
    });
    holder.appendChild(el('h3', { class: 'card-title', text: t('uptime.events') }));
    holder.appendChild(rows.length
      ? el('table', { class: 'uptime-events-table' }, [
        el('thead', {}, [el('tr', {}, [
          el('th', { text: t('uptime.name') }),
          el('th', { text: t('uptime.state') }),
          el('th', { text: t('uptime.when') }),
          el('th', { text: t('uptime.message') })
        ])]),
        el('tbody', {}, rows)
      ])
      : el('p', { class: 'empty-hint', text: t('uptime.noEvents') }));
  }

  function uptimeTargetPage(target) {
    var rules = uptimeRulesOf(target);
    var checks = (target.checks || []).slice().sort(function (a, b) {
      return (uptimeAt(b) || 0) - (uptimeAt(a) || 0);
    });
    var availability = target.availability || {};
    var state_ = target.state || {};
    var kind = state_.state || 'none';
    if (kind !== 'none' && state_.current === false) kind = 'unknown';

    // **The form** — every knob the monitor has.
    var field = function (label, input) {
      return el('label', { class: 'uptime-field' }, [el('span', { class: 'uptime-field-label', text: label }), input]);
    };
    var input = function (key, value, type, placeholder) {
      return el('input', {
        type: type || 'text',
        class: 'field-input',
        value: value === undefined || value === null ? '' : String(value),
        placeholder: placeholder || '',
        'data-key': key,
        autocomplete: 'off'
      });
    };
    var check = function (key, value) {
      return el('input', { type: 'checkbox', class: 'uptime-check', 'data-key': key, 'data-kind': 'bool' });
    };
    if (rules.invertKeyword) check.checked = true;
    if (rules.upsideDown) check.checked = true;

    var name = input('name', target.name);
    var url = input('url', target.url);
    var kindSelect = el('select', { class: 'field-input', 'data-key': 'monitorType' }, uptimeKindOptions().map(function (option) {
      var value = option.value;
      return el('option', { value: value, text: value.toUpperCase(), selected: value === (target.monitorType || 'http') });
    }));
    var interval = input('intervalSecs', target.intervalSecs, 'number');
    var timeout = input('timeoutSecs', target.timeoutSecs, 'number');
    var retries = input('maxRetries', target.maxRetries, 'number');
    var retryInterval = input('retryIntervalSecs', target.retryIntervalSecs, 'number');
    var codes = input('acceptedStatuscodes', rules.acceptedStatuscodes);
    var keyword = input('keyword', rules.keyword);
    var invert = check('invertKeyword');
    var upside = check('upsideDown');
    var jsonPath = input('jsonPath', rules.jsonPath);
    var jsonOperator = el('select', { class: 'field-input', 'data-key': 'jsonPathOperator' }, ['==', '!=', '>', '>=', '<', '<='].map(function (operator) {
      return el('option', { value: operator, text: operator, selected: operator === (rules.jsonPathOperator || '==') });
    }));
    var expected = input('expectedValue', rules.expectedValue);
    var tags = input('tags', uptimeTags(target).join(', '));
    var parent = el('select', { class: 'field-input', 'data-key': 'parentId' }, uptimeGroupOptions().map(function (option) {
      var value = option.value;
      return el('option', { value: value, text: option.textContent, selected: value === (target.parentId || '') });
    }));
    var paused = check('paused');
    if (rules.paused) paused.checked = true;

    var form = el('form', {
      class: 'uptime-settings',
      onsubmit: function (event) {
        event.preventDefault();
        var payload = {
          name: name.value.trim(),
          url: url.value.trim(),
          monitorType: kindSelect.value,
          intervalSecs: Number(interval.value || 0),
          timeoutSecs: Number(timeout.value || 0),
          maxRetries: Number(retries.value || 0),
          retryIntervalSecs: Number(retryInterval.value || 0),
          parentId: parent.value,
          tags: tags.value.split(',').map(function (tag) { return tag.trim(); }).filter(function (tag) { return !!tag; }),
          rules: {
            acceptedStatuscodes: codes.value.trim() || undefined,
            keyword: keyword.value.trim() || undefined,
            invertKeyword: invert.checked,
            upsideDown: upside.checked,
            jsonPath: jsonPath.value.trim() || undefined,
            jsonPathOperator: jsonOperator.value,
            expectedValue: expected.value.trim() || undefined,
            paused: paused.checked
          }
        };
        request('/api/uptime/targets/' + target.id, { method: 'PATCH', body: payload })
          .then(function () { loadUptime(); })
          .catch(function (error) { sayError(error); });
      }
    }, [
      el('h3', { class: 'card-title', text: t('uptime.settings') }),
      el('div', { class: 'uptime-settings-grid' }, [
        field(t('uptime.fieldName'), name),
        field(t('uptime.fieldKind'), kindSelect),
        field(t('uptime.fieldUrl'), url),
        field(t('uptime.fieldInterval'), interval),
        field(t('uptime.fieldTimeout'), timeout),
        field(t('uptime.fieldRetries'), retries),
        field(t('uptime.fieldRetryInterval'), retryInterval),
        field(t('uptime.fieldCodes'), codes),
        field(t('uptime.fieldKeyword'), keyword),
        field(t('uptime.fieldInvert'), invert),
        field(t('uptime.fieldUpside'), upside),
        field(t('uptime.fieldJsonPath'), jsonPath),
        field(t('uptime.fieldJsonOperator'), jsonOperator),
        field(t('uptime.fieldExpected'), expected),
        field(t('uptime.fieldTags'), tags),
        field(t('uptime.fieldGroup'), parent),
        field(t('uptime.fieldPaused'), paused)
      ]),
      el('button', { type: 'submit', class: 'btn btn-primary', text: t('uptime.save') })
    ]);

    // **The recent heartbeats** — with the reason, which is the part that
    // tells the reader what happened.
    var rows = checks.slice(0, 60).map(function (check) {
      return el('tr', {}, [
        el('td', { class: 'uptime-check-at', text: check.at ? String(check.at).replace('T', ' ').slice(0, 19) : '' }),
        el('td', { class: 'uptime-check-state is-' + (check.status === 1 ? 'up' : check.status === 4 ? 'unknown' : check.status === 2 ? 'pending' : 'down'), text: uptimeStateWord(check.status) }),
        el('td', { class: 'uptime-check-message', text: check.error || '' })
      ]);
    });
    var table = rows.length
      ? el('table', { class: 'uptime-checks' }, [
        el('thead', {}, [el('tr', {}, [
          el('th', { text: t('uptime.when') }),
          el('th', { text: t('uptime.state') }),
          el('th', { text: t('uptime.message') })
        ])]),
        el('tbody', {}, rows)
      ])
      : el('p', { class: 'empty-hint', text: t('uptime.noChecks') });

    return el('div', { class: 'uptime-target' }, [
      el('div', { class: 'uptime-target-head' }, [
        el('h2', { class: 'uptime-target-title', text: target.name || target.url }),
        el('span', { class: 'uptime-state is-' + kind, text: uptimeStateWord(kind === 'none' ? 0 : (kind === 'up' ? 1 : kind === 'unknown' ? 4 : 0)) }),
        el('span', { class: 'uptime-percent-value', text: uptimePercent(availability) }),
        el('button', {
          type: 'button',
          class: 'btn btn-sm',
          text: t('uptime.back'),
          onclick: function () {
            state.uptimeTargetId = '';
            window.history.replaceState(null, '', '/uptime');
            renderUptime();
          }
        })
      ]),
      el('div', { class: 'uptime-target-body' }, [
        el('div', { class: 'uptime-target-settings' }, [form]),
        el('div', { class: 'uptime-target-checks' }, [
          el('h3', { class: 'card-title', text: t('uptime.recentChecks') }),
          table
        ])
      ])
    ]);
  }

  function uptimeRulesOf(target) {
    try {
      return JSON.parse(target.rules || '{}') || {};
    } catch (error) {
      return {};
    }
  }

  function uptimeStateWord(status) {
    if (status === 1) return t('uptime.up');
    if (status === 2) return t('uptime.pending');
    if (status === 3) return t('uptime.maintenance');
    if (status === 4) return t('uptime.unknown');
    return t('uptime.down');
  }

  function sayError(error) {
    var text = errorMessage(error);
    if (window.console && console.warn) console.warn('[sumimi] ✗ ' + text);
  }

  function uptimeTargetById(id) {
    var targets = uptimeTargets();
    for (var index = 0; index < targets.length; index += 1) {
      if (targets[index].id === id) return targets[index];
    }
    return null;
  }

  function uptimeKindOptions() {
    var kinds = state.uptimeKinds && state.uptimeKinds.length
      ? state.uptimeKinds
      : ['http', 'https', 'tcp', 'dns'];
    return kinds.map(function (kind) {
      var label = kind.toUpperCase();
      if (kind === 'http') label = 'HTTP';
      if (kind === 'https') label = 'HTTPS';
      return el('option', { value: kind, text: label });
    });
  }

  function uptimeKindInto() {
    var select = document.getElementById('sumimi-uptime-kind');
    if (!select) return;
    var chosen = select.value;
    clear(select);
    uptimeKindOptions().forEach(function (option) {
      select.appendChild(option);
    });
    if (chosen) select.value = chosen;
  }

  function uptimeHead() {
    return el('div', { class: 'uptime-head' }, [
      el('div', { class: 'uptime-head-text' }, [
        el('h2', { class: 'uptime-head-title', text: t('uptime.title') }),
        el('p', { class: 'wall-sub', text: t('uptime.subtitle') })
      ]),
      el('div', { class: 'uptime-head-tiles', id: 'sumimi-uptime-tiles' })
    ]);
  }

  function uptimeTiles(targets) {
    var counts = { up: 0, down: 0, unknown: 0, none: 0, paused: 0 };
    targets.forEach(function (target) {
      var kind = uptimeKind(target);
      counts[kind] = (counts[kind] || 0) + 1;
      if (uptimeIsPaused(target)) counts.paused += 1;
    });
    // **The five numbers** — Kuma's headline (up · down · maintenance ·
    // unknown · paused).
    var tiles = [
      { label: t('uptime.up'), value: num(counts.up || 0), kind: 'is-up' },
      { label: t('uptime.down'), value: num(counts.down || 0), kind: 'is-down' },
      { label: t('uptime.maintenance'), value: num(counts.maintenance || 0), kind: 'is-maintenance' },
      { label: t('uptime.unknown'), value: num(counts.unknown || 0), kind: 'is-unknown' },
      { label: t('uptime.paused'), value: num(counts.paused || 0), kind: 'is-paused' }
    ];
    var holder = document.getElementById('sumimi-uptime-tiles');
    if (!holder) return;
    clear(holder);
    tiles.forEach(function (tile) {
      holder.appendChild(el('div', { class: 'uptime-tile ' + tile.kind }, [
        el('p', { class: 'uptime-tile-value', text: tile.value }),
        el('p', { class: 'uptime-tile-label', text: tile.label })
      ]));
    });
  }

  /** **Is the monitor paused?** — the knob in its own rules. */
  function uptimeIsPaused(target) {
    return !!(uptimeRulesOf(target) || {}).paused;
  }

  function uptimeKind(target) {
    var server = target.state || {};
    var kind = server.state || 'none';
    if (kind !== 'none' && server.current === false) kind = 'unknown';
    return kind;
  }

  /**
   * **The search** — the name, or a tag (Kuma's search box).
   */
  function uptimeSearch() {
    var input = el('input', {
      type: 'search',
      class: 'field-input uptime-search',
      placeholder: t('uptime.search'),
      value: state.uptimeSearch || '',
      oninput: function (event) {
        state.uptimeSearch = event.target.value || '';
        paintUptimeViews();
      }
    });
    return el('div', { class: 'uptime-search-holder' }, [input]);
  }

  /**
   * **Does the monitor match the search?** — its name, its address, or one of
   * its tags.
   */
  function uptimeMatchesSearch(target) {
    var text = (state.uptimeSearch || '').trim().toLowerCase();
    if (!text) return true;
    if ((target.name || '').toLowerCase().indexOf(text) >= 0) return true;
    if ((target.url || '').toLowerCase().indexOf(text) >= 0) return true;
    return uptimeTags(target).some(function (tag) {
      return tag.toLowerCase().indexOf(text) >= 0;
    });
  }

  function uptimeFilters() {
    var tags = {};
    (state.uptimeTargets || []).forEach(function (target) {
      uptimeTags(target).forEach(function (tag) { tags[tag] = true; });
    });
    var names = Object.keys(tags).sort();
    var states = ['all', 'up', 'down', 'unknown'];
    var buttons = states.map(function (kind) {
      return el('button', {
        type: 'button',
        class: 'uptime-filter' + (state.uptimeFilter === kind ? ' is-on' : ''),
        text: kind === 'all' ? t('uptime.filter.all') : t('uptime.' + kind),
        onclick: function () {
          state.uptimeFilter = kind;
          uptimeSaveViewState();
          paintUptime();
        }
      });
    });
    var tagPicker = names.length
      ? el('select', {
          class: 'uptime-filter-tag',
          onchange: function (event) {
            state.uptimeTag = event.target.value || '';
            uptimeSaveViewState();
            paintUptime();
          }
        }, [el('option', { value: '', text: t('uptime.filter.all') })].concat(
          names.map(function (tag) {
            return el('option', {
              value: tag,
              text: tag,
              selected: state.uptimeTag === tag
            });
          })
        ))
      : null;
    return el('div', { class: 'uptime-filters' }, [
      el('div', { class: 'uptime-filter-group' }, buttons),
      tagPicker ? el('div', { class: 'uptime-filter-group' }, [
        el('span', { class: 'uptime-filter-label', text: t('uptime.filter.tag') }),
        tagPicker
      ]) : null
    ]);
  }

  function uptimeTags(target) {
    var tags = target.tags;
    if (!tags) return [];
    if (Array.isArray(tags)) return tags;
    try {
      var parsed = JSON.parse(tags);
      return Array.isArray(parsed) ? parsed : [];
    } catch (error) {
      return [];
    }
  }

  /**
   * **The way to add one** — a button, and the form when it is pressed
   * (Kuma's "+ Add monitor").
   */
  function uptimeAddHolder() {
    var open = !!state.uptimeAddOpen;
    var button = el('button', {
      type: 'button',
      class: 'btn btn-primary',
      text: t('uptime.add'),
      onclick: function () {
        state.uptimeAddOpen = !state.uptimeAddOpen;
        paintUptime();
      }
    });
    if (!open) return button;
    return el('div', { class: 'uptime-add' }, [button, uptimeAddForm()]);
  }

  function uptimeAddForm() {
    // **What the server said** — a line under the form, and it is empty
    // until something goes wrong.
    var message = el('p', { class: 'uptime-add-message' });
    var say = function (text) {
      message.textContent = text || '';
      message.className = text ? 'uptime-add-message is-error' : 'uptime-add-message';
    };
    // **The browser must not fill this in by itself** — a monitor that was
    // made by accident is a target that is checked from then on.
    var name = el('input', { type: 'text', class: 'field-input', autocomplete: 'off', placeholder: t('uptime.addName') });
    // **The address is not always a URL** — a host and a port are not one, so
    // the field takes text.
    var url = el('input', { type: 'text', class: 'field-input', autocomplete: 'off', placeholder: t('uptime.addUrl') });
    var kind = el('select', { class: 'field-input', id: 'sumimi-uptime-kind' }, uptimeKindOptions());
    // **A group holds other targets** — it is not watched itself, so it has
    // no address.
    kind.appendChild(el('option', { value: 'group', text: t('uptime.group') }));
    // **The group to go under** — the ones that hold other targets.
    var group = el('select', { class: 'field-input' }, uptimeGroupOptions());
    var interval = el('input', {
      type: 'number',
      min: '0',
      class: 'field-input',
      placeholder: t('uptime.instanceInterval')
    });

    // **The rules** — Kuma's knobs ⇒ ⇒ — folded away until they are wanted
    // ⇒ ⇒.
    var codes = el('input', { type: 'text', class: 'field-input', placeholder: t('uptime.acceptedCodes') });
    var keyword = el('input', { type: 'text', class: 'field-input', placeholder: t('uptime.keyword') });
    var invert = el('input', { type: 'checkbox', class: 'uptime-check' });
    var upside = el('input', { type: 'checkbox', class: 'uptime-check' });
    var tags = el('input', { type: 'text', class: 'field-input', placeholder: t('uptime.tagsHint') });

    var advanced = el('details', { class: 'uptime-advanced' }, [
      el('summary', { text: t('uptime.advanced') }),
      el('div', { class: 'uptime-advanced-fields' }, [
        el('label', { class: 'uptime-field' }, [codes]),
        el('label', { class: 'uptime-field' }, [keyword]),
        el('label', { class: 'uptime-field is-check' }, [invert, el('span', { text: t('uptime.invertKeyword') })]),
        el('label', { class: 'uptime-field is-check' }, [upside, el('span', { text: t('uptime.upsideDown') })]),
        el('label', { class: 'uptime-field' }, [tags])
      ])
    ]);

    return el('form', {
      class: 'uptime-add',
      onsubmit: function (event) {
        event.preventDefault();
        var value = url.value.trim();
        var isGroup = kind.value === 'group';
        if (!value && !isGroup) return;
        var rules = {};
        if (codes.value.trim()) rules.acceptedStatuscodes = codes.value.trim();
        if (keyword.value.trim()) rules.keyword = keyword.value.trim();
        if (invert.checked) rules.invertKeyword = true;
        if (upside.checked) rules.upsideDown = true;
        var list = tags.value.split(',')
          .map(function (tag) { return tag.trim(); })
          .filter(function (tag) { return !!tag; });
        request('/api/uptime/targets', {
          method: 'POST',
          body: {
            name: name.value.trim() || value || t('uptime.group'),
            url: value,
            monitorType: kind.value,
            intervalSecs: Number(interval.value || 0),
            rules: rules,
            tags: list,
            parentId: group.value
          }
        }).then(function () {
          name.value = '';
          url.value = '';
          interval.value = '';
          codes.value = '';
          keyword.value = '';
          tags.value = '';
          say('');
          loadUptime();
        }).catch(function (error) {
          // **The failure is said out loud** — a form that does nothing is
          // the worst kind of broken.
          say(errorMessage(error));
        });
      }
    }, [
      el('div', { class: 'uptime-add-fields' }, [name, url, kind, group, interval]),
      advanced,
      el('button', { type: 'submit', class: 'btn btn-primary', text: t('uptime.add') }),
      message,
      el('p', { class: 'uptime-add-hint', text: t('uptime.everyMinute') })
    ]);
  }

  function askToStop(target) {
    var row = document.querySelector('.uptime-row[data-target="' + target.id + '"]');
    if (!row) return;
    var tools = row.querySelector('.uptime-row-tools');
    if (!tools) return;
    clear(tools);
    tools.appendChild(el('p', { class: 'uptime-stop-ask', text: t('uptime.removeAsk') }));
    tools.appendChild(el('button', {
      type: 'button',
      class: 'btn btn-sm is-danger',
      onclick: function () {
        request('/api/uptime/targets/' + target.id, { method: 'DELETE' })
          .then(function () { loadUptime(); })
          .catch(function (error) {
            trace('✗ the uptime: ' + errorMessage(error));
          });
      }
    }, [t('uptime.removeYes')]));
    tools.appendChild(el('button', {
      type: 'button',
      class: 'btn btn-sm',
      onclick: function () { paintUptime(); }
    }, [t('uptime.removeNo')]));
  }

  function uptimeChange(target, change) {
    request('/api/uptime/targets/' + target.id, {
      method: 'PATCH',
      body: change
    }).then(function () { loadUptime(); })
      .catch(function (error) {
        trace('✗ the uptime: ' + errorMessage(error));
      });
  }

  function uptimeIncidents(target) {
    var incidents = target.incidents || [];
    if (!incidents.length) return null;
    var last = incidents[incidents.length - 1];
    var text;
    if (last.to === null || last.to === undefined) {
      text = t('uptime.eventGoing') + ' · ' + num(last.checks) + ' ' +
        (last.checks === 1 ? t('uptime.check') : t('uptime.checks'));
    } else {
      text = t('uptime.events') + ' ' + num(incidents.length) + ' · ' +
        t('uptime.eventLast') + ' ' + uptimeWhen(last.from) + ' · ' +
        uptimeDuration(last.durationSecs);
    }
    return el('p', { class: 'uptime-facts is-events', text: text });
  }

  function uptimeWhen(at) {
    var then = new Date(at);
    if (Number.isNaN(then.getTime())) return '—';
    var hours = Math.floor((Date.now() - then.getTime()) / 3600000);
    if (hours < 1) return t('uptime.justNow');
    if (hours < 24) return num(hours) + ' ' + t('uptime.hoursAgo');
    return num(Math.floor(hours / 24)) + ' ' + t('uptime.daysAgo');
  }

  function uptimeDuration(seconds) {
    var minutes = Math.round((seconds || 0) / 60);
    if (minutes < 1) return num(seconds || 0) + 's';
    if (minutes < 60) return num(minutes) + 'm';
    return num(Math.floor(minutes / 60)) + 'h ' + num(minutes % 60) + 'm';
  }

  function uptimePercent(availability) {
    if (!availability || !availability.checks) return '—';
    // **Nothing could be said** — every check was one we could not make —
    // is not zero per cent, it is nothing said yet.
    if (availability.unknown && availability.unknown === availability.checks) return '—';
    if (typeof availability.percent !== 'number') return '—';
    return availability.percent.toFixed(2) + '%';
  }

  function uptimeInWindow(target) {
    if (typeof target.inMaintenance === 'boolean') return target.inMaintenance;
    var windows = target.maintenance;
    if (!windows || !windows.length) return false;
    var now = Date.now();
    return windows.some(function (window) {
      if (!window) return false;
      var from = window.from ? Date.parse(window.from) : null;
      var to = window.to ? Date.parse(window.to) : null;
      if (from !== null && Number.isNaN(from)) from = null;
      if (to !== null && Number.isNaN(to)) to = null;
      if (from !== null && now < from) return false;
      if (to !== null && now >= to) return false;
      return true;
    });
  }

  function uptimeBadges(target) {
    var out = [];
    out.push(el('span', { class: 'uptime-badge is-kind', text: target.monitorType || 'http' }));
    // **What the monitor does about itself** — paused, or under a window.
    if (target.paused) {
      out.push(el('span', { class: 'uptime-badge is-paused', text: t('uptime.paused') }));
    } else if (uptimeInWindow(target)) {
      out.push(el('span', { class: 'uptime-badge is-maintenance', text: t('uptime.maintenance') }));
    }
    var interval = target.intervalSecs || 0;
    out.push(el('span', {
      class: 'uptime-badge',
      text: interval > 0
        ? t('uptime.every') + ' ' + num(interval) + ' ' + t('uptime.seconds')
        : t('uptime.instanceInterval')
    }));
    uptimeTags(target).forEach(function (tag) {
      out.push(el('span', { class: 'uptime-badge is-tag', text: tag }));
    });
    return out;
  }

  function loadUptime() {
    trace('load the uptime');
    var window = rangeWindow();
    return request('/api/uptime/targets?startAt=' + window.start + '&endAt=' + window.end + '&limit=10000')
      .then(function (answer) {
        state.uptimeTargets = (answer && answer.targets) || [];
        // **The kinds the server can ask** — the page's list comes from here.
        state.uptimeKinds = (answer && answer.kinds) || [];
        // **The global's numbers** — the server's, like every other level's.
        state.uptimeGlobal = (answer && answer.global) || null;
        uptimeKindInto();
        // **The workspaces carry the counts** — the bar on the left says how
        // many monitors each one has.
        renderShell();
        paintUptime();
      })
      .catch(function (error) {
        trace('✗ the uptime: ' + ((error && error.stack) || errorMessage(error)));
        state.uptimeTargets = [];
        paintUptime();
      });
  }

  function paintUptime() {
    paintUptimeViews();
    paintUptimeShape();
    paintUptimeEvents();
    uptimeTiles(uptimeTargets());

    var list = document.getElementById('sumimi-uptime-list');
    if (!list) return;
    clear(list);

    // **The filter** — the state, and the tag (the view's own).
    var kind = state.uptimeFilter || 'all';
    var tag = state.uptimeTag || '';
    var shown = uptimeViewMembers(state.uptimeView || '*').filter(function (target) {
      if (kind !== 'all' && uptimeKind(target) !== kind) return false;
      if (tag && uptimeTags(target).indexOf(tag) < 0) return false;
      return true;
    });

    if (!shown.length) {
      list.appendChild(el('div', { class: 'empty' }, [
        el('p', { class: 'empty-title', text: t('uptime.empty') }),
        el('p', { class: 'empty-hint', text: t('uptime.emptyHint') })
      ]));
      return;
    }
    shown.forEach(function (target) {
      list.appendChild(uptimeRow(target));
    });
    // **The counts** — the whole, not the view's share: they are the
    // instance's headline.
    uptimeTiles(uptimeTargets());
  }

  function uptimeLevel() {
    var view = state.uptimeView || '*';
    if (view === '*') return state.uptimeGlobal || null;
    var targets = uptimeTargets();
    for (var index = 0; index < targets.length; index += 1) {
      if (targets[index].id === view) return targets[index];
    }
    return state.uptimeGlobal || null;
  }

  function paintUptimeShape() {
    var holder = document.getElementById('sumimi-uptime-shape');
    if (!holder) return;
    clear(holder);
    var level = uptimeLevel();
    if (!level) return;
    var availability = level.availability || {};
    // **The checks of the level** — the global's are every target's together
    // (the page has them already; the server only sends the numbers).
    var checks = [];
    var members = uptimeViewMembers(state.uptimeView || '*');
    members.forEach(function (target) {
      (target.checks || []).forEach(function (check) { checks.push(check); });
    });
    checks.sort(function (a, b) {
      return (uptimeAt(a) || 0) - (uptimeAt(b) || 0);
    });
    var window = rangeWindow();
    var barWindow = state.range === 'all' && checks.length
      ? { start: uptimeAt(checks[0]), end: uptimeAt(checks[checks.length - 1]) + 1000 }
      : window;

    var percent = uptimePercent(availability);
    var facts = [];
    if (availability.checks) facts.push(num(availability.checks) + ' ' + t('uptime.checks'));
    if (availability.averageLatencyMs !== null && availability.averageLatencyMs !== undefined) {
      facts.push(t('uptime.average') + ' ' + latency(availability.averageLatencyMs));
    }
    if (availability.unknown) facts.push(num(availability.unknown) + ' ' + t('uptime.offline'));

    holder.appendChild(el('div', { class: 'uptime-shape-head' }, [
      el('p', { class: 'uptime-shape-value', text: percent }),
      el('p', { class: 'uptime-shape-label', text: t('uptime.availability') })
    ]));
    holder.appendChild(uptimeBar(checks, barWindow));
    // **The caption** — the window and the percentage (the bar says what it
    // holds; the caption says how much of it).
    holder.appendChild(el('p', { class: 'uptime-bar-caption' }, [
      el('span', { text: uptimeWindowLabel(barWindow) }),
      el('span', { text: ' · ' }),
      el('span', { class: 'uptime-bar-caption-percent', text: percent })
    ]));
    if (facts.length) {
      holder.appendChild(el('p', { class: 'uptime-facts', text: facts.join(' · ') }));
    }
  }

  function paintUptimeViews() {
    var holder = document.getElementById('sumimi-uptime-views');
    if (!holder) return;
    clear(holder);
    var counter = document.getElementById('sumimi-uptime-view-count');
    if (counter) {
      counter.textContent = t('uptime.monitors');
    }
    // **The way to add one** — a button at the top of the list (Kuma's).
    holder.appendChild(uptimeAddHolder());
    // **The filters** — the state, and the tag (Kuma has them above the
    // list), and the search.
    holder.appendChild(uptimeSearch());
    holder.appendChild(uptimeFilters());
    // **The list** — one line per monitor.
    uptimeTree().forEach(function (entry) {
      if (!uptimeMatchesSearch(entry.target)) return;
      holder.appendChild(uptimeViewLine(entry));
    });
  }

  function uptimeOpenTarget(id) {
    state.uptimeTargetId = id;
    window.history.pushState(null, '', '/uptime/' + encodeURIComponent(id));
    renderUptime();
  }

  function uptimeGo(viewId) {
    if ((state.uptimeView || '*') === viewId) return;
    uptimeSaveViewState();
    state.uptimeView = viewId;
    uptimeLoadViewState();
    writeHashState();
    paintUptime();
  }

  function uptimeGroupOptions() {
    var groups = (state.uptimeTargets || []).filter(function (target) {
      return target.monitorType === 'group';
    });
    var out = [el('option', { value: '', text: t('uptime.noGroup') })];
    groups.forEach(function (group) {
      out.push(el('option', { value: group.id, text: group.name || group.id }));
    });
    return out;
  }

  /**
   * **The monitors as a tree** — the roots, and the groups folded under
   * their parents (Kuma's shape: one line per monitor, the children under
   * the group).
   */
  function uptimeTree() {
    var targets = uptimeTargets();
    var childrenOf = {};
    var roots = [];
    targets.forEach(function (target) {
      var parent = target.parentId || '';
      if (target.id === 'ungrouped') return;
      if (parent && targets.some(function (other) { return other.id === parent; })) {
        (childrenOf[parent] = childrenOf[parent] || []).push(target);
      } else {
        roots.push(target);
      }
    });
    var out = [];
    var walk = function (target, depth) {
      var children = childrenOf[target.id] || [];
      var collapsed = !!state.uptimeCollapsed[target.id];
      out.push({ target: target, depth: depth, collapsed: collapsed, children: children.length });
      if (collapsed) return;
      children.forEach(function (child) { walk(child, depth + 1); });
    };
    roots.forEach(function (target) { walk(target, 0); });
    return out;
  }

  /**
   * **One line of the list** — the percentage first, then the fold, then the
   * name, the tags, and a strip of the last day (Kuma's row).
   */
  function uptimeViewLine(entry) {
    var target = entry.target;
    var kind = uptimeKind(target);
    var availability = target.availability || {};
    var fold = entry.children
      ? el('button', {
        type: 'button',
        class: 'uptime-fold' + (entry.collapsed ? ' is-folded' : ''),
        title: entry.collapsed ? t('uptime.unfold') : t('uptime.fold'),
        onclick: function () {
          state.uptimeCollapsed[target.id] = !state.uptimeCollapsed[target.id];
          paintUptimeViews();
        }
      }, [entry.collapsed ? '▸' : '▾'])
      : null;
    var tags = uptimeTags(target).map(function (tag) {
      return el('span', { class: 'uptime-view-tag', text: tag });
    });
    return el('div', {
      class: 'uptime-view' + (entry.depth ? ' is-nested' : ''),
      style: entry.depth ? 'margin-left:' + (entry.depth * 16) + 'px' : ''
    }, [
      el('span', { class: 'uptime-view-pill is-' + kind, text: uptimePercent(availability) }),
      fold,
      el('a', {
        class: 'uptime-view-name',
        href: '/uptime/' + encodeURIComponent(target.id),
        title: target.url || '',
        text: target.id === 'ungrouped' ? t('uptime.ungrouped') : (target.name || target.url || target.id)
      }),
      el('span', { class: 'uptime-view-tags' }, tags),
      uptimeStrip(target)
    ]);
  }

  /**
   * **The strip of the last day** — one cell per hour, coloured by the state
   * (Kuma's heartbeat bar, small).
   */
  function uptimeStrip(target) {
    var now = Date.now();
    var buckets = uptimeBuckets(target.checks || [], {
      start: now - 24 * 3600000,
      end: now
    });
    var cells = buckets.slice(-24).map(function (bucket) {
      return el('span', { class: 'uptime-strip-cell is-' + bucket.state });
    });
    return el('span', { class: 'uptime-strip' }, cells);
  }

  function uptimeViewMembers(viewId) {
    var targets = uptimeTargets();
    if (!viewId || viewId === '*') {
      // **The global holds the groups** — the summaries, and the ungrouped
      // (the targets that are in no group are a group of their own).
      return targets.filter(function (target) { return (target.children || []).length; });
    }
    if (viewId === 'ungrouped') {
      // **The ungrouped is not one of its own members.**
      return targets.filter(function (target) {
        return !target.parentId && target.id !== 'ungrouped';
      });
    }
    return targets.filter(function (target) { return target.parentId === viewId; });
  }

  function uptimeSaveViewState() {
    state.uptimeViewStates[state.uptimeView || '*'] = {
      filter: state.uptimeFilter || 'all',
      tag: state.uptimeTag || ''
    };
  }

  function uptimeLoadViewState() {
    var saved = state.uptimeViewStates[state.uptimeView || '*'] || {};
    state.uptimeFilter = saved.filter || 'all';
    state.uptimeTag = saved.tag || '';
  }

  function uptimeBar(checks, window) {
    var buckets = uptimeBuckets(checks, window);
    var many = buckets.length > 90;
    var cells = buckets.map(function (bucket, index) {
      var cell = el('span', {
        class: 'uptime-bar-cell is-' + bucket.state,
        title: momentLabel(new Date(bucket.start).toISOString().slice(0, 19)) +
          ' — ' + bucket.up + '/' + bucket.count + ' ' + t('uptime.up')
      });
      cell.setAttribute('data-uptime-cell', String(index));
      return cell;
    });

    // **The label says what the bar holds** ⇒ ⇒ (the checks in it ⇒ ⇒ — and
    // how many of them answered ⇒ ⇒) ⇒ ⇒.
    var counted = buckets.reduce(function (sum, bucket) { return sum + bucket.count; }, 0);
    var answered = buckets.reduce(function (sum, bucket) { return sum + bucket.up; }, 0);
    var label = 'Heartbeat history: ' + counted + ' ' + t('uptime.checks') + ', ' +
      answered + ' ' + t('uptime.up');

    var bar = el('div', {
      class: 'uptime-bar' + (many ? ' is-small' : ''),
      tabindex: '0',
      role: 'img',
      'aria-label': label,
      onkeydown: function (event) {
        // **The cursor moves along the bar** ⇒ ⇒ (the arrows ⇒ ⇒ — Home and
        // End ⇒ ⇒ — and Escape lets go of it ⇒ ⇒) ⇒ ⇒.
        var at = cells.indexOf(bar.querySelector('.is-cursor'));
        if (event.key === 'ArrowRight') at = at < 0 ? 0 : Math.min(at + 1, cells.length - 1);
        else if (event.key === 'ArrowLeft') at = at < 0 ? cells.length - 1 : Math.max(at - 1, 0);
        else if (event.key === 'Home') at = 0;
        else if (event.key === 'End') at = cells.length - 1;
        else if (event.key === 'Escape') at = -1;
        else return;
        event.preventDefault();
        cells.forEach(function (cell) { cell.classList.remove('is-cursor'); });
        if (at < 0) return;
        var cell = cells[at];
        if (!cell) return;
        cell.classList.add('is-cursor');
        cell.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      }
    }, cells);

    return bar;
  }

  function uptimeWindowLabel(window) {
    var days = Math.round((window.end - window.start) / 86400000);
    if (days >= 1) return days + ' ' + t('uptime.days');
    var hours = Math.round((window.end - window.start) / 3600000);
    if (hours >= 1) return hours + ' ' + t('uptime.hours');
    return Math.max(1, Math.round((window.end - window.start) / 60000)) + ' ' + t('uptime.minutes');
  }

  function uptimeRow(target) {
    var checks = (target.checks || []).slice().sort(function (a, b) {
      return (uptimeAt(a) || 0) - (uptimeAt(b) || 0);
    });
    var last = checks.length ? checks[checks.length - 1] : null;

    // **The state is the server's** ⇒ ⇒ (the worst of its addresses ⇒ ⇒ —
    // and it says which ones are down ⇒ ⇒) ⇒ ⇒.
    //
    // **A check that is not recent enough does not speak for now** ⇒ ⇒ (the
    // tolerance is two intervals ⇒ ⇒ — Kuma's rule ⇒ ⇒) ⇒ ⇒: a server we
    // stopped looking at is not a server that is up ⇒ ⇒ ⇒.
    var server = target.state || {};
    var kind = server.state || 'none';
    if (kind !== 'none' && server.current === false) kind = 'unknown';

    // **The addresses that are down** ⇒ ⇒ (the ones we know about ⇒ ⇒) ⇒ ⇒.
    var addresses = (server.down || []).concat(server.unknown || []);
    var stateText = kind === 'up'
      ? (last && last.httpCode ? t('uptime.up') + ' · ' + last.httpCode + ' · ' + latency(last.latencyMs) : t('uptime.up'))
      : kind === 'down'
      ? t('uptime.down') + (addresses.length ? ' · ' + addresses.join(' · ') : '')
      : kind === 'unknown'
      ? t('uptime.unknown') + (addresses.length ? ' · ' + addresses.join(' · ') : '')
      : t('uptime.none');

    var availability = target.availability || {};
    var window = rangeWindow();
    var barWindow = state.range === 'all' && checks.length
      ? { start: uptimeAt(checks[0]), end: uptimeAt(checks[checks.length - 1]) + 1000 }
      : window;

    var facts = [];
    if (availability.checks) facts.push(num(availability.checks) + ' ' + t('uptime.checks'));
    if (availability.averageLatencyMs !== null && availability.averageLatencyMs !== undefined) {
      facts.push(t('uptime.average') + ' ' + latency(availability.averageLatencyMs));
    }
    if (availability.unknown) facts.push(num(availability.unknown) + ' ' + t('uptime.offline'));

    // **The name is the way into it** — the monitor's own page: its settings,
    // its addresses, its recent heartbeats (Kuma's shape).
    var children = target.children || [];
    var title = el('button', {
      type: 'button',
      class: 'uptime-row-link',
      title: children.length ? t('uptime.intoGroup') : t('uptime.settings'),
      onclick: function () { uptimeOpenTarget(target.id); }
    }, [target.name || target.url]);

    return el('section', {
      class: 'uptime-row',
      'data-target': target.id
    }, [
      el('div', { class: 'uptime-row-head' }, [
        el('div', { class: 'uptime-row-name' }, [
          // **The name, and the address beside it** ⇒ ⇒ (the address is
          // what is being watched ⇒ ⇒ — but it is a line of small text ⇒ ⇒,
          // not a second title ⇒ ⇒) ⇒ ⇒.
          title,
          el('p', { class: 'uptime-row-url', text: target.url }),
          // **The badges** — the kind, the rhythm, the tags ⇒ ⇒.
          el('div', { class: 'uptime-row-badges' }, uptimeBadges(target))
        ]),
        el('div', { class: 'uptime-row-state' }, [
          el('p', { class: 'uptime-state is-' + kind }, [
            el('span', { class: 'uptime-state-dot' }),
            el('span', { text: stateText })
          ]),
          el('p', { class: 'uptime-percent' }, [
            el('span', { class: 'uptime-percent-value', text: uptimePercent(availability) }),
            el('span', { class: 'uptime-percent-label', text: t('uptime.availability') })
          ])
        ])
      ]),
      uptimeBar(checks, barWindow),
      // **The caption** ⇒ ⇒ (the window the bar covers ⇒ ⇒ — and the
      // percentage over it ⇒ ⇒) ⇒ ⇒.
      el('p', { class: 'uptime-bar-caption' }, [
        el('span', { text: uptimeWindowLabel(barWindow) }),
        el('span', { text: ' · ' }),
        el('span', {
          class: 'uptime-bar-caption-percent',
          text: uptimePercent(availability)
        })
      ]),
      facts.length ? el('p', { class: 'uptime-facts', text: facts.join(' · ') }) : null,
      // **The events** — a run of down, and the up that ended it. They are
      // derived from the checks, not stored.
      uptimeIncidents(target),
      el('div', { class: 'uptime-row-tools' }, [
        // **Where it sits in the tree** — the group it is under.
        el('select', {
          class: 'select select-sm',
          title: t('uptime.inGroup'),
          'aria-label': t('uptime.inGroup'),
          onchange: function () {
            uptimeChange(target, { parentId: this.value });
          }
        }, uptimeGroupOptions().map(function (option) {
          option.value = target.parentId === option.value ? option.value : option.value;
          option.selected = target.parentId === option.value;
          return option;
        })),
        // **The pause** — the monitor is not asked. It is not a failure and
        // not a deletion: the history stays.
        el('button', {
          type: 'button',
          class: 'btn btn-sm' + (target.paused ? ' is-on' : ''),
          title: target.paused ? t('uptime.resume') : t('uptime.pause'),
          onclick: function () {
            uptimeChange(target, { paused: !target.paused });
          }
        }, [target.paused ? t('uptime.resume') : t('uptime.pause')]),
        // **The window** — an hour in which it is not judged.
        el('button', {
          type: 'button',
          class: 'btn btn-sm' + (uptimeInWindow(target) ? ' is-on' : ''),
          title: uptimeInWindow(target) ? t('uptime.maintenanceClear') : t('uptime.maintenanceOne'),
          onclick: function () {
            uptimeChange(target, { maintenanceHours: uptimeInWindow(target) ? 0 : 1 });
          }
        }, [uptimeInWindow(target) ? t('uptime.maintenanceClear') : t('uptime.maintenanceOne')]),
        el('button', {
          type: 'button',
          class: 'btn btn-sm',
          title: t('uptime.checkNow'),
          onclick: function () {
            request('/api/uptime/targets/' + target.id + '/check', { method: 'POST' })
              .then(function () { loadUptime(); })
              .catch(function () {});
          }
        }, [t('uptime.checkNow')]),
        // **Deleting it asks first** — a target is not a button, and its
        // history is data the page will not show any more once it is gone.
        // The everyday action is the pause, one button away.
        el('button', {
          type: 'button',
          class: 'btn btn-sm',
          title: t('uptime.remove'),
          onclick: function () { askToStop(target); }
        }, [t('uptime.remove')])
      ])
    ]);
  }

  function uptimeQuery() {
    if (state.range === 'all') return '?limit=10000';
    var window = rangeWindow();
    return '?startAt=' + window.start + '&endAt=' + window.end + '&limit=10000';
  }

  function uptimeAt(check) {
    var raw = String((check && check.at) || '');
    var at = Date.parse(/[zZ]|[+-]\d{2}:?\d{2}$/.test(raw) ? raw : raw + 'Z');
    return isNaN(at) ? null : at;
  }

  function uptimeBuckets(checks, window) {
    var kind = granularityFor(window);
    var buckets = {};
    var order = [];
    (checks || []).forEach(function (check) {
      var at = uptimeAt(check);
      if (at === null) return;
      var start = bucketStart(at, kind);
      var bucket = buckets[start];
      if (!bucket) {
        bucket = buckets[start] = { start: start, count: 0, up: 0, down: 0, unknown: 0 };
        order.push(bucket);
      }
      // **A pending row is not a verdict** — it is a try of a round that has
      // not answered yet, so it says nothing about the day.
      if (check.status === 2) return;
      bucket.count += 1;
      // **A row we could not read** — our network was down, or we have no
      // probe for that kind of monitor — is not the site being down.
      if (check.networkOk === false || check.status === 4) bucket.unknown += 1;
      else if (check.status === 1) bucket.up += 1;
      else bucket.down += 1;
    });
    order.sort(function (a, b) { return a.start - b.start; });

    // **The bar is whole** ⇒ ⇒ ⇒ (a bucket with no checks in it is a bucket
    // nobody can say anything about ⇒ ⇒ ⇒ — and a hole in the bar reads as
    // a hole in the data ⇒ ⇒ ⇒) ⇒ ⇒ ⇒. **The bar is the window** ⇒ ⇒ ⇒ (the
    // reader asked for that window ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    var filled = [];
    var from = bucketStart(window.start, kind);
    var to = bucketStart(window.end - 1, kind);
    for (var at = from; at <= to; at = nextBucket(at, kind)) {
      var bucket = buckets[at];
      filled.push(bucket || { start: at, count: 0, up: 0, down: 0, unknown: 0 });
    }

    return filled.map(function (bucket) {
      bucket.state = bucket.count === 0 || bucket.unknown === bucket.count
        ? 'unknown'
        : (bucket.down ? 'down' : 'up');
      return bucket;
    });
  }
  globalThis.SumimiUptime = { mount: mount };

  // **The pure part, for the tests** — the same the app hands out: the file
  // the browser runs is the file the test reads.
  globalThis.SUMIMI_UPTIME_CORE = {
    uptimeBuckets: uptimeBuckets
  };
})(typeof window === 'undefined' ? globalThis : window);
