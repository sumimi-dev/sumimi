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
      renderUptimeMaintenance: renderUptimeMaintenance,
      paintUptime: paintUptime,
      renderUptime: renderUptime,
      uptimeBuckets: uptimeBuckets,
      // **The button in the bar on the left** — the app puts it there, and
      // the form it opens is in the wide column.
      sideAdd: uptimeSideAdd,
      // **The address** — the uptime's own keys, read and written through its
      // file (the filters, the search, the fold, the path).
      hashKeys: uptimeHashKeys,
      readHash: uptimeReadHash,
      readPath: uptimeReadPath
    });
  }

  function openUptime() {
    state.view = 'uptime';
    state.openSiteId = null;
    writeHashState();
    syncTitle();
    renderUptime();
    loadUptime();
    // **A monitor's own page** — its data is not in the list.
    if (state.uptimeTargetId) loadUptimeTarget(state.uptimeTargetId);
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

    var target = state.uptimeTargetId ? uptimeTargetById(state.uptimeTargetId) : null;
    if (target) {
      // **The monitor's own page** — its settings, its addresses, its recent
      // checks, and what can be done to it (Kuma's monitor page).
      inner.appendChild(el('div', { class: 'uptime-target-holder', id: 'sumimi-uptime-target' }));
    } else {
      // **The shape of the whole** — one number, the bar under it, and the
      // counts that say what it is made of.
      inner.appendChild(el('section', { class: 'uptime-summary', id: 'sumimi-uptime-summary' }));
      // **The way to add one** — the form sits in the wide column, not in
      // the narrow bar on the left.
      inner.appendChild(el('section', { class: 'uptime-add-holder', id: 'sumimi-uptime-add' }));
      // **The changes** — across everything (Kuma's table).
      inner.appendChild(el('section', { class: 'uptime-events', id: 'sumimi-uptime-events' }));
    }

    paintUptime();
    if (target) paintUptimeTarget();
    loadUptimeEvents();
  }

  /**
   * **The maintenance windows** — the list, and the form to make one.
   *
   * **The six strategies** (Kuma's) ⇒ ⇒ — and the fields of the form are
   * the ones the chosen strategy needs ⇒ ⇒.
   */
  function renderUptimeMaintenance() {
    var wallRoot = kit.getWallRoot();
    if (!wallRoot) return;
    clear(wallRoot);
    wallRoot.className = 'wall is-uptime';

    var body = el('div', { class: 'page-body' });
    wallRoot.appendChild(body);
    var inner = el('div', { class: 'page-body-inner' });
    body.appendChild(inner);

    // **The name of the page is in the bar at the top** — so the page
    // itself says what it is for, and not what it is called.
    inner.appendChild(el('p', { class: 'uptime-summary-sub', text: t('uptime.maintenanceSubtitle') }));

    var col = el('section', { class: 'uptime-col' });
    col.appendChild(el('div', { class: 'uptime-add-holder', id: 'sumimi-uptime-window' }));
    col.appendChild(el('div', { class: 'uptime-list', id: 'sumimi-uptime-windows' }));
    inner.appendChild(col);

    loadUptimeMaintenance();
    // **The bar on the left is the same here** — the monitors are the same
    // monitors, and a reader on the windows' page may want to go back to
    // one of them.
    loadUptime();
  }

  /** **The windows** — the server's. */
  function loadUptimeMaintenance() {
    return request('/api/uptime/maintenance').then(function (answer) {
      state.uptimeWindows = (answer && answer.windows) || [];
      state.uptimeStrategies = (answer && answer.strategies) || [];
      paintUptimeMaintenance();
    }).catch(function () {
      state.uptimeWindows = [];
      paintUptimeMaintenance();
    });
  }

  /** **The windows on the screen** — the list, and the form. */
  function paintUptimeMaintenance() {
    paintUptimeWindowForm();
    var holder = document.getElementById('sumimi-uptime-windows');
    if (!holder) return;
    clear(holder);
    var windows = state.uptimeWindows || [];
    if (!windows.length) {
      holder.appendChild(el('div', { class: 'empty' }, [
        el('p', { class: 'empty-title', text: t('uptime.noWindows') }),
        el('p', { class: 'empty-hint', text: t('uptime.noWindowsHint') })
      ]));
      return;
    }
    windows.forEach(function (window) {
      var targets = (window.targets || []).length;
      holder.appendChild(el('div', { class: 'uptime-window' }, [
        el('div', { class: 'uptime-window-head' }, [
          el('span', { class: 'uptime-window-title', text: window.title }),
          el('span', { class: 'uptime-window-strategy', text: window.strategy }),
          window.active ? null : el('span', { class: 'uptime-window-off', text: t('uptime.windowOff') })
        ]),
        el('p', { class: 'uptime-window-facts', text: num(targets) + ' ' + t('uptime.targetsCovered') }),
        el('div', { class: 'uptime-window-tools' }, [
          el('button', {
            type: 'button',
            class: 'btn btn-sm',
            text: window.active ? t('uptime.windowPause') : t('uptime.windowResume'),
            onclick: function () {
              window.active = !window.active;
              request('/api/uptime/maintenance', {
                method: 'POST',
                body: window
              }).then(function () { loadUptimeMaintenance(); }).catch(function () {});
            }
          }),
          el('button', {
            type: 'button',
            class: 'btn btn-sm',
            text: t('uptime.remove'),
            onclick: function () {
              request('/api/uptime/maintenance/' + encodeURIComponent(window.id), { method: 'DELETE' })
                .then(function () { loadUptimeMaintenance(); })
                .catch(function () {});
            }
          })
        ])
      ]));
    });
  }

  /**
   * **The form to make a window** — the fields the chosen strategy needs.
   */
  function paintUptimeWindowForm() {
    var holder = document.getElementById('sumimi-uptime-window');
    if (!holder) return;
    clear(holder);
    var strategies = state.uptimeStrategies || [];
    if (!strategies.length) return;
    var chosen = state.uptimeWindowStrategy || strategies[0];

    var field = function (label, input) {
      return el('label', { class: 'uptime-field' }, [el('span', { class: 'uptime-field-label', text: label }), input]);
    };
    var input = function (key, value, type) {
      return el('input', {
        type: type || 'text',
        class: 'field-input',
        value: value === undefined || value === null ? '' : String(value),
        'data-key': key,
        autocomplete: 'off'
      });
    };
    var title = input('title', '');
    var strategy = el('select', {
      class: 'field-input',
      'data-key': 'strategy',
      // **The fields are the ones the strategy needs** — so the form is
      // drawn again when the strategy changes.
      onchange: function (event) {
        state.uptimeWindowStrategy = event.target.value;
        paintUptimeWindowForm();
      }
    }, strategies.map(function (one) {
      return el('option', { value: one, text: one, selected: one === chosen });
    }));
    var start = input('startDate', '');
    var end = input('endDate', '');
    var startTime = input('startTime', '');
    var endTime = input('endTime', '');
    var interval = input('intervalDay', 1, 'number');
    var cron = input('cron', '');
    var duration = input('duration', 60, 'number');
    var weekdays = input('weekdays', '');
    var days = input('daysOfMonth', '');
    var targets = el('select', { class: 'field-input', 'data-key': 'targets', multiple: true },
      uptimeTargets().map(function (target) {
        return el('option', { value: target.id, text: target.name || target.id });
      }));

    var fields = [
      field(t('uptime.fieldTitle'), title),
      field(t('uptime.fieldStrategy'), strategy)
    ];
    if (chosen === 'single') {
      fields.push(field(t('uptime.fieldStartDate'), start));
      fields.push(field(t('uptime.fieldEndDate'), end));
    }
    if (chosen === 'manual') {
      fields.push(field(t('uptime.fieldWindowManual'), el('span', { class: 'uptime-hint', text: t('uptime.manualHint') })));
    }
    if (chosen === 'cron') {
      fields.push(field(t('uptime.fieldCron'), cron));
      fields.push(field(t('uptime.fieldDuration'), duration));
    }
    if (chosen === 'recurring-interval') {
      fields.push(field(t('uptime.fieldStartDate'), start));
      fields.push(field(t('uptime.fieldInterval'), interval));
      fields.push(field(t('uptime.fieldStartTime'), startTime));
      fields.push(field(t('uptime.fieldEndTime'), endTime));
    }
    if (chosen === 'recurring-weekday') {
      fields.push(field(t('uptime.fieldWeekdays'), weekdays));
      fields.push(field(t('uptime.fieldStartTime'), startTime));
      fields.push(field(t('uptime.fieldEndTime'), endTime));
    }
    if (chosen === 'recurring-day-of-month') {
      fields.push(field(t('uptime.fieldDaysOfMonth'), days));
      fields.push(field(t('uptime.fieldStartTime'), startTime));
      fields.push(field(t('uptime.fieldEndTime'), endTime));
    }
    fields.push(field(t('uptime.fieldTargets'), targets));

    holder.appendChild(el('div', { class: 'uptime-add-card' }, [
      el('div', { class: 'uptime-add-head' }, [
        el('h3', { class: 'card-title', text: t('uptime.addWindow') })
      ]),
      el('form', {
        class: 'uptime-settings',
        onsubmit: function (event) {
        event.preventDefault();
        var chosenTargets = Array.from(targets.selectedOptions || []).map(function (option) { return option.value; });
        var body = {
          title: title.value.trim(),
          strategy: strategy.value,
          active: true,
          startDate: start.value.trim() || undefined,
          endDate: end.value.trim() || undefined,
          startTime: startTime.value.trim(),
          endTime: endTime.value.trim(),
          intervalDay: Number(interval.value || 1),
          cron: cron.value.trim(),
          duration: Number(duration.value || 0),
          weekdays: weekdays.value.split(',').map(function (day) { return day.trim(); }).filter(function (day) { return !!day; }),
          daysOfMonth: days.value.split(',').map(function (day) { return Number(day.trim()); }).filter(function (day) { return !!day; }),
          targets: chosenTargets
        };
        request('/api/uptime/maintenance', { method: 'POST', body: body })
          .then(function () { loadUptimeMaintenance(); })
          .catch(function (error) { sayError(error); });
        }
      }, [
        el('div', { class: 'uptime-settings-grid' }, fields),
        el('button', { type: 'submit', class: 'btn btn-primary', text: t('uptime.addWindow') })
      ])
    ]));
  }

  /**
   * **The events** — the changes, across every target.
   *
   * **Kuma's table**: the name, the state, the moment, and what happened.
   */
  function loadUptimeEvents() {
    var window = rangeWindow();
    var limit = state.uptimeEventsLimit || 25;
    return request('/api/uptime/events?startAt=' + window.start + '&endAt=' + window.end + '&limit=' + limit)
      .then(function (answer) {
        state.uptimeEvents = (answer && answer.events) || [];
        paintUptimeEvents();
      })
      .catch(function () {
        state.uptimeEvents = [];
        paintUptimeEvents();
      });
  }

  /**
   * **The table of the changes.**
   *
   * **The columns have their widths** — the name is short, the message is
   * long, and a table that gives them the same width reads badly.
   */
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
    holder.appendChild(el('h3', { class: 'card-title', text: t('uptime.eventsTitle') }));
    if (!rows.length) {
      holder.appendChild(el('p', { class: 'empty-hint', text: t('uptime.noEvents') }));
      return;
    }
    holder.appendChild(el('table', { class: 'uptime-events-table' }, [
      el('thead', {}, [el('tr', {}, [
        el('th', { text: t('uptime.name') }),
        el('th', { text: t('uptime.state') }),
        el('th', { text: t('uptime.when') }),
        el('th', { text: t('uptime.message') })
      ])]),
      el('tbody', {}, rows)
    ]));
    // **There may be more** — the server stops at the limit, so a full page
    // means there is another page behind it.
    if (events.length >= (state.uptimeEventsLimit || 25)) {
      holder.appendChild(el('button', {
        type: 'button',
        class: 'btn btn-ghost uptime-events-more',
        text: t('uptime.showMore'),
        onclick: function () {
          state.uptimeEventsLimit = (state.uptimeEventsLimit || 25) + 25;
          loadUptimeEvents();
        }
      }));
    }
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
    var area = function (key, value, placeholder) {
      return el('textarea', {
        class: 'field-input',
        'data-key': key,
        placeholder: placeholder || '',
        autocomplete: 'off'
      }, [value === undefined || value === null ? '' : String(value)]);
    };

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
    // **The state of the two switches** — they were set on the maker of the
    // box, not on the box, so they always looked off.
    if (rules.invertKeyword) invert.checked = true;
    if (rules.upsideDown) upside.checked = true;

    // **The kind's own knobs** — the method it uses, the body it sends, the
    // certificate it ignores (Kuma's, one per kind).
    var settings = uptimeSettingsOf(target);
    var method = el('select', { class: 'field-input', 'data-key': 'settingsMethod' }, ['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE'].map(function (one) {
      return el('option', { value: one, text: one, selected: one === (settings.method || 'GET').toUpperCase() });
    }));
    var body = area('settingsBody', settings.body, '');
    var headers = area('settingsHeaders', settings.headers, '');
    var redirects = input('settingsMaxRedirects', settings.maxRedirects, 'number');
    var ignoreTls = check('settingsIgnoreTls');
    if (settings.ignoreTls) ignoreTls.checked = true;
    var dnsType = el('select', { class: 'field-input', 'data-key': 'settingsDnsType' }, ['A', 'AAAA', 'CNAME', 'MX', 'NS', 'TXT', 'SRV'].map(function (one) {
      return el('option', { value: one, text: one, selected: one === (settings.dnsType || 'A') });
    }));
    var dnsServer = input('settingsDnsServer', settings.dnsServer);
    var description = area('description', target.description, '');

    // **The groups** — a knob of the "what is watched" is not a knob of the
    // "what counts as up", and a wall of seventeen boxes says nothing about
    // which is which.
    var group = function (title, fields) {
      return el('section', { class: 'uptime-settings-group' }, [
        el('h4', { class: 'uptime-settings-group-title', text: title }),
        el('div', { class: 'uptime-settings-grid' }, fields)
      ]);
    };

    var requestGroup = group(t('uptime.groupRequest'), [
      field(t('uptime.fieldMethod'), method),
      field(t('uptime.fieldMaxRedirects'), redirects),
      field(t('uptime.fieldIgnoreTls'), ignoreTls),
      field(t('uptime.fieldBody'), body),
      field(t('uptime.fieldHeaders'), headers)
    ]);
    var dnsGroup = group(t('uptime.groupResolver'), [
      field(t('uptime.fieldDnsType'), dnsType),
      field(t('uptime.fieldDnsServer'), dnsServer)
    ]);
    // **The knobs of a kind are the knobs of that kind** — a DNS monitor
    // has no body, and a TCP monitor has neither.
    var syncKind = function () {
      var kind = kindSelect.value;
      requestGroup.style.display = kind === 'http' || kind === 'https' ? '' : 'none';
      dnsGroup.style.display = kind === 'dns' ? '' : 'none';
    };
    kindSelect.addEventListener('change', syncKind);
    syncKind();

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
          description: description.value.trim(),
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
          },
          // **The kind's own knobs** — the server keeps them as they are
          // given, and the empty ones are gone.
          settings: {
            method: method.value.trim() || undefined,
            body: body.value.trim() || undefined,
            headers: headers.value.trim() || undefined,
            maxRedirects: redirects.value === '' ? undefined : Number(redirects.value),
            ignoreTls: ignoreTls.checked ? true : undefined,
            dnsType: dnsType.value.trim() || undefined,
            dnsServer: dnsServer.value.trim() || undefined
          }
        };
        request('/api/uptime/targets/' + target.id, { method: 'PATCH', body: payload })
          .then(function () { loadUptime(); })
          .catch(function (error) { sayError(error); });
      }
    }, [
      el('h3', { class: 'card-title', text: t('uptime.settings') }),
      group(t('uptime.groupWatched'), [
        field(t('uptime.fieldName'), name),
        field(t('uptime.fieldKind'), kindSelect),
        field(t('uptime.fieldUrl'), url),
        field(t('uptime.fieldInterval'), interval),
        field(t('uptime.fieldTimeout'), timeout),
        field(t('uptime.fieldRetries'), retries),
        field(t('uptime.fieldRetryInterval'), retryInterval)
      ]),
      group(t('uptime.groupAnswer'), [
        field(t('uptime.fieldCodes'), codes),
        field(t('uptime.fieldKeyword'), keyword),
        field(t('uptime.fieldInvert'), invert),
        field(t('uptime.fieldUpside'), upside),
        field(t('uptime.fieldJsonPath'), jsonPath),
        field(t('uptime.fieldJsonOperator'), jsonOperator),
        field(t('uptime.fieldExpected'), expected)
      ]),
      requestGroup,
      dnsGroup,
      group(t('uptime.groupHome'), [
        field(t('uptime.fieldGroup'), parent),
        field(t('uptime.fieldTags'), tags),
        field(t('uptime.fieldPaused'), paused),
        field(t('uptime.fieldDescription'), description)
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

    var events = (state.uptimeTarget && state.uptimeTarget.incidents) || [];
    return el('div', { class: 'uptime-target' }, [
      el('div', { class: 'uptime-target-head' }, [
        el('h2', { class: 'uptime-target-title', text: target.name || target.url }),
        el('span', { class: 'uptime-state is-' + kind, text: uptimeStateWord(kind === 'none' ? 0 : (kind === 'up' ? 1 : kind === 'unknown' ? 4 : 0)) }),
        el('span', { class: 'uptime-percent-value', text: uptimePercent(availability) }),
        el('button', {
          type: 'button',
          class: 'btn btn-sm',
          text: t('uptime.back'),
          onclick: function () { uptimeOpenTarget(''); }
        })
      ]),
      el('div', { class: 'uptime-target-body' }, [
        // **The row of numbers** — this one, the average of the day, the
        // availability of the day and of the month.
        uptimeStats(),
        // **The chart of the response times.**
        uptimePingChart(checks),
        el('div', { class: 'uptime-target-settings' }, [form]),
        el('div', { class: 'uptime-target-checks' }, [
          el('h3', { class: 'card-title', text: t('uptime.recentChecks') }),
          table
        ])
      ])
    ]);
  }

  /**
   * **Draw the monitor's page** — it is redrawn when its own data arrives.
   */
  function paintUptimeTarget() {
    var holder = document.getElementById('sumimi-uptime-target');
    if (!holder) return;
    clear(holder);
    var target = state.uptimeTargetId ? uptimeTargetById(state.uptimeTargetId) : null;
    if (!target) return;
    holder.appendChild(uptimeTargetPage(target));
  }

  /**
   * **The target's own page's data** — the stats and the addresses.
   */
  function loadUptimeTarget(id) {
    var window = rangeWindow();
    return request('/api/uptime/targets/' + id + '?startAt=' + window.start + '&endAt=' + window.end)
      .then(function (answer) {
        state.uptimeTarget = answer || null;
        paintUptimeTarget();
      })
      .catch(function () {
        state.uptimeTarget = null;
      });
  }

  /**
   * **The row of numbers** — this one, the average of the day, the
   * availability of the day and of the month (Kuma's stats).
   */
  function uptimeStats() {
    var stats = (state.uptimeTarget && state.uptimeTarget.stats) || {};
    var current = stats.current || {};
    var cells = [
      { label: t('uptime.statNow'), value: current.latencyMs === null || current.latencyMs === undefined
        ? '—'
        : latency(current.latencyMs) },
      { label: t('uptime.statAverage'), value: stats.averageLatencyMs === null || stats.averageLatencyMs === undefined
        ? '—'
        : latency(stats.averageLatencyMs) },
      { label: t('uptime.stat24h'), value: typeof stats.uptime24h === 'number'
        ? stats.uptime24h.toFixed(2) + '%'
        : '—' },
      { label: t('uptime.stat30d'), value: typeof stats.uptime30d === 'number'
        ? stats.uptime30d.toFixed(2) + '%'
        : '—' }
    ];
    return el('div', { class: 'uptime-stats' }, cells.map(function (cell) {
      return el('div', { class: 'uptime-stat' }, [
        el('p', { class: 'uptime-stat-value', text: cell.value }),
        el('p', { class: 'uptime-stat-label', text: cell.label })
      ]);
    }));
  }

  /**
   * **The chart of the response times** — one point per check (Kuma's ping
   * chart, open by default).
   */
  function uptimePingChart(checks) {
    var points = checks
      .map(function (check) {
        return { at: uptimeAt(check), ms: check.latencyMs };
      })
      .filter(function (point) {
        return point.at !== null && point.ms !== null && point.ms !== undefined;
      });
    if (points.length < 2) return null;
    var width = 640;
    var height = 120;
    var highest = points.reduce(function (max, point) { return Math.max(max, point.ms); }, 1);
    var step = width / Math.max(1, points.length - 1);
    var line = points.map(function (point, index) {
      var x = (index * step).toFixed(1);
      var y = (height - 6 - (point.ms / highest) * (height - 12)).toFixed(1);
      return x + ',' + y;
    }).join(' ');
    return el('div', { class: 'uptime-chart' }, [
      el('svg', {
        viewBox: '0 0 ' + width + ' ' + height,
        preserveAspectRatio: 'none',
        role: 'img',
        'aria-label': t('uptime.chartLabel')
      }, [
        el('polyline', { points: line, fill: 'none', stroke: 'currentColor', 'stroke-width': '1.5' })
      ])
    ]);
  }

  /** **The kind's own settings of a target**, as the form wants them. */
  function uptimeSettingsOf(target) {
    try {
      return JSON.parse(target.settings || '{}') || {};
    } catch (error) {
      return {};
    }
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

  /**
   * **The counts** — the five states in one line, coloured.
   *
   * **The same five Kuma has** — up · down · maintenance · unknown ·
   * paused. **Not five boxes** — the number above is the headline, and a
   * row of boxes beside it would be five more headlines.
   */
  function uptimeCounts(targets) {
    var counts = { up: 0, down: 0, unknown: 0, none: 0, paused: 0, maintenance: 0 };
    targets.forEach(function (target) {
      var kind = uptimeKind(target);
      counts[kind] = (counts[kind] || 0) + 1;
      if (uptimeIsPaused(target)) counts.paused += 1;
    });
    var parts = [
      { kind: 'up', label: t('uptime.up'), value: counts.up || 0 },
      { kind: 'down', label: t('uptime.down'), value: counts.down || 0 },
      { kind: 'maintenance', label: t('uptime.maintenance'), value: counts.maintenance || 0 },
      { kind: 'unknown', label: t('uptime.unknown'), value: counts.unknown || 0 },
      { kind: 'paused', label: t('uptime.paused'), value: counts.paused || 0 }
    ];
    var holder = document.getElementById('sumimi-uptime-counts');
    if (!holder) return;
    clear(holder);
    parts.forEach(function (part, index) {
      if (index) holder.appendChild(el('span', { class: 'uptime-count-sep', text: '·' }));
      holder.appendChild(el('span', { class: 'uptime-count is-' + part.kind }, [
        el('b', { class: 'uptime-count-value', text: num(part.value) }),
        el('span', { class: 'uptime-count-label', text: part.label })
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

  /** **The word of a state** — the five the headline counts. */
  function uptimeKindWord(kind) {
    if (kind === 'up') return t('uptime.up');
    if (kind === 'down') return t('uptime.down');
    if (kind === 'maintenance') return t('uptime.maintenance');
    if (kind === 'unknown') return t('uptime.unknown');
    return t('uptime.none');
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
        writeHashState();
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
          writeHashState();
          paintUptime();
        }
      });
    });
    var tagPicker = names.length
      ? el('select', {
          class: 'uptime-filter-tag',
          onchange: function (event) {
            state.uptimeTag = event.target.value || '';
            writeHashState();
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
   * **The way to add one** — the button, in the bar on the left (Kuma has
   * it there). **The form it opens sits in the wide column** — a form of
   * five fields does not belong in a column two hundred pixels wide.
   */
  function uptimeSideAdd() {
    return el('button', {
      type: 'button',
      class: 'btn btn-primary uptime-add-button',
      text: t('uptime.add'),
      onclick: function () {
        state.uptimeAddOpen = true;
        paintUptime();
      }
    });
  }

  /** **The form** — in the wide column, under the picture. */
  function paintUptimeAdd() {
    var holder = document.getElementById('sumimi-uptime-add');
    if (!holder) return;
    clear(holder);
    if (!state.uptimeAddOpen) return;
    holder.appendChild(el('div', { class: 'uptime-add-card' }, [
      el('div', { class: 'uptime-add-head' }, [
        el('h3', { class: 'card-title', text: t('uptime.add') }),
        el('button', {
          type: 'button',
          class: 'btn btn-ghost',
          text: t('uptime.cancel'),
          onclick: function () {
            state.uptimeAddOpen = false;
            paintUptime();
          }
        })
      ]),
      uptimeAddForm()
    ]));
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

  /**
   * **The colour of a percentage** — the same rule as the badge: ninety-nine
   * and above is good, ninety-five and above is fair, the rest is bad.
   */
  function uptimePercentKind(value) {
    if (typeof value !== 'number') return 'none';
    if (value >= 99.0) return 'good';
    if (value >= 95.0) return 'fair';
    return 'bad';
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
        // **A monitor's own page** — the page cannot be built before the
        // list is here (the monitor is in the list), so the page is built
        // again now that the list has come.
        if (state.uptimeTargetId) {
          renderUptime();
          loadUptimeTarget(state.uptimeTargetId);
        } else {
          paintUptime();
        }
      })
      .catch(function (error) {
        trace('✗ the uptime: ' + ((error && error.stack) || errorMessage(error)));
        state.uptimeTargets = [];
        paintUptime();
      });
  }

  function paintUptime() {
    // **The four things on the page** — the list (in the bar on the left),
    // the picture, the changes, and the counts.
    paintUptimeViews();
    paintUptimeSummary();
    paintUptimeAdd();
    paintUptimeEvents();
  }

  /**
   * **The level** — the whole thing (the global is the root of the trees).
   */
  function uptimeLevel() {
    return state.uptimeGlobal || null;
  }

  /**
   * **The shape of the whole** — one number, the bar under it, and the
   * counts that say what it is made of.
   *
   * **One number first** — the availability is what the reader came for;
   * the counts are the small print that says why it is what it is. **So the
   * counts are one line, not five boxes** — five boxes would be five
   * headlines, and there is one headline here.
   */
  function paintUptimeSummary() {
    var holder = document.getElementById('sumimi-uptime-summary');
    if (!holder) return;
    clear(holder);
    var level = uptimeLevel();
    if (!level) return;
    var availability = level.availability || {};
    // **The checks of the level** — the global's are every target's together
    // (the page has them already; the server only sends the numbers).
    var checks = [];
    var members = uptimeViewMembers();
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

    holder.appendChild(el('div', { class: 'uptime-summary-top' }, [
      el('p', { class: 'uptime-summary-sub', text: t('uptime.subtitle') }),
      // **The window** — what the bar holds, said before the number is
      // read, so the number is read against the right window.
      el('p', { class: 'uptime-summary-window', text: uptimeWindowLabel(barWindow) })
    ]));
    holder.appendChild(el('div', { class: 'uptime-summary-figure' }, [
      el('p', { class: 'uptime-shape-value is-' + uptimePercentKind(availability.percent), text: percent }),
      el('p', { class: 'uptime-shape-label', text: t('uptime.availability') })
    ]));
    holder.appendChild(el('div', { class: 'uptime-counts', id: 'sumimi-uptime-counts' }));
    holder.appendChild(uptimeBar(checks, barWindow));
    if (facts.length) {
      holder.appendChild(el('p', { class: 'uptime-facts', text: facts.join(' · ') }));
    }
    // **The counts** — painted after the holder is in the page.
    uptimeCounts(uptimeTargets());
  }

  function paintUptimeViews() {
    var holder = document.getElementById('sumimi-uptime-views');
    if (!holder) return;
    clear(holder);
    var counter = document.getElementById('sumimi-uptime-view-count');
    if (counter) {
      counter.textContent = t('uptime.monitors');
    }
    // **The filters** — the state, and the tag (Kuma has them above the
    // list), and the search.
    holder.appendChild(uptimeSearch());
    holder.appendChild(uptimeFilters());
    // **The list** — one line per monitor.
    uptimeTree().forEach(function (entry) {
      // **The filters** — the state, the tag, and the search.
      if (!uptimePasses(entry.target)) return;
      holder.appendChild(uptimeViewLine(entry));
    });
  }

  function uptimeOpenTarget(id) {
    state.uptimeTargetId = id;
    window.history.pushState(null, '', '/uptime/' + encodeURIComponent(id));
    renderUptime();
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
   * **The uptime's own state, in one place.**
   *
   * | what | where |
   * |---|---|
   * | **which page** | the path — `/uptime` or `/uptime/<id>` |
   * | **the filters** (the state, the tag) | the hash — `st=` · `tag=` |
   * | **the search** | the hash — `q=` |
   * | **what is folded** | the hash — `fold=` |
   */
  function uptimeHashKeys() {
    var parts = [];
    if (state.uptimeFilter && state.uptimeFilter !== 'all') {
      parts.push('st=' + encodeURIComponent(state.uptimeFilter));
    }
    if (state.uptimeTag) parts.push('tag=' + encodeURIComponent(state.uptimeTag));
    if (state.uptimeSearch) parts.push('q=' + encodeURIComponent(state.uptimeSearch));
    var folded = Object.keys(state.uptimeCollapsed || {}).filter(function (id) {
      return state.uptimeCollapsed[id];
    });
    if (folded.length) parts.push('fold=' + encodeURIComponent(folded.join(',')));
    return parts;
  }

  /** **Read the uptime's own keys from the address.** */
  function uptimeReadHash(params) {
    state.uptimeFilter = params.st || 'all';
    state.uptimeTag = params.tag || '';
    state.uptimeSearch = params.q || '';
    state.uptimeCollapsed = {};
    (params.fold || '').split(',').forEach(function (id) {
      if (id) state.uptimeCollapsed[id] = true;
    });
  }

  /**
   * **Read the path** — `/uptime/<id>` is that monitor's own page.
   */
  function uptimeReadPath() {
    var match = /\/uptime\/([^/]+)\/?$/.exec(window.location.pathname || '');
    var id = match ? decodeURIComponent(match[1]) : '';
    // **The windows have their own page** — the word is a page, not a
    // monitor.
    state.uptimeTargetId = id === 'maintenance' ? '' : id;
  }

  /**
   * **Open a monitor's own page** — the path changes, the page does not
   * reload (the bar on the left stays, Kuma's way).
   */
  function uptimeOpenTarget(id) {
    state.uptimeTargetId = id || '';
    window.history.pushState(null, '', id ? '/uptime/' + encodeURIComponent(id) : '/uptime');
    renderUptime();
    // **The page's own data** — the stats and the addresses.
    if (state.uptimeTargetId) loadUptimeTarget(state.uptimeTargetId);
  }

  /**
   * **Does the monitor pass the filters?** — the state, the tag, and the
   * search.
   */
  function uptimePasses(target) {
    var kind = state.uptimeFilter || 'all';
    if (kind !== 'all' && uptimeKind(target) !== kind) return false;
    var tag = state.uptimeTag || '';
    if (tag && uptimeTags(target).indexOf(tag) < 0) return false;
    return uptimeMatchesSearch(target);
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
    // **Not `target`** — inside a click handler `target` is the event, not the
    // monitor (and the monitor's id went with it).
    var monitor = entry.target;
    var kind = uptimeKind(monitor);
    var availability = monitor.availability || {};
    var id = monitor.id;
    var fold = entry.children
      ? el('button', {
        type: 'button',
        class: 'uptime-fold' + (entry.collapsed ? ' is-folded' : ''),
        title: entry.collapsed ? t('uptime.unfold') : t('uptime.fold'),
        onclick: function () {
          state.uptimeCollapsed[id] = !state.uptimeCollapsed[id];
          paintUptimeViews();
        }
      }, [entry.collapsed ? '▸' : '▾'])
      : null;
    // **At most two tags** — the row is narrow, and the name matters more.
    var tags = uptimeTags(monitor).slice(0, 2).map(function (tag) {
      return el('span', { class: 'uptime-view-tag', text: tag });
    });
    return el('div', {
      class: 'uptime-view' + (entry.depth ? ' is-nested' : ''),
      style: entry.depth ? 'margin-left:' + (entry.depth * 16) + 'px' : ''
    }, [
      el('span', { class: 'uptime-view-pill is-' + kind, text: uptimePercent(availability) }),
      fold,
      // **The name, and the tags under it** — Kuma's row (the name is what
      // the row is for, the tags are the small print).
      el('div', { class: 'uptime-view-text' }, [
        el('button', {
          type: 'button',
          class: 'uptime-view-name',
          title: monitor.url || '',
          text: monitor.id === 'ungrouped' ? t('uptime.ungrouped') : (monitor.name || monitor.url || monitor.id),
          onclick: function () { uptimeOpenTarget(id); }
        }),
        el('span', { class: 'uptime-view-tags' }, tags)
      ]),
      uptimeStrip(monitor)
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

  function uptimeViewMembers() {
    // **The whole thing** — the global is the root of the trees, and its
    // members are every target there is.
    return uptimeTargets();
  }

  /**
   * **The grain of the uptime bar** — a heartbeat is a beat: a week is a
   * week of hours, and a year is a year of days. **A day is not enough** —
   * an outage inside a day is invisible in it, and an outage is the thing
   * the bar is there to show.
   */
  function uptimeGrain(window) {
    var seconds = (window.end - window.start) / 1000;
    if (seconds <= 10 * 86400) return 'hour';
    if (seconds <= 120 * 86400) return 'day';
    if (seconds <= 730 * 86400) return 'week';
    return 'month';
  }

  function uptimeBar(checks, window) {
    var buckets = uptimeBuckets(checks, window, uptimeGrain(window));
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

  function uptimeBuckets(checks, window, kind) {
    kind = kind || granularityFor(window);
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
