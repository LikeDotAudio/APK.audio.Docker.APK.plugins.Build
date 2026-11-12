// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   the VISA tab, the IP / MAC / vendor tabs, the device card and console.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    function renderVisa() {
      if (!currentData) return;
      refreshQualified();
      const tbody = document.getElementById('visa-table-body');
      if (!tbody) return;
      const instruments = (currentData.roster || [])
        .filter(d => d.identity)
        .map(d => ({ device: d, id: d.identity }));

      const unreached = visaUnreached(instruments);
      if (instruments.length === 0 && unreached.length === 0) {
        tbody.innerHTML = `<tr><td colspan="13" class="empty-state">No instrument has answered *IDN? yet.</td></tr>`;
        return;
      }

      tbody.innerHTML = instruments.map(({ device, id }) => {
        const res = id.resource || '';
        let transport = 'VXI-11';
        let tclass = 'badge-accent';
        // `gpib7,30,1` is a SECONDARY address — one slot of a frame.
        const gpib = /::((?:g|h)pib\d*,\d+(?:,\d+)?)::INSTR/i.exec(res);
        if (gpib) { transport = `GPIB · ${gpib[1]}`; tclass = 'badge-purple'; }
        else if (/::SOCKET$/i.test(res)) { transport = 'SCPI socket'; tclass = 'badge-orange'; }
        else if (/^ASRL/i.test(res)) { transport = 'Serial'; tclass = 'badge-ok'; }
        else if (/^USB/i.test(res)) { transport = 'USB'; tclass = 'badge-ok'; }
        /* A serial instrument's address is the port on THIS machine; it is not
           an IP and has no row on the IP tab to link to. */
        const where = /^(ASRL|USB)/i.test(res)
          ? `<code>${/^USB/i.test(res) ? 'USB ' : ''}${escapeHtmlSafe(device.address)}</code>`
          : `${linkIp(device.address)}${device.mac ? ' · ' + linkMac(device.mac) : ''}`;

        const online = device.is_online;
        /* LISTED IS KINDA, NOT ONLINE (owner, 2026-11-05: a pulled 66000A
           module read Online on the gateway's word). A gateway listing says
           SOMETHING holds the address; only *IDN? says who. A DECLARED row is
           a person's word laid over that — still not an answer. */
        const listed = id.status === 'listed' || id.status === 'declared';
        const decl = id.declared || null;
        /* ONLINE ▸ OPENS THE DEVICE WINDOW (ROAD-3746): the one interface for
           this box — the OS device window by serial (MAC when it has none),
           every control driving the instrument through KOMAND. */
        /* A serial-less unit (the serial 34401As answer serial "0"; the 66000A
           modules and 6060Bs have none) is filed by where it is plugged in: its
           own VISA resource. Never the MAC — behind a GPIB gateway that is the
           gateway's, the same for every unit on its bus. */
        const realSerial = id.serial && !/^0*$/.test(String(id.serial).trim()) ? id.serial : '';
        const padWho = realSerial || res || device.mac || '';
        const pad = online ? consoleUrl(padWho) : '';
        /* PROVEN BY EAR (owner, 2026-11-12): a listen-only unit answers
           nothing, so the person's ear is its only proof — see earCell. */
        const ear = id.ear || null;
        const earProven = !!(ear && ear.proven_at && ear.check && ear.check.answer === 'heard');
        const statusBadge = earProven
          ? `<span class="badge badge-ok" title="${escapeAttr(ear.check.question || '')} — a person said Yes. That is this unit's proof until its next connect, which asks again."><span class="pulse-dot"></span> Proven by ear · ${escapeHtmlSafe(earClock(ear.proven_at))}</span>`
          : listed && !online
          ? `<span class="badge badge-dying" title="Listed on its gateway's bus find inside the last 5 minutes, and it has not answered *IDN?. Not verified: it goes when the listing goes.">${id.status === 'declared' ? 'Declared · not answering' : 'Listed · not answering'}</span>`
          : !online
          ? `<span class="badge badge-offline">Offline</span>`
          : pad
            ? `<a class="badge badge-ok run-pad" href="${escapeAttr(pad)}" data-who="${escapeAttr(padWho)}" target="_blank" rel="noopener" title="Open this ${escapeHtmlSafe(id.model)}'s device window, live"><span class="pulse-dot"></span> Online ▸</a>`
            : `<span class="badge badge-ok"><span class="pulse-dot"></span> Online</span>`;

        const unknown = id.make === 'Unknown' && !id.raw_idn;
        /* A person's word on this place: who said it, and whether anyone has
           looked and agreed. A declared row with no confirmation offers OK. */
        const declSub = decl
          ? `<div class="device-sub" title="${escapeAttr(decl.note || '')}">📜 declared${decl.model ? ' ' + escapeHtmlSafe(decl.model) : ''}${decl.tag ? ' · ' + escapeHtmlSafe(decl.tag) : ''} by ${escapeHtmlSafe(decl.declared_by || '?')}${decl.confirmed_by ? ' · ✔ ' + escapeHtmlSafe(decl.confirmed_by) : ''}</div>`
          : '';
        const declActions = (unknown && !decl)
          ? `<br><button class="btn btn-declare" data-locator="${escapeAttr(res)}" title="Say what this is — written into the Rosetta Stone override (declared.json)">Declare…</button>`
          : (decl && !decl.confirmed_by)
          ? `<br><button class="btn btn-got-it" data-locator="${escapeAttr(decl.locator || res)}" title="You looked: this is the declared ${escapeAttr(decl.model || '')}. Written into declared.json (confirmed_by/at).">OK, got it</button>`
          : '';
        let familyClass = unknown ? 'badge-dying' : 'badge-accent';
        if (id.family === 'Scope') familyClass = 'badge-purple';
        else if (id.family === 'Generator') familyClass = 'badge-orange';
        else if (id.family === 'PowerSupply') familyClass = 'badge-ok';

        /* The instrument's row is its ONLY row — the Devices tab leaves it out —
           so whatever else was heard at its address (a PTP clock, a Dante
           card in the same frame) is drawn here or nowhere. The VISA service
           itself is the resource column already. */
        const heard = (device.services || []).filter(s => s.wire !== 'visa').map(linkWire).join(' ');

        const raw = id.raw_idn || '';
        const rawShort = raw.length > 40 ? raw.slice(0, 40) + '…' : raw;
        /* *LRN? — THE SELF-DESCRIPTION (owner, 2026-11-12): asked once after
           *IDN?, every setting the unit holds as the headers that set it. Click
           copies it whole; hover shows it a setting a line. A refusal is said
           too, and why — it is never asked again. */
        const lrn = id.learn_status === 'learned'
          ? `<div class="device-sub copyable" onclick="copyToClipboard(${escapeAttr(JSON.stringify(id.learn || ''))})" title="${escapeAttr((id.learn || '').split(';').join('\n'))}">📖 *LRN? · ${(id.learn || '').split(';').length} settings${id.learn_truncated ? ' (cut)' : ''} · ${formatRelativeTime(id.learn_at)}</div>`
          : id.learn_status === 'refused'
          ? `<div class="device-sub" title="${escapeAttr(id.learn_refused_because || '')}">📕 no *LRN?</div>`
          : '';

        return `
          <tr>
            <td>${statusBadge}${earCell(ear, res)}</td>
            <td>${unknown
                  ? `${linkDevice(device, '❔ Unknown')}<div class="device-sub" title="The gateway lists something at this bus address; it has not answered *IDN?. Asked again every 10 minutes.">listed on the bus · no *IDN? answer</div>`
                  : linkDevice(device, `${id.make} ${id.model}`)}${declSub}<div class="device-sub">${where}</div></td>
            <td><span class="badge ${familyClass}">${escapeHtmlSafe(id.family || 'Instrument')}</span></td>
            <td><span class="badge ${tclass}">${escapeHtmlSafe(transport)}</span></td>
            <td><code class="copyable" onclick="copyToClipboard('${res}')" title="Click to copy the VISA resource string">${escapeHtmlSafe(res)}</code></td>
            <td><code>${escapeHtmlSafe(id.serial || '—')}</code></td>
            <td>${escapeHtmlSafe(id.firmware || '—')}</td>
            <td title="${escapeHtmlSafe(raw)}"><small>${escapeHtmlSafe(rawShort || '—')}</small>${lrn}</td>
            <td>${heard || '<small>—</small>'}</td>
            <td>${qualifiedCell(id, res)}</td>
            <td><small>${formatRelativeTime(device.last_seen)}</small></td>
            <td>${visaLinks(id, res)}</td>
            <td><button class="btn visa-refresh-btn" data-id="${escapeAttr(id.id)}"
                  ${VISA_REFRESHING.has(id.id) ? 'disabled' : ''}
                  title="${/^ASRL/i.test(res) ? 'Ask the VISA agent to ask this serial instrument *IDN? now' : 'Ask this instrument *IDN? now'}">${VISA_REFRESHING.has(id.id) ? '⏳' : '🔄'}</button>${declActions}</td>
          </tr>`;
      }).join('') + unreached.map(device => `
          <tr>
            <td><span class="badge badge-dying" title="Answers ping; answers no VISA port (VXI-11 or SCPI socket)">Not VISA</span></td>
            <td>${linkDevice(device, device.vendor || device.name || device.address)}<div class="device-sub">${linkIp(device.address)}${device.mac ? ' · ' + linkMac(device.mac) : ''}</div></td>
            <td><small>—</small></td>
            <td><span class="badge badge-dying">LAN · no VISA</span></td>
            <td colspan="6"><small title="Its MAC prefix is one an instrument or gateway answering VISA on this bench already carries, so it is very likely test gear — but nothing on it answered the VISA sweep. Check its LAN/IO settings or power-cycle it.">Same maker as the VISA gear here (MAC ${escapeHtmlSafe(ouiOf(device.mac))}), but it answers no VISA port — only seen by ${escapeHtmlSafe((device.services || []).map(s => s.wire).join(', ') || 'the network')}.</small></td>
            <td><small>${formatRelativeTime(device.last_seen)}</small></td>
            <td><small>—</small></td>
            <td></td>
          </tr>`).join('');
    }

    /* ── SEEN ON THE LAN, NOT REACHABLE BY VISA. A box can answer ping and
       still offer no VISA port at all (44.44.44.160: telnet only, a VxWorks
       login), so the sweep never makes it a candidate and it simply was not
       in this table. It is listed here, with the reason, when its MAC prefix
       is one a VISA instrument or gateway on THIS bench already carries —
       learned from the rows above, never from a list of makers written here. */
    function ouiOf(mac) {
      return String(mac || '').toLowerCase().split(/[:-]/).slice(0, 3).join(':');
    }
    function visaUnreached(instruments) {
      const ouis = new Set(instruments.map(({ device }) => ouiOf(device.mac)).filter(o => o.length === 8));
      const visaHosts = new Set(instruments.map(({ device }) => device.address).filter(Boolean));
      return (currentData.roster || []).filter(d =>
        !d.identity && d.is_online && d.address && !visaHosts.has(d.address)
        && ouis.has(ouiOf(d.mac)));
    }

    function matches(term, parts) {
      return !term || parts.filter(Boolean).join(' ').toLowerCase().includes(term);
    }

    /* ── 🌐 ONE ROW PER (ADDRESS, DEVICE). Usually one device per address; two
       when a box left and another took its lease, and the table says which of
       them holds it now. */
    function renderIps() {
      const tbody = document.getElementById('ips-table-body');
      if (!tbody || !currentData) return;
      const term = (document.getElementById('ip-search').value || '').trim().toLowerCase();
      const rows = [];
      for (const [ip, list] of IDX.byIp) {
        for (const d of list) {
          if (!matches(term, [ip, d.name, d.mac, d.vendor, d.hostname])) continue;
          const here = (d.services || []).filter(s => (s.address || d.address) === ip);
          const current = d.address === ip && d.address_current;
          rows.push(`
            <tr>
              <td>${statusBadge(d)}</td>
              <td>${linkIp(ip)}${current ? '' : ' <small title="evidence was heard from here, but the device is not verified here now">(was)</small>'}</td>
              <td>${linkDevice(d)}</td>
              <td>${linkMac(d.mac)}</td>
              <td>${linkVendor(d.vendor)}</td>
              <td>${d.hostname ? escapeHtmlSafe(d.hostname) : '<small>—</small>'}</td>
              <td>${here.map(linkWire).join(' ') || '<small>—</small>'}</td>
              <td><small>${formatRelativeTime(Math.max(0, ...here.map(s => s.last_seen)) || d.last_seen)}</small></td>
            </tr>`);
        }
      }
      tbody.innerHTML = rows.join('') ||
        `<tr><td colspan="8" class="empty-state">${term ? 'No address matches the filter.' : 'No addresses heard yet.'}</td></tr>`;
    }

    function renderMacs() {
      const tbody = document.getElementById('macs-table-body');
      if (!tbody || !currentData) return;
      const term = (document.getElementById('mac-search').value || '').trim().toLowerCase();
      const rows = [...IDX.byMac.values()]
        .filter(d => matches(term, [d.mac, (d.mac || '').replace(/:/g, ''), d.name, d.vendor, d.hostname, ...(d.addresses || [])]))
        .map(d => `
          <tr>
            <td>${statusBadge(d)}</td>
            <td>${linkMac(d.mac)}</td>
            <td>${linkDevice(d)}</td>
            <td>${linkVendor(d.vendor)}</td>
            <td>${(d.addresses || [d.address]).map(ip => linkIp(ip)).join(' ')}</td>
            <td>${(d.services || []).map(linkWire).join(' ') || '<small>—</small>'}</td>
            <td><small>${formatRelativeTime(d.last_seen)}</small></td>
          </tr>`);
      tbody.innerHTML = rows.join('') ||
        `<tr><td colspan="7" class="empty-state">${term ? 'No MAC matches the filter.' : 'No MAC established yet.'}</td></tr>`;
    }

    function renderVendors() {
      const tbody = document.getElementById('vendors-table-body');
      if (!tbody || !currentData) return;
      const term = (document.getElementById('vendor-search').value || '').trim().toLowerCase();
      const groups = [...IDX.byVendor.entries()]
        .filter(([v, list]) => matches(term, [v, ...list.flatMap(d => [d.name, d.address, d.mac])]))
        .sort((a, b) => (a[0] === 'Unknown') - (b[0] === 'Unknown') || b[1].length - a[1].length || a[0].localeCompare(b[0]));
      tbody.innerHTML = groups.map(([v, list]) => `
          <tr>
            <td>${v === 'Unknown' ? '<small>Unknown (no OUI match / randomised MAC)</small>' : linkVendor(v)}</td>
            <td>${list.length}</td>
            <td>${list.filter(d => d.is_online).length}</td>
            <td><div class="card-peers">${list.map(d =>
              `<span class="svc-chip xlink xl-dev" data-dev="${escapeAttr(d.key)}" title="${escapeAttr(d.address)}${d.mac ? ' · ' + escapeAttr(d.mac) : ''}">${d.is_online ? '●' : '○'} ${escapeHtmlSafe(d.name)}</span>`).join('')}</div></td>
          </tr>`).join('') ||
        `<tr><td colspan="4" class="empty-state">${term ? 'No vendor matches the filter.' : 'No vendors known yet.'}</td></tr>`;
    }

    /* ── 🪪 THE CARD. The roster row says WHICH box; this then pulls every raw
       observation that names its MAC or one of its addresses out of the
       per-wire lists, so the card holds the detail those tabs hold — the PTP
       role, the Dante channel counts and routes, the SAP sessions, the round
       trip, the graveyard — for this one device. */
    function renderDeviceCard() {
      const card = document.getElementById('device-card');
      const body = document.getElementById('device-card-body');
      const key = cardKey();
      if (!card || !body || !key || !currentData) return;
      const d = IDX.byKey.get(key);
      renderDeviceConsole(d);
      if (!d) {
        body.innerHTML = `
          <div class="card-head"><h3 class="card-title">Device not on the roster</h3>
            <button class="card-close" onclick="closeDevice()">✕ Close</button></div>
          <p class="card-empty">Nothing live answers to <code>${escapeHtmlSafe(key)}</code> now. It may have died — see the
            <a class="xlink" data-tab="tab-graveyard">Graveyard</a>.</p>`;
        return;
      }
      const ips = new Set(d.addresses && d.addresses.length ? d.addresses : [d.address]);
      const mac = macKey(d.mac);
      const mine = (ip, m) => (mac && m && macKey(m) === mac) || (!(mac && m) && ips.has(ip));
      const data = currentData;

      const pings = (data.ping_hosts || []).filter(e => e.host && mine(e.host.ip, e.host.mac));
      const mdns = (data.mdns_services || []).filter(m => ips.has(m.source_ip));
      const ptp = (data.ptp_clocks || []).filter(c => mine(c.source_ip, eui64ToMac(c.clock_identity)));
      const sap = (data.sap_sessions || []).filter(s => ips.has(s.source_ip));
      const dante = ((data.dante || {}).devices || []).filter(x => mine(x.address, x.mac));
      const danteNames = new Set(dante.map(x => x.name));
      const routes = ((data.dante || {}).routing || [])
        .filter(r => r.category !== 'none' && (danteNames.has(r.rx_device) || danteNames.has(r.tx_device)));
      const deaths = (data.deaths || []).filter(x => ips.has(x.ip));
      const events = (data.events || []).filter(e => [...ips].some(ip => (e.summary || '').includes(ip))).slice(0, 15);
      const id = d.identity;

      const section = (title, count, body) => `
        <div class="card-section"><h4>${title}${count != null ? ` · ${count}` : ''}</h4>${body}</div>`;
      const table = (heads, rows) => rows.length
        ? `${APKTable.markup({ id: 'disc-card-' + d.key + '-' + heads.join('-'), head: `<tr>${heads.map(h => `<th>${h}</th>`).join('')}</tr>`, body: `${rows.join('')}` })}`
        : '';

      const peers = (list) => list.filter(p => p.key !== d.key);
      const sameVendor = d.vendor ? peers(IDX.byVendor.get(vendorOf(d)) || []) : [];
      const sameIp = peers([...ips].flatMap(ip => IDX.byIp.get(ip) || []))
        .filter((p, i, a) => a.findIndex(q => q.key === p.key) === i);

      const parts = [];
      parts.push(`
        <div class="card-head">
          <div>
            <h3 class="card-title">${escapeHtmlSafe(d.name)}</h3>
            <div class="card-sub">${statusBadge(d)} &nbsp;${escapeHtmlSafe(d.key)}</div>
          </div>
          <button class="card-close" onclick="closeDevice()" title="Esc">✕ Close</button>
        </div>
        <dl class="card-grid">
          <dt>Vendor</dt><dd>${linkVendor(d.vendor)}</dd>
          <dt>MAC</dt><dd>${linkMac(d.mac)}</dd>
          <dt>Address${ips.size > 1 ? 'es' : ''}</dt><dd>${[...ips].map(ip => linkIp(ip) +
              (ip === d.address ? (d.address_current ? ' <small>(current)</small>' : ' <small>(last known)</small>') : ' <small>(was)</small>')).join('<br>')}</dd>
          <dt>Hostname</dt><dd>${d.hostname ? escapeHtmlSafe(d.hostname) : '<small>—</small>'}</dd>
          ${id ? `<dt>Make / Model</dt><dd><strong>${escapeHtmlSafe(id.make)}</strong> ${escapeHtmlSafe(id.model)}</dd>
                  <dt>Serial</dt><dd><code>${escapeHtmlSafe(id.serial || '—')}</code></dd>
                  <dt>Firmware</dt><dd>${escapeHtmlSafe(id.firmware || '—')}</dd>
                  <dt>VISA resource</dt><dd><code class="copyable" data-copy="${escapeAttr(id.resource)}" onclick="copyToClipboard(this.dataset.copy)" title="Click to copy">${escapeHtmlSafe(id.resource)}</code></dd>` : ''}
          ${dante[0] && dante[0].manufacturer ? `<dt>Dante says</dt><dd>${escapeHtmlSafe([dante[0].manufacturer, dante[0].model].filter(Boolean).join(' '))}</dd>` : ''}
          <dt>First seen</dt><dd>${formatRelativeTime(d.first_seen)}</dd>
          <dt>Last seen</dt><dd>${formatRelativeTime(d.last_seen)}</dd>
          <dt>Heard on</dt><dd>${(d.services || []).map(linkWire).join(' ') || '<small>—</small>'}</dd>
        </dl>`);

      if (pings.length) parts.push(section('🏓 Ping', pings.length, table(
        ['Address', 'MAC', 'Vendor', 'Round trip', 'Liveness', 'Last heard'],
        pings.map(e => `<tr><td>${linkIp(e.host.ip)}</td><td>${linkMac(e.host.mac)}</td><td>${linkVendor(e.host.vendor)}</td>
          <td>${typeof e.host.rtt_ms === 'number' ? e.host.rtt_ms.toFixed(1) + ' ms' : 'ARP only'}</td>
          <td>${livenessCell(e)}</td><td><small>${formatRelativeTime(e.last_seen)}</small></td></tr>`))));

      if (dante.length) parts.push(section('🎛 Dante', dante.length, table(
        ['Name', 'TX / RX', 'Rate', 'Clock', 'Subscriptions', 'Flows'],
        dante.map(x => {
          const sub = x.subscriptions || {};
          return `<tr><td><strong>${escapeHtmlSafe(x.name)}</strong></td><td>${x.tx_count} / ${x.rx_count}</td>
            <td>${x.sample_rate ? (x.sample_rate / 1000).toFixed(1) + ' kHz' : '—'}${x.encoding ? ` · ${x.encoding}-bit` : ''}</td>
            <td>${escapeHtmlSafe(x.clock_role || '—')}${x.clock_locked === true ? ' 🔒' : x.clock_locked === false ? ' ⚠️' : ''}</td>
            <td>${sub.total ? `${sub.connected}/${sub.total} connected` : '—'}</td>
            <td>${x.flow_count || 0}</td></tr>`;
        })) + (routes.length ? table(['Receiver', '', 'Source', 'Status'],
          routes.slice(0, 64).map(r => `<tr>
            <td>${danteNames.has(r.rx_device) ? '' : danteLink(r.rx_device) + ' · '}<code>${r.rx_channel}</code> ${escapeHtmlSafe(r.rx_channel_name)}</td>
            <td>←</td>
            <td>${escapeHtmlSafe(r.tx_channel_name)}@${danteNames.has(r.tx_device) ? `<strong>${escapeHtmlSafe(r.tx_device)}</strong>` : danteLink(r.tx_device)}</td>
            <td><small>${escapeHtmlSafe(r.status)}</small></td></tr>`)) : '')));

      if (ptp.length) parts.push(section('⏱ PTP clocks', ptp.length, table(
        ['Clock identity', 'Domain', 'Role', 'From', 'Liveness'],
        ptp.map(c => `<tr><td><code>${escapeHtmlSafe(c.clock_identity)}</code></td><td>${c.domain}</td>
          <td>${escapeHtmlSafe(c.role || '—')}</td><td>${linkIp(c.source_ip, { port: c.port })}</td><td>${livenessCell(c)}</td></tr>`))));

      if (mdns.length) parts.push(section('📻 mDNS services', mdns.length, table(
        ['Name', 'Service type', 'Plugin', 'From', 'Liveness'],
        mdns.map(m => `<tr><td>${escapeHtmlSafe(m.device_name)}</td><td><code>${escapeHtmlSafe(m.service_type)}</code></td>
          <td><span class="badge badge-accent">${escapeHtmlSafe(m.plugin_token)}</span></td><td>${linkIp(m.source_ip)}</td><td>${livenessCell(m)}</td></tr>`))));

      if (sap.length) parts.push(section('🎚 SAP sessions', sap.length, table(
        ['Session', 'From', 'SDP', 'Liveness'],
        sap.map(s => `<tr><td>${escapeHtmlSafe(s.session_name)}</td><td>${linkIp(s.source_ip)}</td>
          <td><small>${escapeHtmlSafe((s.payload_preview || '').substring(0, 50))}</small></td><td>${livenessCell(s)}</td></tr>`))));

      if (sameIp.length) parts.push(section('🔀 Also seen at these addresses', sameIp.length,
        `<div class="card-peers">${sameIp.map(p => `<span class="svc-chip">${linkDevice(p)} ${p.mac ? '· ' + escapeHtmlSafe(p.mac) : ''}</span>`).join('')}</div>`));

      if (sameVendor.length) parts.push(section(`🏭 More from ${escapeHtmlSafe(d.vendor)}`, sameVendor.length,
        `<div class="card-peers">${sameVendor.map(p => `<span class="svc-chip xlink xl-dev" data-dev="${escapeAttr(p.key)}">${p.is_online ? '●' : '○'} ${escapeHtmlSafe(p.name)} · ${escapeHtmlSafe(p.address)}</span>`).join('')}</div>`));

      if (deaths.length) parts.push(section('💀 Deaths at its addresses', deaths.length, table(
        ['What', 'Kind', 'Died', 'Why'],
        deaths.map(x => `<tr><td>${escapeHtmlSafe(x.label || x.id)}</td><td>${escapeHtmlSafe(x.kind)}</td>
          <td><small>${formatRelativeTime(x.died_at)}</small></td><td><small>${escapeHtmlSafe(x.reason)}</small></td></tr>`))));

      if (events.length) parts.push(section('📋 Recent activity', events.length, events.map(e => `
        <div class="log-item"><div class="log-time">${e.iso_time ? e.iso_time.split('T')[1].replace('Z', '') : ''}</div>
          <div style="min-width: 70px;"><span class="badge badge-muted">${escapeHtmlSafe(e.protocol)}</span></div>
          <div class="log-desc">${escapeHtmlSafe(e.summary)}</div></div>`).join('')));

      // Keep the reader's place: the card is rebuilt on every poll.
      const scroll = card.scrollTop;
      body.innerHTML = parts.join('');
      card.scrollTop = scroll;
    }

    /* ── 🎛 THE CONSOLE. The box's own GUI — the panel it presents on the bus,
       drawn by the OS shell — framed inside its card: `?solo=Device_Consoles&
       device=<serial or MAC>` on the OS (this page's own `../index.html` when the
       OS serves it, else the engine's `os_url`). Identity is the serial or MAC,
       never the address. Loaded when asked (a whole shell boots in it) and kept
       across polls; another device, or closing the card, drops it. */
    function consoleUrl(who) {
      if (!who) return '';
      const inOs = /\/APK(:|%3A)OS\//i.test(location.pathname);
      const base = inOs ? new URL('../index.html', location.href).href
        : ((currentData && currentData.os_url) ? currentData.os_url.replace('{host}', location.hostname) + '/APK%3AOS/index.html' : '');
      return base ? `${base}?solo=Device_Consoles&device=${encodeURIComponent(who)}` : '';
    }
    function renderDeviceConsole(d) {
      const pane = document.getElementById('device-console');
      if (!pane) return;
      const who = d ? ((d.identity && d.identity.serial) || d.mac || '') : '';
      const url = consoleUrl(who);
      if (!url) { pane.hidden = true; pane.innerHTML = ''; pane.dataset.who = ''; return; }
      if (pane.dataset.who === who) return;           // same box: leave the console alone
      pane.dataset.who = who;
      pane.hidden = false;
      pane.innerHTML = `<h4>🎛 Console</h4>
        <div class="console-bar"><span>Its own GUI, as it presents it on the bus — by ${d.identity && d.identity.serial ? 'serial' : 'MAC'} <code>${escapeHtmlSafe(who)}</code>.</span>
          <button type="button" class="console-open">▶ Open the console here</button>
          <a href="${escapeAttr(url)}" target="_blank" rel="noopener">Its own window ↗</a></div>`;
      pane.querySelector('.console-open').onclick = (ev) => {
        const frame = document.createElement('iframe');
        frame.title = 'Device console';
        frame.src = url;
        ev.currentTarget.replaceWith(Object.assign(document.createElement('span'), { textContent: 'a box with no panel on the bus says so below' }));
        pane.appendChild(frame);
      };
    }

    /* A Dante device name (as the routing matrix spells it) → its roster row. */
    function danteLink(name) {
      const x = ((currentData && currentData.dante || {}).devices || []).find(v => v.name === name);
      const d = x && ((x.mac && IDX.byMac.get(macKey(x.mac))) || deviceForIp(x.address));
      return d ? linkDevice(d, name) : escapeHtmlSafe(name);
    }


    /* ── DID YOU HEAR IT? (owner, 2026-11-12: "the card asks once per connect").
       A declared listen-only unit (the HP 3235) answers no query; on connect
       the VISA agent sends it its on-connect command (OPEN 000-999: every relay
       clicks) and, written without error, its document asks. The row asks it
       here — on the card, never a popup: nothing asks unless asked. Yes / No
       is said ONCE, live, through the engine (POST /api/visa/ear-proof →
       <device>/EarProof); the agent owns the verdict and the row follows it. */
    const EAR_SENT = new Set();
    function earClock(secs) {
      const t = new Date(Number(secs) * 1000);
      return isNaN(t) ? '?' : t.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    }
    function earCell(ear, res) {
      const check = ear && ear.check;
      if (!check) return '';
      if (check.answer === 'not heard') {
        return `<div class="device-sub ear-not-heard" title="${escapeAttr(check.question || '')} — a person said No. It stays declared, not answering; the next connect asks again.">🔇 Not heard · ${escapeHtmlSafe(earClock(check.answered_at))}</div>`;
      }
      if (check.answer) return '';
      const key = `${res}@${check.asked_at}`;
      const sent = EAR_SENT.has(key) ? 'disabled' : '';
      const btn = (heard, label) => `<button class="btn btn-ear" data-heard="${heard}" data-resource="${escapeAttr(res)}" data-asked="${escapeAttr(String(check.asked_at || ''))}" ${sent}>${label}</button>`;
      return `<div class="device-sub ear-ask" title="Asked ${escapeAttr(earClock(check.asked_at))}, after ${escapeAttr(check.command || 'its on-connect command')} was written">🔊 ${escapeHtmlSafe(check.question || 'Did you hear it?')} ${btn('yes', 'Yes')} ${btn('no', 'No')}</div>`;
    }
    document.addEventListener('click', async (ev) => {
      const button = ev.target.closest('.btn-ear');
      if (!button) return;
      const key = `${button.dataset.resource}@${button.dataset.asked}`;
      if (EAR_SENT.has(key)) return;
      if (isSnapshotMode) { showToast('Live engine not connected (viewing published bench snapshot)'); return; }
      EAR_SENT.add(key);
      button.parentElement.querySelectorAll('.btn-ear').forEach(b => { b.disabled = true; });
      try {
        const response = await fetch(getApiEndpoint('visa/ear-proof'), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ resource: button.dataset.resource, heard: button.dataset.heard, asked_at: button.dataset.asked }),
        });
        const result = await response.json();
        if (!result.sent) EAR_SENT.delete(key);
        showToast(result.note || (result.sent ? 'Answered.' : 'Not sent.'));
      } catch (err) {
        EAR_SENT.delete(key);
        showToast(`The engine did not answer: ${err.message || err}`);
      } finally {
        setTimeout(fetchStatus, 500);
      }
    });
