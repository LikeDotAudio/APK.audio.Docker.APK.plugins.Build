// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   escaping, liveness, the plugin cards and the graveyard.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    /* Everything in the roster came off a wire — an mDNS name is whatever the
       device chose to call itself. It is text, not markup. */
    function escapeHtmlSafe(value) {
      return String(value == null ? '' : value)
        .replace(/&/g, '&amp;').replace(/</g, '&lt;')
        .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
    }

    function livenessCell(e) {
      if (e.alive === false) {
        return `<span class="badge badge-dead">DEAD</span>`;
      }
      if (e.dying) {
        return `<span class="badge badge-dying">DYING · ${e.expires_in_secs}s left</span>`;
      }
      return `<span class="badge badge-ok">LIVE · ${e.expires_in_secs}s left</span>`;
    }

    function renderPlugins(plugins) {
      if (!plugins) return;
      const tbody = document.getElementById('plugins-table-body');
      tbody.innerHTML = plugins.map(p => {
        let statusBadge;
        if (p.is_active) {
          statusBadge = `<span class="badge badge-ok"><span class="pulse-dot"></span> RUNNING</span>`;
        } else if (p.grave_secs_remaining) {
          statusBadge = `<span class="badge badge-dead">BURIED · ${p.grave_secs_remaining}s</span>`;
        } else {
          statusBadge = `<span class="badge badge-muted">STOPPED / IDLE</span>`;
        }

        // What Docker itself reports, not what we hoped.
        const st = p.docker_status || 'unknown';
        let dockerBadge;
        if (st === 'running' && p.health !== 'unhealthy') {
          dockerBadge = `<span class="badge badge-ok">${st}</span>`;
        } else if (st === 'absent' || !p.is_active) {
          // Deliberately down — an idle-stopped or never-started plugin is not
          // a fault. Red is reserved for a plugin that ought to be running.
          const label = st === 'exited' ? `${st} (${p.exit_code})` : st;
          dockerBadge = `<span class="badge badge-muted">${label}</span>`;
        } else {
          dockerBadge = `<span class="badge badge-dead">${st}${st === 'exited' ? ` (${p.exit_code})` : ''}</span>`;
        }
        if (p.health && p.health !== 'none') {
          const hc = p.health === 'healthy' ? 'badge-ok' : 'badge-dead';
          dockerBadge += ` <span class="badge ${hc}">${p.health}</span>`;
        }
        if (p.restart_count > 0) {
          dockerBadge += ` <span class="badge badge-orange">${p.restart_count} restarts</span>`;
        }

        const lastSeen = p.last_seen_secs_ago !== null && p.last_seen_secs_ago !== undefined
          ? `${p.last_seen_secs_ago}s ago`
          : 'None yet';

        const uptime = p.uptime_secs !== null && p.uptime_secs !== undefined
          ? formatUptime(p.uptime_secs)
          : '—';

        const deaths = p.deaths > 0
          ? `<span class="badge badge-dead">💀 ${p.deaths}</span><br><small style="color: var(--ink-dim);">${p.last_death_reason || ''}</small>`
          : `<small style="color: var(--ink-dim);">none</small>`;

        // The dashboard's override of the supervisor: a plugin only launches
        // when the wire asks for it, so a person who WANTS it up needs a button.
        // Shown whenever it is not already running — including while buried,
        // because a kick lifts the grave. A running plugin needs no kick.
        /* A plugin compose starts (VISA, PING, NETGEAR, …) is listed so the
           tab shows every plugin, but the engine neither raises nor retires
           it — so it gets no kick, and says who starts it instead. */
        const byCompose = p.raised_by === 'compose';
        const action = p.is_active
          ? `<small style="color: var(--ink-dim);">—</small>`
          : byCompose ? `<small style="color: var(--ink-dim);" title="Started with the stack (audio.apk.raise: compose), not by this engine">up-stack starts it</small>`
          : `<button class="kick-btn" data-service="${escapeAttr(p.service_name)}">👢 Kick Alive</button>`;
        const kickNote = `<div class="kick-note" data-kicknote-for="${escapeAttr(p.service_name)}"></div>`;

        return `
          <tr>
            <td><strong>${p.service_name.toUpperCase()}</strong>${byCompose ? ' <span class="badge badge-muted" title="Raised by compose with the stack; the engine only reports it">compose</span>' : ''}</td>
            <td><code>${p.container_name}</code></td>
            <td>${statusBadge}</td>
            <td>${dockerBadge}</td>
            <td>${lastSeen}</td>
            <td>${uptime}</td>
            <td>${deaths}</td>
            <td>${action}${kickNote}</td>
          </tr>
        `;
      }).join('');
    }

    function renderDeathRow(d) {
      const orphan = d.orphaned_service
        ? `<br><span class="badge badge-dead">executed Plugin-${d.orphaned_service.toUpperCase()}</span>`
        : '';
      return `
        <tr>
          <td><strong>${escapeHtmlSafe(d.label || d.id)}</strong></td>
          <td><span class="badge badge-muted">${escapeHtmlSafe(d.kind)}</span></td>
          <td><span class="badge badge-accent">${escapeHtmlSafe(d.protocol)}</span></td>
          <td>${linkIp(d.ip)}</td>
          <td>${d.silent_secs}s</td>
          <td><small>${formatRelativeTime(d.died_at)}</small></td>
          <td><small>${escapeHtmlSafe(d.reason)}</small>
              <br><small style="color: var(--ink-dim);">erased ${(d.topics || []).length} retained topic(s)</small>
              ${orphan}</td>
          <td>
            <button class="resurrect-btn" data-id="${escapeAttr(d.id)}"
                    title="Probe ${escapeAttr(d.ip || 'this entry')} again, right now">🫀 Resurrect</button>
            <div class="resurrect-note" data-note-for="${escapeAttr(d.id)}"></div>
          </td>
        </tr>
      `;
    }

    function renderDeaths(deaths) {
      const allDeaths = deaths || [];
      const tbody = document.getElementById('deaths-table-body');
      if (tbody) {
        if (allDeaths.length === 0) {
          tbody.innerHTML = `<tr><td colspan="8" class="empty-state">Nothing has died yet.</td></tr>`;
        } else {
          tbody.innerHTML = allDeaths.map(renderDeathRow).join('');
        }
      }

      const tabFilters = {
        devices: d => d.kind === 'device' || d.kind === 'visa-serial' || ['scpi', 'lxi', 'http', 'visa'].includes(d.protocol),
        visa: d => d.kind === 'visa-serial' || d.protocol === 'visa' || (d.kind === 'device' && ['scpi', 'lxi'].includes(d.protocol)),
        ips: d => Boolean(d.ip && d.ip !== 'N/A' && d.ip !== ''),
        macs: d => Boolean(d.mac) || d.kind === 'nic' || (d.id && /([0-9a-f]{2}[:_]){5}[0-9a-f]{2}/i.test(d.id)),
        vendors: d => d.kind === 'device' || d.kind === 'visa-serial' || d.kind === 'dante' || Boolean(d.vendor),
        plugins: d => Boolean(d.orphaned_service) || d.kind === 'plugin',
        mdns: d => d.kind === 'mdns',
        ptp: d => d.kind === 'ptp' || d.kind === 'ptp-plugin' || d.protocol === 'ptp',
        sap: d => d.kind === 'sap' || d.protocol === 'sap',
        ravenna: d => d.kind === 'ravenna' || d.protocol === 'ravenna',
        ping: d => d.kind === 'ping' || d.protocol === 'ping',
        serial: d => d.kind === 'serial-port' || d.kind === 'usb-device' || d.protocol === 'serial' || d.protocol === 'usb',
        midi: d => d.kind === 'midi-port' || d.protocol === 'midi',
        nic: d => d.kind === 'nic' || d.protocol === 'nic',
        wifi: d => d.kind === 'wifi' || d.protocol === 'wifi',
        bluetooth: d => d.kind === 'bluetooth' || d.protocol === 'bluetooth',
        maps: d => ['wifi', 'bluetooth', 'ble'].includes(d.protocol) || ['wifi', 'bluetooth'].includes(d.kind),
        dante: d => d.kind === 'dante' || d.protocol === 'dante',
      };

      for (const [tabKey, filterFn] of Object.entries(tabFilters)) {
        const bodyEl = document.getElementById(`graveyard-body-${tabKey}`);
        const countEl = document.getElementById(`graveyard-count-${tabKey}`);
        if (!bodyEl) continue;
        const matching = allDeaths.filter(filterFn);
        if (countEl) countEl.textContent = matching.length;
        if (matching.length === 0) {
          bodyEl.innerHTML = `<tr><td colspan="8" class="empty-state">Nothing has died in this section.</td></tr>`;
        } else {
          bodyEl.innerHTML = matching.map(renderDeathRow).join('');
        }
      }
    }

    /* Probe every graveyard row at once. The server bounds the concurrency and
     * applies each verdict; this only asks and prints what came back. */
    document.addEventListener('click', async (ev) => {
      const button = ev.target.closest('#resurrect-all');
      if (!button) return;
      const note = document.getElementById('resurrect-all-note');
      const label = button.textContent;
      if (isSnapshotMode) {
        if (note) { note.textContent = 'Live engine not connected (snapshot mode)'; note.className = 'resurrect-note dead'; }
        return;
      }
      button.disabled = true;
      button.textContent = '🫀 probing every row…';
      if (note) { note.textContent = ''; note.className = 'resurrect-note'; }
      try {
        const response = await fetch(getApiEndpoint('resurrect-all'), { method: 'POST' });
        const result = await response.json();
        if (note) {
          note.textContent = result.note || '';
          note.className = 'resurrect-note ' + (result.resurrected ? 'ok' : 'dead');
        }
        setTimeout(fetchStatus, 400);
      } catch (err) {
        if (note) {
          note.textContent = `The engine did not answer: ${err.message || err}`;
          note.className = 'resurrect-note dead';
        }
      } finally {
        button.disabled = false;
        button.textContent = label;
      }
    });

    /* AN ID FROM THE WIRE IS NOT MARKUP. Death ids are built from what a device
     * announced — `nmos:192.168.32.233`, a printer's own name — so they carry
     * quotes and angle brackets as readily as colons. They go into a data-
     * attribute through this and are read back with dataset, never pasted into
     * an onclick. */
    function escapeAttr(value) {
      return String(value == null ? '' : value)
        .replace(/&/g, '&amp;').replace(/"/g, '&quot;')
        .replace(/</g, '&lt;').replace(/>/g, '&gt;');
    }

    /* 💀 → 🫀 ONE PRESS, ONE PROBE. The button does not decide anything: it asks
     * /api/resurrect, which re-runs the same liveness probe that condemned the
     * row, and prints whatever comes back under the button — including "still
     * does not answer", which is the answer it gives most often and the one
     * worth showing rather than hiding behind a silent no-op.
     * DELEGATED, because the table is rebuilt from scratch on every poll and a
     * listener bound to a row would be thrown away with it. */
    document.addEventListener('click', async (ev) => {
      const button = ev.target.closest('.resurrect-btn');
      if (!button) return;
      const id = button.dataset.id;
      const notes = document.querySelectorAll(`[data-note-for="${CSS.escape(id)}"]`);
      const setNotes = (text, cls) => {
        notes.forEach(n => { n.textContent = text; n.className = 'resurrect-note ' + (cls || ''); });
      };
      if (isSnapshotMode) {
        setNotes('Live engine not connected (snapshot mode)', 'dead');
        return;
      }
      button.disabled = true;
      button.textContent = '🫀 probing…';
      try {
        const response = await fetch(getApiEndpoint('resurrect'), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ id }),
        });
        const result = await response.json();
        setNotes(result.note || (result.resurrected ? 'Back.' : 'Still dead.'), result.resurrected ? 'ok' : 'dead');
        if (result.resurrected) setTimeout(fetchStatus, 400);
      } catch (err) {
        setNotes(`The engine did not answer: ${err.message || err}`, 'dead');
      } finally {
        button.disabled = false;
        button.textContent = '🫀 Resurrect';
      }
    });

    /* 👢 KICK ALIVE. The supervisor launches a plugin only when the wire asks
     * for it; this button is the person overriding that — start it now, past
     * the traffic requirement and past the grave. It POSTs the service name,
     * prints what the engine did under the button, and pulls the next poll
     * forward so the row flips to RUNNING without waiting the refresh interval.
     * Delegated, like Resurrect, because the table is rebuilt every poll. */
    document.addEventListener('click', async (ev) => {
      const button = ev.target.closest('.kick-btn');
      if (!button) return;
      const service = button.dataset.service;
      const note = document.querySelector(`[data-kicknote-for="${CSS.escape(service)}"]`);
      if (isSnapshotMode) {
        if (note) { note.textContent = 'Live engine not connected (snapshot mode)'; note.className = 'kick-note dead'; }
        return;
      }
      button.disabled = true;
      button.textContent = '👢 kicking…';
      try {
        const response = await fetch(getApiEndpoint('kick'), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ service }),
        });
        const result = await response.json();
        if (note) {
          note.textContent = result.note || (result.kicked ? 'Started.' : 'Could not start.');
          note.className = 'kick-note ' + (result.kicked ? 'ok' : 'dead');
        }
        if (result.kicked) setTimeout(fetchStatus, 500);
      } catch (err) {
        if (note) {
          note.textContent = `The engine did not answer: ${err.message || err}`;
          note.className = 'kick-note dead';
        }
      } finally {
        button.disabled = false;
        button.textContent = '👢 Kick Alive';
      }
    });

