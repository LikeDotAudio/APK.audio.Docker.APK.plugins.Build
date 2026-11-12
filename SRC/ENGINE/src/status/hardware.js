// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   NIC / Wi-Fi / Bluetooth, MIDI, RAVENNA, SDP, PTP clocks, tab trends and serial.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    /* This machine's USB bus and serial ports. Every string came from a USB
       descriptor — whatever the device's firmware chose to say — so it is
       escaped like anything off the wire. */
    /* MIDI: the ports Plugin-MIDI attached, each joined to its presence
       document (ISO stamps, not epoch seconds), then the presence documents
       no current port claims — ports that were here and left. */
    /* NETWORK, WI-FI, BLUETOOTH: what Plugin-NIC, Plugin-WIFI and
       Plugin-BLUETOOTH report in each thing's Discovery/…/record (`hardware`
       in /api/status). Every
       row is a flat field map; the columns below are the ones worth a glance,
       and the last cell opens every field the plugin said. Only what a record
       holds is a column: readings that move every sweep (Wi-Fi signal and
       quality, Bluetooth RSSI, ARP state, NIC counters) live on each plugin's
       own panel, not here (ROAD-3458, owner 2026-10-31). */
    const HARDWARE_TABLES = [
      ['nic', 'interfaces', 'nic-interfaces', [['name','Interface'],['role','Role'],['mac','MAC'],['ipv4','IPv4'],['ipv6','IPv6'],['gateway4','Gateway'],['operstate','State'],['speed','Speed'],['driver','Driver'],['neighbours','Neighbours'],['partner_system','Switch'],['partner_port','Port']]],
      ['nic', 'neighbors', 'nic-neighbors', [['mac','MAC'],['ips','IP'],['name','Name'],['interface','Via'],['gateway','Gateway']]],
      ['nic', 'partners', 'nic-partners', [['name','System'],['port_id','Port'],['port_description','Port Description'],['protocol','Protocol'],['management','Management'],['vlan','VLAN'],['interface','Our Interface'],['chassis_id','Chassis']]],
      ['wifi', 'radios', 'wifi-radios', [['name','Radio'],['interface','Interface'],['mac','MAC'],['status','Status'],['ssid','SSID'],['bssid','BSSID'],['channel','Channel'],['band','Band'],['driver','Driver'],['networks_heard','Heard']]],
      ['wifi', 'networks', 'wifi-networks', [['ssid','SSID'],['bssid','BSSID'],['channel','Channel'],['band','Band'],['security','Security'],['standards','Standards'],['oui','OUI'],['heard_by','Heard By']]],
      ['bluetooth', 'controllers', 'bluetooth-controllers', [['adapter','Adapter'],['name','Name'],['address','Address'],['status','Status'],['powered','Powered'],['discovering','Discovering'],['bus','Bus'],['bluez','BlueZ'],['peers','Peers'],['errors','Errors']]],
      ['bluetooth', 'peers', 'bluetooth-peers', [['name','Name'],['address','Address'],['address_type','Type'],['icon','Kind'],['manufacturer','Company'],['services','Services'],['paired','Paired'],['connected','Connected'],['source','Heard Via'],['adapter','Adapter']]],
    ];
    const HARDWARE_PLUGIN = { nic: 'Plugin-NIC', wifi: 'Plugin-WIFI', bluetooth: 'Plugin-BLUETOOTH' };

    function renderHardware(hardware, plugins) {
      if (wifiHeatmapInstance) {
        if ((hardware.wifi || {}).networks) wifiHeatmapInstance.updateNetworks(hardware.wifi.networks);
        if ((hardware.bluetooth || {}).peers) wifiHeatmapInstance.updateBluetooth(hardware.bluetooth.peers);
      }
      hardware = hardware || {};
      for (const proto of Object.keys(HARDWARE_PLUGIN)) {
        const line = document.getElementById(`${proto}-plugin-line`);
        const plugin = (plugins || []).find(p => p.service_name === proto);
        if (line) line.innerHTML = plugin
          ? ` ${HARDWARE_PLUGIN[proto]} is <strong>${plugin.is_active ? 'running' : 'stopped'}</strong>.`
          : '';
      }
      for (const [proto, family, id, cols] of HARDWARE_TABLES) {
        const head = document.getElementById(`${id}-head`);
        const body = document.getElementById(`${id}-body`);
        if (!head || !body) continue;
        head.innerHTML = `<tr>${cols.map(([, label]) => `<th>${escapeHtmlSafe(label)}</th>`).join('')}<th>Seen</th><th>All</th></tr>`;
        const rows = ((hardware[proto] || {})[family] || []).slice()
          .sort((a, b) => String(a[cols[0][0]] || a.key).localeCompare(String(b[cols[0][0]] || b.key)));
        if (!rows.length) {
          body.innerHTML = `<tr><td colspan="${cols.length + 2}" class="empty-state">${HARDWARE_PLUGIN[proto]} has not described any yet.</td></tr>`;
          continue;
        }
        body.innerHTML = rows.map(r => {
          const cells = cols.map(([field]) => {
            const v = r[field];
            return `<td>${v === undefined || v === '' ? '—' : `<code>${escapeHtmlSafe(String(v))}</code>`}</td>`;
          }).join('');
          const all = Object.keys(r).filter(k => !['first_seen', 'age_secs'].includes(k)).sort()
            .map(k => `<dt>${escapeHtmlSafe(k)}</dt><dd><code>${escapeHtmlSafe(String(r[k]))}</code></dd>`).join('');
          return `<tr>${cells}<td>${r.age_secs || 0}s ago</td><td><details><summary>fields</summary><dl>${all}</dl></details></td></tr>`;
        }).join('');

        if (proto === 'wifi' && family === 'networks' && rows.length && wifiHeatmapInstance) {
          wifiHeatmapInstance.updateNetworks(rows.map(r => ({
            ssid: r.ssid,
            bssid: r.bssid,
            channel: r.channel,
            frequency: r.frequency || (r.band ? r.band + ' GHz' : '2.4 GHz'),
            signal_pct: r.signal || 60
          })));
        }
      }
    }

    function renderMidi(midi, plugins) {
      const portsBody = document.getElementById('midi-ports-body');
      const goneBody = document.getElementById('midi-departed-body');
      if (!portsBody || !goneBody) return;
      const esc = escapeHtmlSafe;
      const dash = '<small>—</small>';
      const iso = (t) => {
        if (!t) return dash;
        const ms = Date.parse(t);
        return isNaN(ms) ? `<small>${esc(t)}</small>`
          : `<small title="${esc(t)}">${formatRelativeTime(Math.floor(ms / 1000))}</small>`;
      };
      const line = document.getElementById('midi-plugin-line');
      const plugin = (plugins || []).find(p => p.service_name === 'midi');
      if (line) line.innerHTML = plugin
        ? ` Plugin-MIDI is <strong>${plugin.is_active ? 'running' : 'stopped'}</strong>.`
        : '';
      const ports = (midi && midi.ports) || [];
      portsBody.innerHTML = ports.length === 0
        ? `<tr><td colspan="6" class="empty-state">${plugin && !plugin.is_active
            ? 'Plugin-MIDI is not running — kick it from Supervised Plugins.'
            : 'Plugin-MIDI has not described any port yet.'}</td></tr>`
        : ports.map(p => {
            const pr = p.presence || {};
            const online = pr.lastOnline && !(pr.lastOffline && Date.parse(pr.lastOffline) > Date.parse(pr.lastOnline));
            const status = p.through
              ? `<span class="badge badge-muted">loopback</span>`
              : online ? `<span class="badge badge-ok"><span class="pulse-dot"></span> Online</span>`
                       : `<span class="badge badge-offline">Offline</span>`;
            return `
            <tr>
              <td><strong>${esc(p.name)}</strong></td>
              <td><span class="badge ${p.direction === 'input' ? 'badge-ok' : 'badge-purple'}">${esc(p.direction)}</span></td>
              <td>${status}</td>
              <td>${iso(pr.lastOnline)}</td>
              <td>${iso(pr.lastDiscovered)}</td>
              <td><code title="${esc(p.presence_topic || '')}">${esc(p.key)}</code></td>
            </tr>`;
          }).join('');
      const gone = (midi && midi.departed) || [];
      goneBody.innerHTML = gone.length === 0
        ? `<tr><td colspan="4" class="empty-state">No MIDI port has left.</td></tr>`
        : gone.map(g => {
            const pr = g.presence || {};
            return `
            <tr>
              <td><code>${esc(g.topic.split('/').pop())}</code></td>
              <td>${iso(pr.lastOnline)}</td>
              <td>${iso(pr.lastOffline)}</td>
              <td>${iso(pr.lastDiscovered)}</td>
            </tr>`;
          }).join('');
    }

    /* RAVENNA: streams as the plugin restates them (live while said inside the
       TTL), then the presence document of every device it has seen. */
    function renderRavenna(rav, plugins) {
      const streamsBody = document.getElementById('ravenna-streams-body');
      const devBody = document.getElementById('ravenna-devices-body');
      if (!streamsBody || !devBody) return;
      const esc = escapeHtmlSafe;
      const dash = '<small>—</small>';
      const iso = (t) => {
        if (!t) return dash;
        const ms = Date.parse(t);
        return isNaN(ms) ? `<small>${esc(t)}</small>`
          : `<small title="${esc(t)}">${formatRelativeTime(Math.floor(ms / 1000))}</small>`;
      };
      const line = document.getElementById('ravenna-plugin-line');
      const plugin = (plugins || []).find(p => p.service_name === 'ravenna');
      if (line) line.innerHTML = plugin
        ? ` Plugin-RAVENNA is <strong>${plugin.is_active ? 'running' : (plugin.docker_status === 'absent' ? 'not created' : 'stopped')}</strong>.`
        : '';
      const streams = (rav && rav.streams) || [];
      streamsBody.innerHTML = streams.length === 0
        ? `<tr><td colspan="9" class="empty-state">${plugin && !plugin.is_active
            ? 'Plugin-RAVENNA is not running — kick it from Supervised Plugins.'
            : 'Plugin-RAVENNA has not described any stream yet.'}</td></tr>`
        : streams.map(s => {
            const f = s.fields || {};
            const dest = f.destination ? `${f.destination}${f.rtp_port ? ':' + f.rtp_port : ''}` : null;
            const status = s.live
              ? `<span class="badge badge-ok"><span class="pulse-dot"></span> Live</span>`
              : `<span class="badge badge-offline">Gone</span>`;
            return `
            <tr>
              <td><strong>${esc(s.host.replace(/_local$/, '.local'))}</strong></td>
              <td>${esc(f.stream || s.stream)}</td>
              <td>${f.format ? `<code>${esc(f.format)}</code>` : dash}</td>
              <td>${dest ? `<code>${esc(dest)}</code>` : dash}</td>
              <td>${f.ptime_ms ? `<small>${esc(f.ptime_ms)} ms</small>` : dash}</td>
              <td>${f.clock_domain ? `<span title="${esc(f.refclk || '')}">${esc(f.clock_domain)}</span>` : dash}</td>
              <td>${f.direction ? `<small>${esc(f.direction)}</small>` : dash}</td>
              <td>${status}</td>
              <td><small>${formatRelativeTime(s.last_seen)}</small></td>
            </tr>`;
          }).join('');
      const devices = (rav && rav.devices) || [];
      devBody.innerHTML = devices.length === 0
        ? `<tr><td colspan="5" class="empty-state">No RAVENNA device has been seen.</td></tr>`
        : devices.map(d => {
            const pr = d.presence || {};
            const online = pr.lastOnline && !(pr.lastOffline && Date.parse(pr.lastOffline) > Date.parse(pr.lastOnline));
            return `
            <tr>
              <td><code>${esc(d.topic.split('/').pop())}</code></td>
              <td>${online ? `<span class="badge badge-ok">Online</span>` : `<span class="badge badge-offline">Offline</span>`}</td>
              <td>${iso(pr.lastOnline)}</td>
              <td>${iso(pr.lastOffline)}</td>
              <td>${iso(pr.lastDiscovered)}</td>
            </tr>`;
          }).join('');
    }

    /* WHAT THE STREAMS DESCRIBE, beside what the wire carried. When the
       sniffer hears nothing but the SDPs name a clock, the gap is the
       network's (multicast not reaching this host), and the page says so. */
    function renderSdpKnown(clocks, sessions, heardPtp, heardSap) {
      const esc = escapeHtmlSafe;
      const dash = '<small>—</small>';
      const ptpBody = document.getElementById('ptp-sdp-body');
      const sapBody = document.getElementById('sap-sdp-body');
      if (!ptpBody || !sapBody) return;
      clocks = clocks || []; sessions = sessions || [];
      const noMcast = '⚠️ Described but not heard: this host receives no routable multicast '
        + '(PTP 224.0.1.129, SAP 239.255.255.255). Check the switch — IGMP snooping with no querier '
        + 'prunes exactly these groups.';
      const pd = document.getElementById('ptp-diagnosis');
      if (pd) pd.textContent = clocks.length && !(heardPtp || []).length ? noMcast : '';
      const sd = document.getElementById('sap-diagnosis');
      if (sd) sd.textContent = sessions.length && !(heardSap || []).length ? noMcast : '';

      ptpBody.innerHTML = clocks.length === 0
        ? `<tr><td colspan="6" class="empty-state">No stream has named a clock yet.</td></tr>`
        : clocks.map(c => `
          <tr>
            <td><code>${esc(c.clock_identity)}</code></td>
            <td><span class="badge badge-purple">Domain ${esc(c.domain)}</span></td>
            <td><small>${esc(c.version)}</small></td>
            <td>${(c.streams || []).map(s => `<small>${esc(s)}</small>`).join('<br>')}</td>
            <td>${c.heard ? `<span class="badge badge-ok">Heard</span>` : `<span class="badge badge-orange">Not heard</span>`}</td>
            <td><small>${formatRelativeTime(c.last_seen)}</small></td>
          </tr>`).join('');

      sapBody.innerHTML = sessions.length === 0
        ? `<tr><td colspan="7" class="empty-state">No session description read yet.</td></tr>`
        : sessions.map(s => {
            const dest = s.destination ? `${s.destination}${s.rtp_port ? ':' + s.rtp_port : ''}` : null;
            return `
            <tr>
              <td><strong>${esc(s.session)}</strong></td>
              <td>${esc(s.host)}</td>
              <td>${s.format ? `<code>${esc(s.format)}</code>` : dash}</td>
              <td>${dest ? `<code>${esc(dest)}</code>` : dash}</td>
              <td>${s.clock ? esc(s.clock) : dash}</td>
              <td><small>${esc(s.via)}</small></td>
              <td>${s.live ? `<span class="badge badge-ok"><span class="pulse-dot"></span> Live</span>` : `<span class="badge badge-offline">Gone</span>`}</td>
            </tr>`;
          }).join('');
    }

    /* ── PTP: WHAT KIND, AND WHAT TIME. `detail` is read by the engine off a
       clock's 1st packet of each type and every 100th after. */
    const PTP_ACCURACY = { 0x20: '25 ns', 0x21: '100 ns', 0x22: '250 ns', 0x23: '1 µs', 0x24: '2.5 µs',
      0x25: '10 µs', 0x26: '25 µs', 0x27: '100 µs', 0x28: '250 µs', 0x29: '1 ms', 0x2A: '2.5 ms',
      0x2B: '10 ms', 0x2C: '25 ms', 0x2D: '100 ms', 0x2E: '250 ms', 0x2F: '1 s', 0x30: '10 s', 0x31: '>10 s', 0xFE: 'unknown' };
    const PTP_TIME_SOURCE = { 0x10: 'atomic clock', 0x20: 'GPS/GNSS', 0x30: 'terrestrial radio', 0x39: 'serial time code',
      0x40: 'PTP', 0x50: 'NTP', 0x60: 'hand set', 0x90: 'other', 0xA0: 'internal oscillator' };
    const rate = (l) => l === null || l === undefined ? null
      : l <= 0 ? `${Math.pow(2, -l)}/s` : `every ${Math.pow(2, l)} s`;
    const hex2 = (n) => '0x' + Number(n).toString(16).padStart(2, '0');

    function ptpProfileCell(c) {
      const d = c.detail || {};
      if (!d.profile) return '<small>—</small>';
      const esc = escapeHtmlSafe;
      const bits = [d.version_label, d.transport, d.subdomain ? `subdomain ${d.subdomain}` : null,
        d.delay_mechanism, d.two_step ? 'two-step' : (d.version_label ? 'one-step' : null),
        d.sync_log_interval !== null && d.sync_log_interval !== undefined ? `Sync ${rate(d.sync_log_interval)}` : null,
        d.announce_log_interval !== null && d.announce_log_interval !== undefined ? `Announce ${rate(d.announce_log_interval)}` : null,
        d.ptp_timescale ? 'PTP timescale (TAI)' : (d.announce ? 'ARB timescale' : null),
      ].filter(Boolean).map(esc).join(' · ');
      let gm = '';
      if (d.announce) {
        const a = d.announce;
        gm = `GM ${esc(a.grandmaster)} · prio ${a.priority1}/${a.priority2} · class ${a.clock_class}`
          + ` · accuracy ${esc(PTP_ACCURACY[a.clock_accuracy] || hex2(a.clock_accuracy))}`
          + ` · source ${esc(PTP_TIME_SOURCE[a.time_source] || hex2(a.time_source))}`
          + ` · steps ${a.steps_removed} · UTC offset ${a.utc_offset}s`;
      } else if (d.v1_grandmaster) {
        const g = d.v1_grandmaster;
        gm = `GM ${esc(g.uuid)} · stratum ${g.stratum} · id ${esc(g.identifier)} · variance ${g.variance}`
          + `${g.preferred ? ' · preferred' : ''}${g.boundary_clock ? ' · boundary clock' : ''}`;
      }
      const aes = d.aes67_compatible === true ? ' <span class="badge badge-ok" title="Sync and Announce rates inside AES67\'s permitted ranges">AES67-compatible</span>'
        : d.aes67_compatible === false ? ' <span class="badge badge-orange">outside AES67 ranges</span>' : '';
      const how = d.inferred_from ? `inferred from ${esc(d.inferred_from)}`
        : d.checks ? `read in full ${d.checks}× (every 100th packet) · ${formatRelativeTime(d.checked_at)}` : '';
      return `<strong>${esc(d.profile)}</strong>${aes}<div class="device-sub">${bits}</div>`
        + (gm ? `<div class="device-sub">${gm}</div>` : '')
        + (how ? `<div class="device-sub" style="opacity:.7">${how}</div>` : '');
    }

    // The clock's time now = what it said + how long ago it said it.
    function ptpNow(t) {
      const elapsedMs = Date.now() - t.received_at_ms;
      const totalNs = BigInt(t.seconds) * 1000000000n + BigInt(t.nanoseconds) + BigInt(Math.round(elapsedMs * 1e6));
      return { secs: totalNs / 1000000000n, ns: Number(totalNs % 1000000000n) };
    }
    function ptpTimeCell(c) {
      const t = (c.detail || {}).time;
      if (!t) return '<small>—</small>';
      const key = escapeAttr(`${c.clock_identity}|${c.domain}|${c.version}`);
      window.__ptpTimes = window.__ptpTimes || {};
      window.__ptpTimes[key] = { t, c };
      return `<code class="ptp-clock xlink" data-ptp="${key}" title="PTP time — click for the breakdown">…</code>`
        + `<div class="device-sub">from ${escapeHtmlSafe(t.from)}</div>`;
    }
    function tickPtpClocks() {
      document.querySelectorAll('.ptp-clock[data-ptp]').forEach(el => {
        const e = (window.__ptpTimes || {})[el.dataset.ptp];
        if (!e) return;
        const n = ptpNow(e.t);
        el.textContent = `${n.secs}.${String(Math.floor(n.ns / 1e6)).padStart(3, '0')} s`;
      });
      const ov = document.getElementById('ptp-time-overlay');
      if (ov && ov.dataset.ptp) fillPtpOverlay(ov.dataset.ptp);
    }
    setInterval(tickPtpClocks, 100);

    // YYYY-MM-DD HH:MM:SS.nnnnnnnnn of a seconds count since 1970-01-01.
    function ymdhms(secs, ns) {
      const d = new Date(Number(secs) * 1000);
      const p = (n, w = 2) => String(n).padStart(w, '0');
      return `${d.getUTCFullYear()}-${p(d.getUTCMonth() + 1)}-${p(d.getUTCDate())} `
        + `${p(d.getUTCHours())}:${p(d.getUTCMinutes())}:${p(d.getUTCSeconds())}.${p(ns, 9)}`;
    }
    function elapsedBreakdown(secs) {
      const s = Number(secs);
      const days = Math.floor(s / 86400), r = s % 86400;
      const p = (n) => String(n).padStart(2, '0');
      return `${days.toLocaleString()} d ${p(Math.floor(r / 3600))}:${p(Math.floor(r % 3600 / 60))}:${p(r % 60)}`;
    }
    function fillPtpOverlay(key) {
      const ov = document.getElementById('ptp-time-overlay');
      const e = (window.__ptpTimes || {})[key];
      if (!ov || !e) return;
      const d = e.c.detail || {};
      const n = ptpNow(e.t);
      const utcOff = d.announce ? d.announce.utc_offset : (d.v1_grandmaster ? d.v1_grandmaster.utc_offset : 0);
      const utcSecs = n.secs - BigInt(utcOff || 0);
      const hostMs = Date.now();
      const clockMs = Number(n.secs) * 1000 + n.ns / 1e6;
      const diff = (clockMs - hostMs) / 1000;
      const diffTxt = Math.abs(diff) < 86400 ? `${diff.toFixed(3)} s` : `${(diff / 86400).toFixed(2)} days`;
      const scale = d.ptp_timescale ? 'PTP timescale (TAI)' : (d.announce ? 'ARB (arbitrary) timescale' : 'timescale not announced');
      ov.querySelector('.ptp-ov-body').innerHTML = `
        <div class="ptp-ov-row"><span>Clock</span><code>${escapeHtmlSafe(e.c.clock_identity)}</code></div>
        <div class="ptp-ov-row"><span>Profile</span><b>${escapeHtmlSafe(d.profile || '—')}</b></div>
        <div class="ptp-ov-row"><span>Counter</span><code>${n.secs}.${String(n.ns).padStart(9, '0')} s</code></div>
        <div class="ptp-ov-row"><span>Since epoch</span><code>${elapsedBreakdown(n.secs)}</code></div>
        <div class="ptp-ov-row"><span>PTP date (${escapeHtmlSafe(scale)})</span><code class="ptp-ov-big">${ymdhms(n.secs, n.ns)}</code></div>
        <div class="ptp-ov-row"><span>UTC (offset ${utcOff || 0} s${d.utc_offset_valid ? ', valid' : ''})</span><code class="ptp-ov-big">${ymdhms(utcSecs, n.ns)}</code></div>
        <div class="ptp-ov-row"><span>This host (UTC)</span><code>${ymdhms(BigInt(Math.floor(hostMs / 1000)), (hostMs % 1000) * 1e6)}</code></div>
        <div class="ptp-ov-row"><span>Clock − host</span><code>${diffTxt}</code></div>
        <div class="ptp-ov-note">Read from a ${escapeHtmlSafe(e.t.from)} ${formatRelativeTime(Math.floor(e.t.received_at_ms / 1000))},
          ticked forward on this page. ${Math.abs(diff) > 3600 ? 'The clock is far from real time — a free-running grandmaster counts from wherever it started.' : ''}</div>`;
    }
    document.addEventListener('click', (ev) => {
      const el = ev.target.closest && ev.target.closest('.ptp-clock[data-ptp]');
      const ov = document.getElementById('ptp-time-overlay');
      if (el && ov) { ov.dataset.ptp = el.dataset.ptp; fillPtpOverlay(el.dataset.ptp); ov.hidden = false; return; }
      if (ov && !ov.hidden && (ev.target === ov || (ev.target.closest && ev.target.closest('.ptp-ov-close')))) { ov.hidden = true; ov.dataset.ptp = ''; }
    });
    document.addEventListener('keydown', (ev) => {
      const ov = document.getElementById('ptp-time-overlay');
      if (ev.key === 'Escape' && ov && !ov.hidden) { ov.hidden = true; ov.dataset.ptp = ''; }
    });

    /* TAB COUNT TRENDS. Every refresh, each tab count is compared with what
       it read last time: up → green ▲, down → red ▼. `a/b` counts (Serial,
       PTP, SAP, plugins) compare the first number, then the second. The arrow
       stays TREND_HOLD_MS after the move, then fades, so it marks a change
       rather than a state. The first reading sets the baseline; no arrows. */
    const TREND_HOLD_MS = 30000;
    const trendPrev = new Map();
    function trendValue(text) {
      return String(text).split('/').map(x => parseFloat(x)).filter(n => !isNaN(n));
    }
    function markTabTrends() {
      const now = Date.now();
      document.querySelectorAll('.tab-count[id]').forEach(el => {
        const cur = trendValue(el.textContent);
        const prev = trendPrev.get(el.id);
        trendPrev.set(el.id, cur);
        let arrow = el.previousElementSibling && el.previousElementSibling.classList.contains('tab-trend')
          ? el.previousElementSibling : null;
        let dir = 0;
        if (prev) {
          for (let i = 0; i < Math.max(cur.length, prev.length) && dir === 0; i++) {
            dir = Math.sign((cur[i] ?? 0) - (prev[i] ?? 0));
          }
        }
        if (dir !== 0) {
          if (!arrow) {
            arrow = document.createElement('span');
            arrow.className = 'tab-trend';
            el.parentNode.insertBefore(arrow, el);
          }
          arrow.textContent = dir > 0 ? '▲' : '▼';
          arrow.className = 'tab-trend ' + (dir > 0 ? 'up' : 'down');
          arrow.title = `${prev.join('/')} → ${cur.join('/')}`;
          arrow.dataset.at = now;
        } else if (arrow && now - Number(arrow.dataset.at || 0) > TREND_HOLD_MS) {
          arrow.classList.add('fade');
        }
      });
    }

    function renderSerial(serial) {
      const portsBody = document.getElementById('serial-ports-body');
      const usbBody = document.getElementById('serial-usb-body');
      if (!portsBody || !usbBody) return;
      const esc = escapeHtmlSafe;
      const dash = '<small>—</small>';
      const or = (v) => (v === null || v === undefined || v === '') ? dash : `<small>${esc(v)}</small>`;
      const line = document.getElementById('serial-scan-line');
      if (!serial || !serial.scans) {
        if (line) line.textContent = ' Not scanned yet.';
        portsBody.innerHTML = `<tr><td colspan="9" class="empty-state">The serial watcher has not reported yet.</td></tr>`;
        usbBody.innerHTML = `<tr><td colspan="9" class="empty-state">No USB devices read yet.</td></tr>`;
        return;
      }
      if (line) line.textContent = ` ${serial.scans} scans; last ${formatRelativeTime(serial.last_scan)}.`;

      const kindBadge = {
        'usb-serial': 'badge-ok', 'usb-cdc-acm': 'badge-ok',
        'onboard-uart': 'badge-muted', 'pci-uart': 'badge-purple', 'platform-uart': 'badge-purple',
      };
      const ports = serial.ports || [];
      portsBody.innerHTML = ports.length === 0
        ? `<tr><td colspan="9" class="empty-state">No serial ports on this machine — plug in a USB-serial adapter.</td></tr>`
        : ports.map(p => {
            const what = [p.manufacturer, p.product].filter(Boolean).join(' ');
            const vidpid = p.vendor_id ? `${p.vendor_id}:${p.product_id || ''}` : null;
            const socket = p.usb_sysfs_id ? `${p.usb_sysfs_id}${p.usb_interface ? ' · ' + p.usb_interface.split(':')[1] : ''}` : null;
            const stable = p.by_id ? p.by_id.split('/').pop() : null;
            const uart = p.uart_type !== null && p.uart_type !== undefined ? ` (type ${p.uart_type})` : '';
            return `
            <tr>
              <td><strong>${esc(p.dev_path)}</strong></td>
              <td><span class="badge ${kindBadge[p.kind] || 'badge-muted'}">${esc(p.kind)}</span><small>${esc(uart)}</small></td>
              <td>${or(p.driver)}</td>
              <td>${what ? esc(what) : dash}</td>
              <td>${vidpid ? `<code>${esc(vidpid)}</code>` : dash}</td>
              <td>${or(p.serial)}</td>
              <td>${or(socket)}</td>
              <td>${stable ? `<code title="${esc(p.by_id)}">${esc(stable)}</code>` : dash}</td>
              <td><small>${formatRelativeTime(p.first_seen)}</small></td>
            </tr>`;
          }).join('');

      const showHubs = document.getElementById('serial-show-hubs');
      const usb = (serial.usb || []).filter(d => (showHubs && showHubs.checked) || !d.is_hub);
      const speed = (m) => typeof m !== 'number' ? dash
        : `<small>${m >= 1000 ? (m / 1000) + ' Gb/s' : m + ' Mb/s'}</small>`;
      usbBody.innerHTML = usb.length === 0
        ? `<tr><td colspan="9" class="empty-state">No USB devices besides hubs.</td></tr>`
        : usb.map(d => {
            const name = [d.manufacturer, d.product].filter(Boolean);
            const title = name.length ? (name[1] && name[0] && name[1].startsWith(name[0]) ? name[1] : name.join(' ')) : d.class_name;
            const depth = d.is_root_hub ? 0 : (d.port_path || '').split('.').length;
            const socket = d.is_root_hub ? `bus ${d.bus}` : `${'&nbsp;&nbsp;'.repeat(depth - 1)}${esc(d.sysfs_id)}`;
            const drivers = [...new Set((d.interfaces || []).map(i => i.driver).filter(Boolean))];
            const ttys = (d.tty_ports || []).map(t => `<span class="badge badge-ok">${esc(t)}</span>`).join(' ');
            /* WHAT IT IS, when it said so. A USB class is only "Application-
               Specific"; the VISA agent asked the box itself, over its usbtmc
               node, and filed the answer under this same vendor:product:serial
               key — so the row says "Spectrum · N9340B", with its links. */
            const inst = usbInstrument(d);
            const ui = usbClaim(d);
            const what = (inst
              ? `<span class="badge badge-accent">${esc(inst.identity.family || 'Instrument')}</span> <small>${esc(inst.identity.model || '')}</small> ${visaLinks(inst.identity, inst.identity.resource || '')}`
              : `<small>${esc(d.class_name)}</small>`)
              + (ui ? ` <a class="ui-link" href="${esc(windowUrl(ui.display, { usb: d.key }))}" target="_blank" rel="noopener" title="${esc(ui.display.name)} is the interface for this ${esc(title)} (its display.json claims ${esc(ui.claim)})">${esc(ui.display.icon)} ${esc(ui.display.name)} ↗</a>` : '');
            return `
            <tr>
              <td><code>${socket}</code></td>
              <td>${d.is_hub ? '🔀 ' : ''}${esc(title)}</td>
              <td>${what}</td>
              <td><code>${esc(d.vendor_id)}:${esc(d.product_id)}</code></td>
              <td>${or(d.is_root_hub ? null : d.serial)}</td>
              <td>${speed(d.speed_mbps)}</td>
              <td>${drivers.length ? `<small>${drivers.map(esc).join(', ')}</small>` : dash}</td>
              <td>${ttys || dash}</td>
              <td><small>${formatRelativeTime(d.first_seen)}</small></td>
            </tr>`;
          }).join('');
    }

    /* The identified VISA instrument behind one USB device, if the agent found
       one: matched on `vendor:product:serial`, the key both tables share. */
    function usbInstrument(d) {
      const key = String(d.key || '').toLowerCase();
      if (!key) return null;
      return (currentData.roster || []).find(r => r.identity
        && /^USB/i.test(r.identity.resource || '')
        && String(r.address || '').toLowerCase() === key) || null;
    }

