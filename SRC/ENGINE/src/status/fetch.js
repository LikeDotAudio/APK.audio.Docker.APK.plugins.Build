// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   the API base, sweep, auto refresh, fetchStatus and updateUI.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    let liveApiBase = null;
    let isSnapshotMode = false;

    function getApiEndpoint(subpath) {
      if (liveApiBase !== null) {
        return liveApiBase ? `${liveApiBase}/api/${subpath}` : `api/${subpath}`;
      }
      return `/discovery/api/${subpath}`;
    }

    /* ⬇ Export .ifc (IFC-CORE-DELTAS network-discovery-1/7): the site model, as a download. The BIM
       server builds it (GET /api/bim/site.ifc: the bench plus every identified registry device this
       engine discovered); the page parses no IFC. Same origin through the gateway (/discovery/, the OS
       window); ?bim=<api> names another BIM API, as the editors take it. */
    function bimApiBase() {
      try {
        const fromUrl = new URLSearchParams(location.search).get('bim');
        if (fromUrl) return fromUrl.replace(/\/$/, '');
      } catch (_) { /* no query */ }
      return '/api/bim';
    }

    /* ── 📋 ALL DEVICES. Device Consoles opened bare opens on its list
       (OS/Apps/Frames/device-window). Framed by the OS (same origin), the
       shell launches it as a window; standalone, the solo door in a new tab. */
    function openAllDevices() {
      try {
        const shell = window.parent !== window && window.parent.OS;
        const app = shell && (shell.appDatabase || []).find(a => a.id === 'Device_Consoles');
        if (app && typeof shell.launchApp === 'function') { shell.launchApp(app); return; }
      } catch (_) { /* another origin: fall through to the solo door */ }
      const url = windowUrl({ id: 'Device_Consoles' });
      if (url) window.open(url, '_blank', 'noopener');
      else alert('No OS to open Device Consoles on: the engine has no os_url.');
    }

    async function exportSiteIfc() {
      const url = `${bimApiBase()}/site.ifc`;
      try {
        const res = await fetch(url, { cache: 'no-store' });
        if (!res.ok) throw new Error(`${url} answered ${res.status}`);
        const text = await res.text();
        const href = URL.createObjectURL(new Blob([text], { type: 'model/step' }));
        const a = Object.assign(document.createElement('a'), { href, download: 'site.ifc' });
        document.body.appendChild(a); a.click(); a.remove();
        setTimeout(() => URL.revokeObjectURL(href), 1000);
        showToast(`site.ifc exported (${Math.round(text.length / 1024)} KB)`);
      } catch (err) {
        showToast(`site.ifc not exported: ${err.message || err}. The BIM server (DATABASE.server.BIM) answers /api/bim through the gateway; on :8120 alone pass ?bim=<its /api/bim>.`);
      }
    }

    function triggerSweep() {
      const btn = document.getElementById('btn-sweep');
      const label = document.getElementById('sweep-btn-label');
      label.textContent = 'Triggering Sweep...';
      btn.disabled = true;

      if (isSnapshotMode) {
        showToast('Live engine not connected (viewing published bench snapshot)');
        label.textContent = 'Sweep Network Now';
        btn.disabled = false;
        return;
      }

      fetch(getApiEndpoint('scan'), { method: 'POST' })
        .then(r => r.json())
        .then(data => {
          showToast('Active network sweep initiated!');
          label.textContent = 'Sweeping...';
          fetchStatus();
          setTimeout(() => {
            btn.disabled = false;
            label.textContent = 'Sweep Network Now';
          }, 3000);
        })
        .catch(err => {
          showToast('Failed to trigger sweep: ' + (err.message || err));
          btn.disabled = false;
          label.textContent = 'Sweep Network Now';
        });
    }

    function toggleAutoRefresh() {
      autoRefresh = !autoRefresh;
      const label = document.getElementById('refresh-label');
      const btn = document.getElementById('btn-refresh-toggle');
      if (autoRefresh) {
        label.textContent = isSnapshotMode ? 'Auto-Refresh: ON (Snapshot)' : 'Auto-Refresh: ON (3s)';
        btn.classList.add('btn-accent');
        startRefreshLoop();
      } else {
        label.textContent = 'Auto-Refresh: PAUSED';
        btn.classList.remove('btn-accent');
        clearInterval(refreshTimer);
      }
    }

    async function fetchStatus() {
      const candidates = [];
      if (liveApiBase !== null) {
        candidates.push(liveApiBase ? `${liveApiBase}/api/status` : 'api/status');
      } else {
        if (location.pathname.startsWith('/discovery')) {
          candidates.push('api/status');
        }
        candidates.push('/discovery/api/status');
        if (location.hostname === 'localhost' || location.hostname === '127.0.0.1' || location.hostname.endsWith('.local')) {
          candidates.push('http://127.0.0.1:8120/api/status');
          candidates.push(`http://${location.hostname}:8120/api/status`);
        }
        candidates.push('./discovery-status.json');
      }

      let data = null;
      let succeededUrl = null;

      for (const url of candidates) {
        try {
          const controller = new AbortController();
          const timer = setTimeout(() => controller.abort(), 2500);
          const res = await fetch(url, { signal: controller.signal });
          clearTimeout(timer);
          if (res.ok) {
            const parsed = await res.json();
            if (parsed && (parsed.engine || parsed.roster || parsed.dante)) {
              data = parsed;
              succeededUrl = url;
              break;
            }
          }
        } catch (_) {}
      }

      if (data) {
        if (succeededUrl.endsWith('.json')) {
          isSnapshotMode = true;
          liveApiBase = null;
        } else {
          isSnapshotMode = false;
          liveApiBase = succeededUrl.replace(/\/api\/status$/, '');
        }
        currentData = data;
        updateUI(data);
        const jsonBtn = document.getElementById('btn-json-api');
        if (jsonBtn) {
          jsonBtn.href = isSnapshotMode ? './discovery-status.json' : (liveApiBase ? `${liveApiBase}/api/status` : 'api/status');
        }
      } else {
        console.error('All discovery status endpoints unreachable');
        document.getElementById('engine-status-text').textContent = 'OFFLINE';
        document.getElementById('engine-dot').className = 'pulse-dot offline';
      }
    }

    function updateUI(data) {
      if (!data || !data.engine) return;

      const engine = data.engine;
      const stats = engine.stats || {};

      // Engine status
      const dot = document.getElementById('engine-dot');
      const statusText = document.getElementById('engine-status-text');
      if (engine.sweep_in_progress) {
        dot.className = 'pulse-dot sweeping';
        statusText.textContent = 'SWEEPING';
      } else {
        dot.className = 'pulse-dot';
        statusText.textContent = isSnapshotMode ? 'ONLINE (BENCH SNAPSHOT)' : 'ONLINE';
      }

      // KPIs
      /* COUNTED OFF THE ROSTER, which is what the Devices tab now draws.
         `stats.total_devices` is the probed-instrument count and stays that —
         it is what the MQTT report and the sub-line below mean by "identified"
         — but the headline number has to agree with the table under it, and
         the table is every device on the bench now, not only the instruments. */
      const roster = data.roster || [];
      const rosterOnline = roster.filter(d => d.is_online).length;
      const instruments = roster.filter(d => d.identity).length;
      document.getElementById('kpi-total-devices').textContent = roster.length;
      document.getElementById('kpi-online-devices').textContent = `(${rosterOnline} online)`;
      document.getElementById('kpi-devices-sub').textContent =
        `${instruments} identified via SCPI / LXI / VISA · the rest heard on mDNS, PTP or SAP`;
      document.getElementById('kpi-active-plugins').textContent = stats.active_plugins || 0;
      document.getElementById('kpi-total-plugins').textContent = stats.total_plugins || 0;
      {
        const all = data.plugins || [];
        const byEngine = all.filter(p => p.raised_by !== 'compose').length;
        document.getElementById('kpi-plugins-sub').textContent =
          `${byEngine} by the engine (start on wire traffic, reaped idle) · ${all.length - byEngine} with the stack`;
      }
      document.getElementById('kpi-arp-hosts').textContent = engine.arp_entries_count || 0;
      document.getElementById('kpi-deaths').textContent = stats.deaths_total || 0;
      const dying = stats.dying_entries || 0;
      const dyingEl = document.getElementById('kpi-dying');
      dyingEl.textContent = dying > 0 ? `${dying} going quiet` : 'all answering';
      dyingEl.style.color = dying > 0 ? 'var(--warn)' : 'var(--ok)';
      document.getElementById('kpi-ttl').textContent =
        `Dead after ${engine.presence_ttl_secs || 120}s silence · devices ${engine.device_ttl_secs || 120}s`;

      if (engine.host_ips && engine.host_ips.length > 0) {
        document.getElementById('kpi-subnets').textContent = `Host IPs: ${engine.host_ips.join(', ')}`;
      }

      if (engine.last_sweep_at) {
        document.getElementById('kpi-sweep-time').textContent = `Last sweep: ${formatRelativeTime(engine.last_sweep_at)}`;
      }

      // Tab badges
      document.getElementById('count-badge-devices').textContent = (data.roster || []).filter(d => !d.identity).length;
      document.getElementById('count-badge-visa').textContent =
        (data.roster || []).filter(d => d.identity).length;
      document.getElementById('count-badge-plugins').textContent = `${stats.active_plugins || 0}/${stats.total_plugins || 0}`;
      // ONE BADGE PER WIRE. It was their sum on a single tab, which is the one
      // number none of the three questions has an answer for.
      document.getElementById('count-badge-mdns').textContent = stats.mdns_services || 0;
      // HEARD/KNOWN, like Serial's ports/devices: what this wire carried, then
      // what the stream SDPs describe. `0/1` is a finding, not an empty tab.
      document.getElementById('count-badge-ptp').textContent =
        stats.ptp_known ? `${stats.ptp_clocks || 0}/${stats.ptp_known}` : (stats.ptp_clocks || 0);
      document.getElementById('count-badge-sap').textContent =
        stats.sap_known ? `${stats.sap_sessions || 0}/${stats.sap_known}` : (stats.sap_sessions || 0);
      document.getElementById('count-badge-ravenna').textContent = stats.ravenna_streams || 0;
      document.getElementById('count-badge-ping').textContent = stats.ping_hosts || 0;
      document.getElementById('count-badge-serial').textContent =
        `${stats.serial_ports || 0}/${stats.usb_devices || 0}`;
      document.getElementById('count-badge-dante').textContent = stats.dante_devices || 0;
      document.getElementById('count-badge-midi').textContent = stats.midi_ports || 0;
      const hw = stats.hardware || {};
      document.getElementById('count-badge-nic').textContent = `${hw.nic_interfaces || 0}/${hw.nic_neighbors || 0}`;
      document.getElementById('count-badge-wifi').textContent = `${hw.wifi_radios || 0}/${hw.wifi_networks || 0}`;
      document.getElementById('count-badge-bluetooth').textContent = `${hw.bluetooth_controllers || 0}/${hw.bluetooth_peers || 0}`;
      document.getElementById('count-badge-events').textContent = (data.events || []).length;
      document.getElementById('count-badge-deaths').textContent = (data.deaths || []).length;

      // Specs in Tab 2
      document.getElementById('spec-interval').textContent = `${engine.circling_interval_secs || 30} seconds`;
      document.getElementById('spec-broker').textContent = `${engine.broker_host}:${engine.broker_port}`;
      document.getElementById('spec-http-port').textContent = `:${engine.http_port}`;
      document.getElementById('spec-compose').textContent = engine.compose_file;
      if (data.what_looking_for && data.what_looking_for.active_circler) {
        document.getElementById('spec-subnets').textContent = data.what_looking_for.active_circler.monitored_subnets.join(', ');
      }

      buildIndex(roster);
      document.getElementById('count-badge-ips').textContent = IDX.byIp.size;
      document.getElementById('count-badge-macs').textContent = IDX.byMac.size;
      document.getElementById('count-badge-vendors').textContent =
        [...IDX.byVendor.keys()].filter(v => v !== 'Unknown').length;
      markTabTrends();

      renderDevices();
      renderDeclared(data.declared);
      renderVisa();
      renderIps();
      renderMacs();
      renderVendors();
      renderPlugins(data.plugins);
      renderMdnsTargets(data.what_looking_for ? data.what_looking_for.mdns_registered_services : []);
      renderSniffers(data.mdns_services, data.ptp_clocks, data.sap_sessions);
      renderPing(data.ping_hosts);
      renderSerial(data.serial);
      renderDante(data.dante);
      renderMidi(data.midi, data.plugins);
      renderHardware(data.hardware, data.plugins);
      renderRavenna(data.ravenna, data.plugins);
      renderSdpKnown(data.ptp_referenced, data.sdp_sessions, data.ptp_clocks, data.sap_sessions);
      renderBusTargets(data.what_looking_for ? data.what_looking_for.bus_subscriptions : []);
      renderDeaths(data.deaths);
      // The rows were just replaced, so the chosen sort has to be put back.
      applyAllSorts();
      renderIcons();
      renderEvents(data.events);
      // An open card follows the poll like every table does.
      if (cardKey()) showCard(cardKey());
    }

