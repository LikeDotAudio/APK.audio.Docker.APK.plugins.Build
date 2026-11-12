// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   the device roster, the DECLARED section and the qualified-query cell.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    /* ── THE DEVICES TAB RENDERS THE ROSTER, not the instrument map.
       A SERVICE IS A SUBSET OF A DEVICE. This tab used to be `devices` — the
       actively probed SCPI/VISA instruments and nothing else — while every
       mDNS, PTP and SAP announcement lived in three other tabs with no relation
       to it. One box announcing `_nmos-node._tcp` and `_ravenna._tcp` was two
       rows in one tab; the same box, had it also answered `*IDN?`, would have
       been a third row in this one, and nothing said they were the same thing.
       The engine folds all four wires onto the address they share
       (state.rs::roster) and this draws that: one row per DEVICE, its services
       listed under it, its `*IDN?` identity filled in when it has one.
       THE PER-WIRE TABS STAY. They are the raw listener views, and they answer
       a different question — "what is on this wire" rather than "what is on
       this bench". */
    function renderDevices() {
      if (!currentData) return;
      const roster = currentData.roster || [];
      const tbody = document.getElementById('devices-table-body');
      const searchTerm = (document.getElementById('device-search').value || '').toLowerCase();

      /* A DEVICE LIVES IN ONE LIST. Anything that answered *IDN? is an
         instrument and is drawn on the VISA tab — with every service it was
         also heard on — so it is not drawn here a second time. This tab is
         what is left: the things on the network that are not instruments. */
      const filtered = roster.filter(d => {
        if (d.identity) return false;
        if (protocolFilter === 'online' && !d.is_online) return false;
        if (searchTerm) {
          const hay = [d.name, d.address, d.mac, d.vendor, d.hostname, ...(d.addresses || []),
                       ...(d.services || []).map(s => `${s.kind} ${s.name} ${s.plugin_token}`)]
            .filter(Boolean).join(' ').toLowerCase();
          return hay.includes(searchTerm);
        }
        return true;
      });

      if (filtered.length === 0) {
        tbody.innerHTML = `
          <tr>
            <td colspan="7">
              <div class="empty-state">
                <div class="empty-state-icon">🔎</div>
                <div>No devices match the current filter or none discovered yet.</div>
              </div>
            </td>
          </tr>`;
        return;
      }

      tbody.innerHTML = filtered.map(d => {
        /* One chip per service, coloured by the wire it was heard on, so the
           mix is readable at a glance: a box that is only on mDNS looks
           different from one that also answers *IDN?. Each chip opens its
           wire's tab; the name opens the device's card. */
        const services = (d.services || []).map(linkWire).join(' ');

        return `
          <tr>
            <td>${statusBadge(d)}</td>
            <td>${linkDevice(d)}${d.hostname && d.hostname !== d.name ? `<div class="device-sub">${escapeHtmlSafe(d.hostname)}</div>` : ''}</td>
            <td>${linkIp(d.address)}${d.address_current === false ? ' <small title="not verified in the last 5 minutes — where it was, not where it is">(last known)</small>' : ''}</td>
            <td>${linkMac(d.mac)}</td>
            <td>${linkVendor(d.vendor)}</td>
            <td>${services || '<small>—</small>'}</td>
            <td><small>${formatRelativeTime(d.last_seen)}</small></td>
          </tr>
        `;
      }).join('');
    }

    /* ── THE INSTRUMENTS, ON THEIR OWN. Drawn from the roster's devices that
       carry an `identity` — i.e. the ones that answered `*IDN?`.
       THE TRANSPORT COLUMN IS READ OFF THE RESOURCE STRING, because that string
       is the one place the three ways of reaching an instrument are already
       distinguished, and re-deriving it from anything else would be a second
       opinion that can disagree:
         `TCPIP0::host::5025::SOCKET`       raw SCPI socket
         `TCPIP0::host::INSTR`              VXI-11, the instrument's own LAN port
         `TCPIP0::gw::gpib7,4::INSTR`       GPIB, on a gateway's bus
       The last of those is the one this bench mostly has, and the one that was
       invisible until the scanner learned to walk a gateway's bus. */
    /* SPEC · STATUS · GUI · TOUCH PANELS. The spec is the model's; status and GUI are THIS
       box, named by protocol + resource (WEB.OsApi instrument_page.py). A model
       that never answered *IDN? has no spec to link, so it gets no links. */
    /* THE TOUCH PANEL for one box: `index.html` edits it, `run.html` runs it
       (EDITORS.TouchPanelBuilder). Same box query as the GUI link, plus the
       serial — the builder finds the box by serial, never by IP alone. */
    function touchPanelUrl(id, res, page) {
      const OSAPI = (currentData.os_url || '').replace('{host}', location.hostname);
      if (!OSAPI || !id.model || id.model === 'Unknown' || !res) return '';
      const q = new URLSearchParams({ protocol: 'visa', resource: res, model: id.model,
                                      family: id.family || '', serial: id.serial || '' });
      return `${OSAPI}/Softapps/EDITORS/EDITORS.TouchPanelBuilder/${page}?${q}`;
    }

    function visaLinks(id, res) {
      /* The OS API's address comes from the engine (`os_url`, its stack's
         APK_OS_URL) — never a port written here. `{host}` in it is this
         page's own host, so one setting serves every browser on the LAN. */
      const OSAPI = (currentData.os_url || '').replace('{host}', location.hostname);
      if (!OSAPI || !id.model || id.model === 'Unknown' || !res) return '<small>—</small>';
      const box = new URLSearchParams({ protocol: 'visa', resource: res,
                                        model: id.model, family: id.family || '' });
      const spec = new URLSearchParams({ model: id.model, family: id.family || '' });
      return `<span class="ext-links"><a href="${OSAPI}/api/instrument/api?${spec}" target="_blank" rel="noopener">Spec</a> · `
           + `<a href="${OSAPI}/api/instrument/status?${box}" target="_blank" rel="noopener">Status</a> · `
           + `<a href="${OSAPI}/api/instrument/gui?${box}" target="_blank" rel="noopener">GUI</a><br>`
           /* The touch panels for this model: the WYSIWYG, only better — the
              Touch Panel Builder (a softapp, so through the same :8080 portal),
              told which box it is for (serial first, never the IP). It starts on
              the panel the device presents on the Instruments tab. */
           + `<a href="${touchPanelUrl(id, res, 'index.html')}" target="_blank" rel="noopener" `
           + `title="Edit the touch panels for this ${escapeHtmlSafe(id.model)} — the WYSIWYG, only better">Touch panel interface library</a></span>`;
    }

    /* ── DECLARED. `currentData.declared` is the engine's view of the Rosetta
       Stone override: each declaration with `live.state` — seen (it answered,
       as that model), mismatch (it answered as ANOTHER — believed; the card
       says how to get back), silent (listed or remembered, not answering:
       declared, never verified), absent (nothing seen there). */
    const DECLARED_STATE = {
      seen:     ['badge-ok',      'Seen · answering',  'It answered *IDN? as the declared model inside the last 5 minutes.'],
      mismatch: ['badge-offline', 'Mismatch',          'It answers *IDN? as another model. The instrument is believed; the declaration is wrong.'],
      silent:   ['badge-dying',   'Declared · silent', 'Listed (or remembered) at this place, and not answering *IDN?. Declared, never verified.'],
      absent:   ['badge-dead',    'Not seen',          'Nothing is seen at this place now.'],
    };
    function problemCardHtml(p) {
      if (!p) return '';
      const fix = (p.fix || []).map(f => `<li>${escapeHtmlSafe(f)}</li>`).join('');
      return `<div class="problem-card"><b>${escapeHtmlSafe(p.title || p.code || 'Problem')}</b>`
           + `${p.code ? ` <code>${escapeHtmlSafe(p.code)}</code>` : ''}`
           + `<div>${escapeHtmlSafe(p.detail || p.cause || '')}</div>${fix ? `<ol>${fix}</ol>` : ''}</div>`;
    }
    function renderDeclared(view) {
      const tbody = document.getElementById('declared-table-body');
      if (!tbody) return;
      const list = (view && view.declarations) || [];
      document.getElementById('declared-count').textContent = list.length;
      const why = document.getElementById('declared-why');
      if (why && view) {
        why.dataset.source = view.source || '';
        why.title = `Read from ${view.source || '?'}${view.writable ? ' — this engine can write it' : ' — the compiled-in copy: read-only here'}`;
      }
      const problems = [view && view.problem, ...list.map(d => d.live && d.live.problem)].filter(Boolean);
      document.getElementById('declared-problem').innerHTML = problems.map(problemCardHtml).join('');
      if (!list.length) {
        tbody.innerHTML = `<tr><td colspan="9" class="empty-state">Nothing is declared. An Unknown on the bus can be declared from its row below.</td></tr>`;
        return;
      }
      tbody.innerHTML = list.map(d => {
        const live = d.live || {};
        const [cls, label, tip] = DECLARED_STATE[live.state] || ['badge-dying', live.state || '?', ''];
        const as = d.model
          ? `<b>${escapeHtmlSafe(d.manufacturer || '')} ${escapeHtmlSafe(d.model)}</b><div class="device-sub">${escapeHtmlSafe(d.type || '')}${live.answered_as && live.answered_as !== d.model ? ` · answers as <b>${escapeHtmlSafe(live.answered_as)}</b>` : ''}</div>`
          : '<small>tag only</small>';
        const confirmed = d.confirmed_by
          ? `✔ ${escapeHtmlSafe(d.confirmed_by)}<div class="device-sub">${escapeHtmlSafe(d.confirmed_at || '')}</div>`
          : `<button class="btn btn-got-it" data-locator="${escapeAttr(d.locator)}" title="You looked and agree: written into declared.json as confirmed_by / confirmed_at">OK, got it</button>`;
        return `<tr data-declared-locator="${escapeAttr(d.locator)}">
            <td><span class="badge ${cls}" title="${escapeAttr(tip)}">${escapeHtmlSafe(label)}</span></td>
            <td>${as}</td>
            <td><code class="copyable" onclick="copyToClipboard('${escapeAttr(d.locator)}')">${escapeHtmlSafe(d.locator)}</code></td>
            <td>${d.tag ? `<code>${escapeHtmlSafe(d.tag)}</code>` : '<small>—</small>'}</td>
            <td>${escapeHtmlSafe(d.declared_by || '?')}<div class="device-sub">${escapeHtmlSafe(d.declared_at || '')}</div></td>
            <td class="declared-confirmed">${confirmed}</td>
            <td><small>${escapeHtmlSafe(d.note || '')}</small></td>
            <td><small>${live.last_proof ? formatRelativeTime(live.last_proof) : 'none — never answered'}</small></td>
            <td><button class="btn btn-declare" data-locator="${escapeAttr(d.locator)}" title="Change this declaration">Edit…</button></td>
          </tr>`;
      }).join('');
    }

    /* ── WHO IS SAYING SO. A declaration carries a person's name; the page
       remembers it in this browser only (a convenience, never the record). */
    function declaredBy(ask) {
      let by = '';
      try { by = localStorage.getItem('apk.declared.by') || ''; } catch (_) {}
      if (!by && ask) {
        by = (window.prompt('Who is saying so? (your name — it is written into declared.json)') || '').trim();
        if (by) { try { localStorage.setItem('apk.declared.by', by); } catch (_) {} }
      }
      return by;
    }
    let DECLARE_MODELS = null;
    async function declarationModels() {
      if (DECLARE_MODELS) return DECLARE_MODELS;
      const r = await fetch(getApiEndpoint('declarations'));
      const v = await r.json();
      DECLARE_MODELS = v.models || [];
      return DECLARE_MODELS;
    }
    async function postDeclaration(sub, params) {
      const q = new URLSearchParams(params);
      const r = await fetch(getApiEndpoint(`declarations${sub}`) + '?' + q.toString(), { method: 'POST' });
      let body = null;
      try { body = await r.json(); } catch (_) {}
      if (!body) body = { ok: false, problem: { code: r.ok ? 'bad_json' : 'http_server_error', title: `The engine answered ${r.status}`, fix: ['Reload the page and try again.'] } };
      return body;
    }
    function writtenHtml(res) {
      return `<div class="written-card"><b>Written</b> to <code>${escapeHtmlSafe(res.file || '')}</code>.`
           + `<div>${escapeHtmlSafe(res.commit || 'Commit it to make it count.')}</div></div>`;
    }
    async function openDeclare(locator) {
      if (isSnapshotMode) { showToast('Live engine not connected (viewing published bench snapshot)'); return; }
      const dlg = document.getElementById('declare-dialog');
      const existing = ((currentData && currentData.declared && currentData.declared.declarations) || [])
        .find(d => d.locator === locator) || {};
      document.getElementById('declare-locator').value = locator;
      document.getElementById('declare-model').value = existing.model || '';
      document.getElementById('declare-tag').value = existing.tag || '';
      document.getElementById('declare-note').value = existing.note || '';
      document.getElementById('declare-by').value = declaredBy(false);
      document.getElementById('declare-result').innerHTML = '';
      document.getElementById('declare-model-hint').textContent = '';
      dlg.showModal();
      try {
        const models = await declarationModels();
        document.getElementById('declare-models').innerHTML = models.map(m =>
          `<option value="${escapeAttr(m.model)}">${escapeHtmlSafe([m.manufacturer, m.type, m.notes].filter(Boolean).join(' · '))}</option>`).join('');
      } catch (err) {
        document.getElementById('declare-result').innerHTML = problemCardHtml({ code: 'fetch_failed',
          title: "Couldn't load the model list", detail: String(err.message || err), fix: ['Reload the page.'] });
      }
    }
    document.addEventListener('input', (ev) => {
      if (ev.target.id !== 'declare-model') return;
      const m = (DECLARE_MODELS || []).find(x => x.model === ev.target.value.trim());
      document.getElementById('declare-model-hint').textContent = m
        ? [m.manufacturer, m.type, m.notes].filter(Boolean).join(' · ')
        : (ev.target.value.trim() ? 'Not a model in knownDevices.json — pick one from the list.' : '');
    });
    document.addEventListener('click', async (ev) => {
      const declare = ev.target.closest('.btn-declare');
      if (declare) { openDeclare(declare.dataset.locator); return; }
      if (ev.target.id === 'declare-cancel') { document.getElementById('declare-dialog').close(); return; }
      const ok = ev.target.closest('.btn-got-it');
      if (!ok) return;
      if (isSnapshotMode) { showToast('Live engine not connected (viewing published bench snapshot)'); return; }
      const by = declaredBy(true);
      if (!by) return;
      ok.disabled = true;
      const res = await postDeclaration('/confirm', { locator: ok.dataset.locator, by });
      if (res.ok) {
        showToast(`Confirmed by ${by} — written to declared.json; commit it to make it count.`);
      } else {
        document.getElementById('declared-problem').innerHTML = problemCardHtml(res.problem);
      }
      setTimeout(fetchStatus, 200);
    });
    document.addEventListener('submit', async (ev) => {
      if (ev.target.id !== 'declare-form') return;
      ev.preventDefault();
      const by = document.getElementById('declare-by').value.trim();
      if (by) { try { localStorage.setItem('apk.declared.by', by); } catch (_) {} }
      const res = await postDeclaration('', {
        locator: document.getElementById('declare-locator').value,
        model: document.getElementById('declare-model').value.trim(),
        tag: document.getElementById('declare-tag').value.trim(),
        note: document.getElementById('declare-note').value.trim(),
        by,
      });
      document.getElementById('declare-result').innerHTML = res.ok ? writtenHtml(res) : problemCardHtml(res.problem);
      if (res.ok) setTimeout(fetchStatus, 200);
    });

    /* ── QUALIFIED VS NOT, per unit. The Nabber (CAPTURE.Recorder) asks every
       library query ALONE, once per unit, and keeps the outcome in nab_known;
       the OS API reads it back per unit (/api/os/captures/qualified →
       per_unit). Qualified = answered alone; not = refused (the instrument
       said no) or unknown (never got through). A unit's key is
       `visa/<Family>/<Model>/Dev<tail>` — the tail is its serial, its tty, or
       its GPIB board+address(-secondary); the row is matched on whichever of
       those it has, never on IP. Read at most every 30 s. */
    let QUALIFIED = null, QUALIFIED_AT = 0, QUALIFIED_BUSY = false;
    function refreshQualified() {
      const OSAPI = (currentData && currentData.os_url || '').replace('{host}', location.hostname);
      if (!OSAPI || QUALIFIED_BUSY || Date.now() - QUALIFIED_AT < 30000) return;
      QUALIFIED_BUSY = true;
      fetch(`${OSAPI}/api/os/captures/qualified`, { cache: 'no-store' })
        .then(r => r.ok ? r.json() : null)
        .then(j => { if (j && j.models) { QUALIFIED = j.models; renderVisa(); } })
        .catch(() => {})
        .finally(() => { QUALIFIED_AT = Date.now(); QUALIFIED_BUSY = false; });
    }
    function unitTails(id, res) {
      const tails = new Set();
      if (id.serial && id.serial !== '0') tails.add(String(id.serial));
      const tty = /^ASRL(.*?)::INSTR$/i.exec(res || '');
      if (tty) tails.add(tty[1].split('/').pop());
      const g = /::(?:g|h)pib(\d*),(\d+)(?:,(\d+))?::INSTR/i.exec(res || '');
      if (g) tails.add(`${g[1]}${g[2]}${g[3] !== undefined ? '-' + g[3] : ''}`);
      return tails;
    }
    function qualifiedCell(id, res) {
      if (!QUALIFIED) return '<small>—</small>';
      const m = QUALIFIED[id.model];
      const tails = unitTails(id, res);
      const key = m && Object.keys(m.per_unit || {}).find(k => {
        const last = k.split('/').pop();
        return tails.has(last.startsWith('Dev') ? last.slice(3) : last);
      });
      if (!key) return '<small title="The Nabber has not asked this unit anything alone yet">not nabbed</small>';
      const u = m.per_unit[key];
      const not = (u.refused || 0) + (u.unknown || 0);
      const asked = (u.qualified || 0) + not;
      const pct = asked ? Math.round(100 * u.qualified / asked) : 0;
      const cls = pct >= 80 ? 'badge-ok' : pct >= 50 ? 'badge-orange' : 'badge-dying';
      const tip = `${key}: ${u.qualified} of ${asked} queries answered alone (qualified); `
                + `${u.refused} refused by the instrument, ${u.unknown} never got through`;
      return `<span class="badge ${cls}" title="${escapeAttr(tip)}">${pct}%</span>`
           + `<div class="device-sub" title="${escapeAttr(tip)}">${u.qualified} ✔ · ${not} ✘</div>`;
    }

