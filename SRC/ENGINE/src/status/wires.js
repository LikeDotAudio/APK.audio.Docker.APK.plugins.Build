// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   mDNS / bus targets, Dante, the mDNS / PTP / SAP sniffers and ping.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    function renderMdnsTargets(targets) {
      if (!targets) return;
      const tbody = document.getElementById('mdns-targets-body');
      tbody.innerHTML = targets.map(t => `
        <tr>
          <td><code>${t.service_type}</code></td>
          <td><span class="badge badge-accent">${t.plugin_token}</span></td>
          <td>${t.description}</td>
          <td><small>Auto-launches <code>Plugin-${t.plugin_token.toUpperCase()}</code></small></td>
        </tr>
      `).join('');
    }

    function renderBusTargets(targets) {
      const tbody = document.getElementById('bus-targets-body');
      if (!tbody) return;
      tbody.innerHTML = (targets || []).map(t => `
        <tr>
          <td><code>${escapeHtmlSafe(t.topic)}</code></td>
          <td>${t.retained ? '<span class="badge badge-ok">retained</span>' : '<span class="badge badge-muted">ephemeral</span>'}</td>
          <td>${escapeHtmlSafe(t.source)}</td>
          <td><small>${escapeHtmlSafe(t.description)}</small></td>
        </tr>
      `).join('');
    }

    /* ── DANTE: devices, the routing matrix, and the controller's events.
       Everything here arrived on the bus from Plugin-DANTE; none of it was
       heard on a wire by this engine. The matrix reads the way Dante
       Controller does — a RECEIVE channel, and the transmit channel@device it
       is subscribed to — grouped by receiving device. Liveness is the
       engine's, not the controller's: see state.rs::dante_freshness. */
    /* ── DANTE FLOWS: one row per flow, grouped by device (the header rows
       also keep the table sorter's hands off it — a child row must stay
       under its flow). A click opens the flow's channels; which flows are
       open is remembered across the auto-refresh, which re-renders. An
       INFERRED row is the engine grouping subscriptions, never a device's
       own report — the badge says so on every row. */
    const danteFlowOpen = new Set();
    let danteFlowsLast = [];

    function toggleDanteFlow(key) {
      if (danteFlowOpen.has(key)) danteFlowOpen.delete(key); else danteFlowOpen.add(key);
      renderDanteFlows(danteFlowsLast);
    }

    function renderDanteFlows(flows) {
      danteFlowsLast = flows;
      const fbody = document.getElementById('dante-flows-body');
      if (!fbody) return;
      const inferred = flows.filter(f => f.origin === 'inferred').length;
      const slots = flows.reduce((n, f) => n + (f.channel_count || 0), 0);
      document.getElementById('dante-flows-summary').textContent = flows.length
        ? `${flows.length} flow${flows.length === 1 ? '' : 's'} · ${slots} channel slot${slots === 1 ? '' : 's'}` +
          (inferred ? ` · ${inferred} inferred` : '')
        : '';
      if (flows.length === 0) {
        fbody.innerHTML = `<tr><td colspan="9" class="empty-state">No Dante flows reported or inferred.</td></tr>`;
        return;
      }
      const STATUS = { connected: 'badge-ok', in_progress: 'badge-orange', unresolved: 'badge-dying', failed: 'badge-dead' };
      const link = l => `<strong>${escapeHtmlSafe(l.channel)}</strong>@${escapeHtmlSafe(l.device)} ` +
        `<span class="badge ${STATUS[l.category] || 'badge-muted'}">${escapeHtmlSafe(l.status)}</span>`;
      const byDevice = new Map();
      for (const f of flows) {
        if (!byDevice.has(f.device)) byDevice.set(f.device, []);
        byDevice.get(f.device).push(f);
      }
      const rows = [];
      for (const [device, list] of byDevice) {
        const tx = list.filter(f => f.direction === 'tx').length;
        rows.push(`<tr class="domain-head"><td colspan="9">🎛️ ${escapeHtmlSafe(device)}` +
          `<span class="domain-summary">${tx} tx · ${list.length - tx} rx</span></td></tr>`);
        for (const f of list) {
          const open = danteFlowOpen.has(f.key);
          const isTx = f.direction === 'tx';
          const cast = f.multicast === true ? 'multicast' : f.multicast === false ? 'unicast' : '—';
          const addr = f.address ? `${f.address}${f.port ? ':' + f.port : ''}` : (f.port ? `:${f.port}` : '—');
          const fmt = [
            f.sample_rate ? `${(f.sample_rate / 1000).toFixed(1)} kHz` : '',
            f.encoding ? `${f.encoding}-bit` : '',
            f.latency_us ? `${(f.latency_us / 1000).toFixed(2)} ms` : '',
          ].filter(Boolean).join(' · ') || '—';
          const origin = f.origin === 'inferred'
            ? '<span class="badge badge-orange" title="Grouped by the engine from this device\'s subscriptions; the device did not report this flow">INFERRED</span>'
            : '<span class="badge badge-ok" title="Listed by the device itself">REPORTED</span>';
          const count = f.channel_count || 0;
          const countText = count
            ? `${count}`
            : (f.origin === 'reported' && !isTx ? '<small style="color:var(--ink-dim)">not listed</small>' : '0');
          rows.push(`
            <tr style="cursor:pointer" data-flow-key="${escapeHtmlSafe(f.key)}" title="Click for channels">
              <td>${open ? '▾' : '▸'} ${escapeHtmlSafe(f.device)}</td>
              <td>${isTx ? '📤 TX' : '📥 RX'}</td>
              <td><code>${f.id != null ? f.id : 'from ' + escapeHtmlSafe(f.peer || '?')}</code></td>
              <td>${cast}</td>
              <td><code>${escapeHtmlSafe(addr)}</code></td>
              <td><small>${fmt}</small></td>
              <td>${escapeHtmlSafe(f.peer || '—')}</td>
              <td>${countText}</td>
              <td>${origin}</td>
            </tr>`);
          if (!open) continue;
          const chans = f.channels || [];
          const inner = chans.length === 0
            ? `<small style="color:var(--ink-dim)">${f.origin === 'reported' && !isTx
                ? 'The device does not list the channels in its receive flows — see the INFERRED rows for what it subscribes to.'
                : 'No channels in this flow.'}</small>`
            : `${APKTable.markup({ id: 'disc-dante-flow-' + f.key, style: 'width:100%', head: `<tr><th>Slot</th><th>Ch</th><th>Name</th><th>${isTx ? 'Received by' : 'Source'}</th></tr>`, body: `${chans.map(c => {
                  const ends = isTx
                    ? ((c.destinations || []).map(link).join('<br>') || '<small style="color:var(--ink-muted)">no subscribers</small>')
                    : (c.source ? link(c.source) : '<small style="color:var(--ink-muted)">no subscription</small>');
                  return `<tr><td>${c.slot}</td><td><code>${c.number}</code></td><td>${escapeHtmlSafe(c.name)}</td>` +
                    `<td>${isTx ? '→ ' : '← '}${ends}</td></tr>`;
                }).join('')}` })}`;
          rows.push(`<tr data-apk-detail><td></td><td colspan="8" style="background:var(--panel-alt)">${inner}</td></tr>`);
        }
      }
      fbody.innerHTML = rows.join('');
      fbody.querySelectorAll('tr[data-flow-key]').forEach(tr => {
        tr.addEventListener('click', () => toggleDanteFlow(tr.getAttribute('data-flow-key')));
      });
    }

    function renderDante(dante) {
      const body = document.getElementById('dante-table-body');
      const rbody = document.getElementById('dante-routing-body');
      const ebox = document.getElementById('dante-events-container');
      if (!body || !rbody || !ebox) return;
      dante = dante || {};
      const devices = dante.devices || [];
      const ctl = dante.controller || {};
      document.getElementById('dante-controller-line').innerHTML =
        ` Controller: ${ctl.active ? '<span class="badge badge-ok">RUNNING</span>' : '<span class="badge badge-muted">not running</span>'}` +
        ` · dead after ${dante.ttl_secs || '?'}s with no evidence.`;

      const ROLE = {
        leader:   { text: '👑 LEADER',   cls: 'role-leader' },
        follower: { text: '🎧 FOLLOWER', cls: 'role-follower' },
        passive:  { text: '· PASSIVE',   cls: 'role-unknown' },
        unknown:  { text: '· UNKNOWN',   cls: 'role-unknown' },
      };
      if (devices.length === 0) {
        body.innerHTML = `<tr><td colspan="10" class="empty-state">The Dante controller has not described any device yet.</td></tr>`;
      } else {
        body.innerHTML = devices.map(d => {
          const role = ROLE[d.clock_role] || ROLE.unknown;
          const lock = d.clock_locked === true ? ' 🔒' : (d.clock_locked === false ? ' ⚠️ unlocked' : '');
          const sub = d.subscriptions || {};
          const subText = sub.total
            ? `${sub.connected}/${sub.total} connected` +
              (sub.failed ? ` · <span style="color:var(--bad)">${sub.failed} failed</span>` : '') +
              (sub.unresolved ? ` · <span style="color:var(--warn)">${sub.unresolved} unresolved</span>` : '')
            : '<small style="color:var(--ink-muted)">none</small>';
          const rate = d.sample_rate ? `${(d.sample_rate / 1000).toFixed(1)} kHz` : '—';
          const enc = d.encoding ? ` · ${d.encoding}-bit` : '';
          const make = [d.manufacturer, d.model].filter(Boolean).join(' ') || '—';
          const offline = d.online === false
            ? '<span class="badge badge-dead">LEFT</span>'
            : livenessCell(d);
          return `
            <tr>
              <td>${linkDevice((d.mac && IDX.byMac.get(macKey(d.mac))) || deviceForIp(d.address), d.name)}${d.last_error ? `<br><small style="color:var(--bad)">${escapeHtmlSafe(d.last_error)}</small>` : ''}</td>
              <td>${d.manufacturer ? linkVendor(d.manufacturer) + ' ' + escapeHtmlSafe(d.model || '') : escapeHtmlSafe(make)}${d.mac ? `<br><small>${linkMac(d.mac)}</small>` : ''}</td>
              <td>${d.address ? linkIp(d.address) : '—'}${d.address && d.address_current === false ? ' <small title="not heard there recently — the controller\'s memory, not a verified location">(last known)</small>' : ''}</td>
              <td>${d.tx_count} / ${d.rx_count}</td>
              <td>${rate}${enc}</td>
              <td><span class="role-badge ${role.cls}">${role.text}</span>${lock}</td>
              <td>${subText}</td>
              <td>${d.flow_count || 0}${d.inferred_flow_count ? `<br><small style="color:var(--ink-dim)">${d.inferred_flow_count} inferred</small>` : ''}</td>
              <td><small>${formatRelativeTime(d.effective_last_seen || d.last_seen)}</small></td>
              <td>${offline}</td>
            </tr>`;
        }).join('');
      }

      renderDanteFlows(dante.flows || []);

      const routes = (dante.routing || []).filter(r => r.category !== 'none');
      const src = { routing_topic: 'from the controller\'s Routing topic', device_snapshots: 'from device snapshots', none: '' };
      document.getElementById('dante-routing-source').textContent = src[dante.routing_source] || '';
      if (routes.length === 0) {
        rbody.innerHTML = `<tr><td colspan="4" class="empty-state">No Dante subscriptions reported.</td></tr>`;
      } else {
        const STATUS = {
          connected:   'badge-ok',
          in_progress: 'badge-orange',
          unresolved:  'badge-dying',
          failed:      'badge-dead',
        };
        const byRx = new Map();
        for (const r of routes) {
          if (!byRx.has(r.rx_device)) byRx.set(r.rx_device, []);
          byRx.get(r.rx_device).push(r);
        }
        const rows = [];
        for (const rx of [...byRx.keys()].sort()) {
          const list = byRx.get(rx).sort((a, b) => a.rx_channel - b.rx_channel);
          const ok = list.filter(r => r.category === 'connected').length;
          rows.push(`<tr class="domain-head"><td colspan="4">📥 ${danteLink(rx)} — ${ok}/${list.length} connected</td></tr>`);
          for (const r of list) {
            rows.push(`
              <tr>
                <td><code>${r.rx_channel}</code> ${escapeHtmlSafe(r.rx_channel_name)}</td>
                <td style="color:var(--ink-dim)">←</td>
                <td><strong>${escapeHtmlSafe(r.tx_channel_name)}</strong>@${danteLink(r.tx_device)}</td>
                <td><span class="badge ${STATUS[r.category] || 'badge-muted'}">${escapeHtmlSafe(r.status)}</span></td>
              </tr>`);
          }
        }
        rbody.innerHTML = rows.join('');
      }

      const events = dante.events || [];
      if (events.length === 0) {
        ebox.innerHTML = `<div class="empty-state">No controller events yet.</div>`;
      } else {
        ebox.innerHTML = events.slice(0, 30).map(e => `
          <div class="log-item">
            <div class="log-time">${e.received_at ? formatRelativeTime(e.received_at) : ''}</div>
            <div style="min-width: 150px;"><span class="badge badge-purple">${escapeHtmlSafe(e.kind || 'event')}</span></div>
            <div class="log-desc">${escapeHtmlSafe(e.device || '')} ${e.detail ? '— ' + escapeHtmlSafe(e.detail) : ''}</div>
          </div>`).join('');
      }
    }

    function renderSniffers(mdns, ptp, sap) {
      // mDNS
      const mdnsBody = document.getElementById('mdns-table-body');
      if (!mdns || mdns.length === 0) {
        mdnsBody.innerHTML = `<tr><td colspan="6" class="empty-state">No mDNS service announcements captured yet.</td></tr>`;
      } else {
        mdnsBody.innerHTML = mdns.map(m => `
          <tr>
            <td>${linkDevice(deviceForIp(m.source_ip), m.device_name)}</td>
            <td><code>${escapeHtmlSafe(m.service_type)}</code></td>
            <td><span class="badge badge-accent">${escapeHtmlSafe(m.plugin_token)}</span></td>
            <td>${linkIp(m.source_ip)}</td>
            <td><small>${formatRelativeTime(m.last_seen)}</small></td>
            <td>${livenessCell(m)}</td>
          </tr>
        `).join('');
      }

      // PTP
      const ptpBody = document.getElementById('ptp-table-body');
      if (!ptp || ptp.length === 0) {
        ptpBody.innerHTML = `<tr><td colspan="8" class="empty-state">No PTP clock packets captured yet.</td></tr>`;
      } else {
        /* GROUPED BY DOMAIN, AND ROLES SEPARATED WITHIN IT.
           The flat list drew four rows headed "PTP Clocks Detected" and put the
           LAST MESSAGE TYPE beside each as though it were a property of the
           clock. Two things were wrong with that. A domain is a clock tree —
           domain 44 and domain 95 are unrelated timebases and listing them
           interleaved invites reading one as the other. And a clock that only
           ever sends Delay_Req is a FOLLOWER asking for path delay, not a
           grandmaster; it sat in the same list as the clocks that are actually
           distributing time. The engine now tallies every message type it has
           heard from each clock and derives `role` from the set — see
           state.rs::ptp_role. */
        /* GROUPED BY DOMAIN *AND PROTOCOL*. PTPv1 `_DFLT`, gPTP and PTPv2 can
           all say "domain 0" and are three unrelated clock trees; one group
           drew Metro16's Dante v1 clock and its AVB gPTP clock as "2 leaders on
           one domain". The group key is family + domain. */
        const family = (c) => {
          const d = c.detail || {};
          if (c.version === 1 || (d.version_label || '').startsWith('PTPv1')) return `PTPv1 ${d.subdomain || ''}`.trim();
          if ((d.profile || '').startsWith('gPTP')) return 'gPTP';
          return 'PTPv2';
        };
        const byDomain = new Map();
        for (const clock of ptp) {
          const k = `${clock.domain}|${family(clock)}`;
          if (!byDomain.has(k)) byDomain.set(k, []);
          byDomain.get(k).push(clock);
        }
        const ROLE_RANK = { leader: 0, announcer: 1, responder: 2, follower: 3, unknown: 4 };
        const ROLE_LABEL = {
          leader:    { text: '👑 LEADER',    cls: 'role-leader',    why: 'sending Sync — distributing time on this domain' },
          announcer: { text: '📣 ANNOUNCER', cls: 'role-announcer', why: 'sending Announce — standing in the BMCA, not seen syncing' },
          responder: { text: '↩️ RESPONDER', cls: 'role-responder', why: 'answering delay requests; no Sync seen from it' },
          follower:  { text: '🎧 FOLLOWER',  cls: 'role-follower',  why: 'sending Delay_Req — measuring path delay, i.e. a slave' },
          unknown:   { text: '· UNKNOWN',    cls: 'role-unknown',   why: 'nothing conclusive heard yet' },
        };

        const rows = [];
        const groupKeys = [...byDomain.keys()].sort((a, b) =>
          (parseInt(a) - parseInt(b)) || a.localeCompare(b));
        for (const gk of groupKeys) {
          const [domain, fam] = gk.split('|');
          const clocks = byDomain.get(gk)
            .sort((a, b) => (ROLE_RANK[a.role] ?? 9) - (ROLE_RANK[b.role] ?? 9)
                            || b.last_seen - a.last_seen);
          const leaders = clocks.filter(c => c.role === 'leader');
          // The header states what the domain HAS, because "domain 44, one
          // follower and nothing else" is a finding: somebody is listening to a
          // grandmaster this engine cannot hear.
          const summary = leaders.length === 1
            ? `1 leader · ${clocks.length - 1} other${clocks.length - 1 === 1 ? '' : 's'}`
            : leaders.length === 0
              ? `⚠️ no leader heard · ${clocks.length} clock${clocks.length === 1 ? '' : 's'}`
              : `⚠️ ${leaders.length} leaders on one domain · ${clocks.length} clocks`;
          rows.push(`
            <tr class="domain-head">
              <td colspan="8">
                <span class="badge badge-purple">Domain ${domain}</span>
                <span class="badge badge-muted">${escapeHtmlSafe(fam)}</span>
                <span class="domain-summary">${summary}</span>
              </td>
            </tr>`);
          for (const c of clocks) {
            const role = ROLE_LABEL[c.role] || ROLE_LABEL.unknown;
            // Every type heard from this clock, with counts — the evidence the
            // role was read from, so the classification can be checked rather
            // than trusted.
            const heard = Object.entries(c.messages || {})
              .sort((a, b) => b[1] - a[1])
              .map(([kind, n]) => `<span class="msg-chip">${kind} ×${n}</span>`)
              .join(' ');
            rows.push(`
              <tr>
                <td>${(() => { const d = IDX.byMac.get(eui64ToMac(c.clock_identity)) || deviceForIp(c.source_ip);
                              return d ? `<code class="xlink xl-dev" data-dev="${escapeAttr(d.key)}" title="Clock of ${escapeAttr(d.name)} — open its card">${escapeHtmlSafe(c.clock_identity)}</code><div class="device-sub">${escapeHtmlSafe(d.name)}</div>`
                                       : `<code>${escapeHtmlSafe(c.clock_identity)}</code>`; })()}${c.two_step ? '<br><small class="two-step">two-step (Follow_Up carries the timestamp)</small>' : ''}</td>
                <td><span class="role-badge ${role.cls}" title="${role.why}">${role.text}</span></td>
                <td>${ptpProfileCell(c)}</td>
                <td>${ptpTimeCell(c)}</td>
                <td>${heard || '<small>—</small>'}</td>
                <td>${linkIp(c.source_ip, { port: c.port })}</td>
                <td><small>${formatRelativeTime(c.last_seen)}</small></td>
                <td>${livenessCell(c)}</td>
              </tr>`);
          }
        }
        ptpBody.innerHTML = rows.join('');
      }

      // SAP
      const sapBody = document.getElementById('sap-table-body');
      if (!sap || sap.length === 0) {
        sapBody.innerHTML = `<tr><td colspan="5" class="empty-state">No SAP multicast sessions captured yet.</td></tr>`;
      } else {
        sapBody.innerHTML = sap.map(s => `
          <tr>
            <td>${linkDevice(deviceForIp(s.source_ip), s.session_name)}</td>
            <td>${linkIp(s.source_ip)}</td>
            <td><small>${escapeHtmlSafe((s.payload_preview || '').substring(0, 40))}...</small></td>
            <td><small>${formatRelativeTime(s.last_seen)}</small></td>
            <td>${livenessCell(s)}</td>
          </tr>
        `).join('');
      }
    }

    /* One row per address that answered. Everything here came off the wire or
       out of a resolver, so it is escaped like the roster is. */
    function renderPing(hosts) {
      const body = document.getElementById('ping-table-body');
      if (!body) return;
      if (!hosts || hosts.length === 0) {
        body.innerHTML = `<tr><td colspan="8" class="empty-state">Nothing has answered a ping yet — is Plugin-PING running?</td></tr>`;
        return;
      }
      body.innerHTML = hosts.map(e => {
        const h = e.host || {};
        const rtt = typeof h.rtt_ms === 'number' ? `${h.rtt_ms.toFixed(1)} ms` : 'ARP only';
        return `
          <tr>
            <td>${livenessCell(e)}</td>
            <td>${linkIp(h.ip)}</td>
            <td>${h.hostname ? linkDevice(IDX.byMac.get(macKey(h.mac)) || deviceForIp(h.ip), h.hostname) : '<small>—</small>'}</td>
            <td>${linkMac(h.mac)}</td>
            <td>${linkVendor(h.vendor)}</td>
            <td><small>${rtt}</small></td>
            <td><small>${formatRelativeTime(e.first_seen)}</small></td>
            <td><small>${formatRelativeTime(e.last_seen)}</small></td>
          </tr>`;
      }).join('');
    }

