// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   state, formatting, the tab switch, the roster index and its links, the device-card route.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    let currentData = null;
    let autoRefresh = true;
    let refreshIntervalMs = 3000;
    let refreshTimer = null;
    let nextSweepCountdown = 30;
    let countdownTimer = null;
    let protocolFilter = 'all';

    function formatRelativeTime(epochSecs) {
      if (!epochSecs) return 'Never';
      const now = Math.floor(Date.now() / 1000);
      const diff = now - epochSecs;
      if (diff < 3) return 'Just now';
      if (diff < 60) return `${diff}s ago`;
      if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
      return `${Math.floor(diff / 3600)}h ${Math.floor((diff % 3600) / 60)}m ago`;
    }

    function formatUptime(secs) {
      if (!secs) return '0s';
      const d = Math.floor(secs / 86400);
      const h = Math.floor((secs % 86400) / 3600);
      const m = Math.floor((secs % 3600) / 60);
      const s = secs % 60;
      if (d > 0) return `${d}d ${h}h ${m}m ${s}s`;
      if (h > 0) return `${h}h ${m}m ${s}s`;
      if (m > 0) return `${m}m ${s}s`;
      return `${s}s`;
    }

    /* ── 🔄 REFRESH ONE INSTRUMENT. Ids in flight are held HERE, not in the
     * button: the table is rebuilt every poll, and a GPIB answer can take
     * longer than one — the rebuilt row must still read ⏳. What the engine
     * found is said in the toast; a refreshed row shows on the next poll,
     * which is pulled forward. */
    const VISA_REFRESHING = new Set();
    document.addEventListener('click', async (ev) => {
      const button = ev.target.closest('.visa-refresh-btn');
      if (!button || VISA_REFRESHING.has(button.dataset.id)) return;
      const id = button.dataset.id;
      VISA_REFRESHING.add(id);
      button.disabled = true;
      button.textContent = '⏳';
      try {
        if (isSnapshotMode) {
          showToast('Live engine not connected (viewing published bench snapshot)');
          return;
        }
        const response = await fetch(getApiEndpoint('visa/refresh'), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ id }),
        });
        const result = await response.json();
        showToast(result.note || (result.refreshed ? 'Refreshed.' : 'Not refreshed.'));
      } catch (err) {
        showToast(`The engine did not answer: ${err.message || err}`);
      } finally {
        VISA_REFRESHING.delete(id);
        setTimeout(fetchStatus, 300);
      }
    });

    function showToast(msg) {
      const toast = document.getElementById('toast');
      toast.textContent = msg;
      toast.style.display = 'block';
      setTimeout(() => { toast.style.display = 'none'; }, 2000);
    }

    function copyToClipboard(text) {
      navigator.clipboard.writeText(text).then(() => {
        showToast(`Copied: ${text}`);
      }).catch(() => {
        showToast(`Selected: ${text}`);
      });
    }

    let wifiHeatmapInstance = null;
    function initWifiHeatmap() {
      const container = document.getElementById('wifi-cad-heatmap-section');
      if (!container || !window.CadWifiHeatmap) return;
      if (!wifiHeatmapInstance) {
        const defaultNetworks = [
          { ssid: 'TP-LINK_GUEST_3F18', bssid: '78:8b:ca:31:3f:18', channel: '11', frequency: '2462 MHz', signal_pct: 87 },
          { ssid: 'APK', bssid: '7c:8b:ca:31:3f:18', channel: '11', frequency: '2462 MHz', signal_pct: 72 },
          { ssid: 'mcdan', bssid: '88:9e:68:0d:f1:f7', channel: '1', frequency: '2412 MHz', signal_pct: 69 },
          { ssid: 'VIRGIN744', bssid: '2c:79:d7:04:86:46', channel: '6', frequency: '2437 MHz', signal_pct: 65 },
          { ssid: 'BELL670', bssid: '0e:ac:8a:c1:81:7e', channel: '6', frequency: '2437 MHz', signal_pct: 60 },
          { ssid: 'mcdan', bssid: '88:9e:68:0d:f1:ff', channel: '44', frequency: '5220 MHz', signal_pct: 52 },
          { ssid: 'Deboulet2', bssid: '8e:6a:8d:68:13:f1', channel: '6', frequency: '2437 MHz', signal_pct: 32 }
        ];
        const defaultBluetoothPeers = [
          { name: 'Sony WH-1000XM5', address: '94:DB:56:AB:12:34', manufacturer: 'Sony Corporation', icon: 'audio-card', paired: true, connected: true, rssi: -58 },
          { name: 'Logitech MX Master 3S', address: 'DC:2C:26:88:99:AA', manufacturer: 'Logitech Europe S.A.', icon: 'input-mouse', paired: true, connected: true, rssi: -52 },
          { name: 'Apple iPhone 15 Pro', address: 'BC:D0:74:11:22:33', manufacturer: 'Apple, Inc.', icon: 'phone', paired: false, connected: false, rssi: -74 },
          { name: 'Nordic nRF52840 Dongle', address: 'EA:4F:92:01:44:88', manufacturer: 'Nordic Semiconductor ASA', icon: 'modem', paired: false, connected: false, rssi: -65 }
        ];
        wifiHeatmapInstance = window.CadWifiHeatmap.mountCadHeatmapOverlay(container, {
          networks: defaultNetworks,
          bluetoothDevices: defaultBluetoothPeers
        });
      } else {
        wifiHeatmapInstance.render();
      }
    }

    /* Found by the tab it names rather than `event.currentTarget`, so a link
       in a table can switch tabs as well as a press on the tab bar can. */
    function switchTab(tabId, mode) {
      if (tabId === 'tab-wifi-map') { tabId = 'tab-maps'; mode = mode || 'wifi'; }
      if (tabId === 'tab-bt-map' || tabId === 'tab-bluetooth-map') { tabId = 'tab-maps'; mode = mode || 'bluetooth'; }
      document.querySelectorAll('.tab-btn').forEach(btn => btn.classList.remove('active'));
      document.querySelectorAll('.tab-content').forEach(tc => tc.classList.remove('active'));

      const btn = document.querySelector(`.tab-btn[onclick*="'${tabId}'"]`);
      if (btn) btn.classList.add('active');
      const target = document.getElementById(tabId);
      if (target) target.classList.add('active');
      renderIcons();

      if (tabId === 'tab-maps' || tabId === 'tab-wifi') {
        initWifiHeatmap();
        if (mode && wifiHeatmapInstance && wifiHeatmapInstance.setFilterMode) {
          wifiHeatmapInstance.setFilterMode(mode);
        }
      }
    }

    /* ── THE INDEX: every key a device can be reached by, rebuilt on each poll
       from the roster. The roster already folded the wires onto one row per
       box (state.rs::roster); this is the reverse lookup, so an address, a MAC
       or a vendor printed anywhere on the page can find the row it belongs to. */
    const IDX = { byKey: new Map(), byIp: new Map(), byMac: new Map(), byVendor: new Map() };

    function macKey(mac) {
      return String(mac || '').trim().toLowerCase().replace(/-/g, ':');
    }

    function vendorOf(d) {
      return (d && d.vendor && d.vendor.trim()) || 'Unknown';
    }

    function buildIndex(roster) {
      IDX.byKey.clear(); IDX.byIp.clear(); IDX.byMac.clear(); IDX.byVendor.clear();
      for (const d of roster) {
        IDX.byKey.set(d.key, d);
        for (const ip of (d.addresses && d.addresses.length ? d.addresses : [d.address])) {
          // A serial instrument's address is its port — not an IP address.
          if (!ip || ip.startsWith('/dev/')) continue;
          if (!IDX.byIp.has(ip)) IDX.byIp.set(ip, []);
          IDX.byIp.get(ip).push(d);
        }
        // A GPIB instrument (`res:` key) carries its GATEWAY's MAC; the MAC
        // belongs to the gateway's own row, never to whichever instrument on
        // its bus was listed last.
        if (d.mac && (!d.key.startsWith('res:') || !IDX.byMac.has(macKey(d.mac)))) {
          const held = IDX.byMac.get(macKey(d.mac));
          if (!held || held.key.startsWith('res:')) IDX.byMac.set(macKey(d.mac), d);
        }
        const v = vendorOf(d);
        if (!IDX.byVendor.has(v)) IDX.byVendor.set(v, []);
        IDX.byVendor.get(v).push(d);
      }
      // An address two rows claim goes to the one that holds it NOW.
      for (const [ip, list] of IDX.byIp) {
        const holds = d => (d.address === ip && d.address_current) ? 1 : 0;
        list.sort((a, b) => holds(b) - holds(a) || b.is_online - a.is_online || b.last_seen - a.last_seen);
      }
    }

    function deviceForIp(ip) {
      const list = IDX.byIp.get(String(ip || '').trim().replace(/:\d+$/, ''));
      if (!list) return null;
      return list.find(d => d.address === ip && d.address_current) || list[0];
    }

    /* The MAC a PTP clock identity embeds — the same ff:fe rule as
       net_utils.rs::eui64_to_mac, so a clock links to the box it lives in. */
    function eui64ToMac(id) {
      const b = String(id || '').trim().toLowerCase().split(/[:-]/);
      if (b.length !== 8 || b[3] !== 'ff' || b[4] !== 'fe') return null;
      return [b[0], b[1], b[2], b[5], b[6], b[7]].join(':');
    }

    /* ── THE LINKS. Everything is text off a wire, so values go in through
       escapeAttr and are read back with dataset — never pasted into a handler. */
    function linkDevice(d, label) {
      if (!d) return escapeHtmlSafe(label || '—');
      return `<a class="xlink xl-dev" data-dev="${escapeAttr(d.key)}" title="Open this device's card">${escapeHtmlSafe(label || d.name)}</a>`;
    }
    function linkIp(ip, opts = {}) {
      if (!ip) return '<small>—</small>';
      const port = opts.port ? `:${opts.port}` : '';
      return `<code class="xlink xl-ip" data-ip="${escapeAttr(ip)}" title="${deviceForIp(ip) ? 'Open the device at this address' : 'Show this address'}">${escapeHtmlSafe(ip)}${port}</code>`;
    }
    function linkMac(mac) {
      if (!mac) return '<small>—</small>';
      return `<code class="xlink xl-mac" data-mac="${escapeAttr(macKey(mac))}" title="Open the device with this MAC">${escapeHtmlSafe(String(mac).toUpperCase())}</code>`;
    }
    function linkVendor(vendor) {
      if (!vendor || vendor === 'Unknown') return '<small>—</small>';
      return `<a class="xlink xl-vendor" data-vendor="${escapeAttr(vendor)}" title="Every device from this vendor">${escapeHtmlSafe(vendor)}</a>`;
    }
    function linkWire(s) {
      const tab = { visa: 'tab-visa', mdns: 'tab-mdns', ptp: 'tab-ptp', sap: 'tab-sap', ping: 'tab-ping', dante: 'tab-dante' }[s.wire];
      const label = s.kind === s.name || !s.name ? s.kind : `${s.kind} · ${s.name}`;
      return `<span class="svc-chip svc-wire-${escapeAttr(s.wire)} xlink" data-tab="${tab || ''}" title="heard on ${escapeAttr(s.wire)}${s.address ? ' from ' + escapeAttr(s.address) : ''}${s.plugin_token ? ' · plugin token ' + escapeAttr(s.plugin_token) : ''}${s.stale ? ' · STALE' : ''}">${escapeHtmlSafe(label)}</span>`;
    }
    function statusBadge(d) {
      return d && d.is_online
        ? `<span class="badge badge-ok"><span class="pulse-dot"></span> Online</span>`
        : `<span class="badge badge-offline">Offline</span>`;
    }

    /* Put a value in a tab's filter box and go there — how a link on the card
       reaches "every row with this address / MAC / vendor". */
    function goFilter(tabId, inputId, value) {
      switchTab(tabId);
      const input = document.getElementById(inputId);
      if (input) { input.value = value; input.dispatchEvent(new Event('input')); }
      window.scrollTo({ top: 0, behavior: 'smooth' });
    }

    document.addEventListener('click', (ev) => {
      const a = ev.target.closest('.xlink');
      if (!a) return;
      ev.preventDefault();
      const inCard = !!a.closest('#device-card');
      if (a.dataset.dev) return openDevice(a.dataset.dev);
      if (a.dataset.ip) {
        const d = deviceForIp(a.dataset.ip);
        if (d && !inCard) return openDevice(d.key);
        closeDevice();
        return goFilter('tab-ips', 'ip-search', a.dataset.ip);
      }
      if (a.dataset.mac) {
        const d = IDX.byMac.get(a.dataset.mac);
        if (d && !inCard) return openDevice(d.key);
        closeDevice();
        return goFilter('tab-macs', 'mac-search', a.dataset.mac);
      }
      if (a.dataset.vendor) {
        closeDevice();
        return goFilter('tab-vendors', 'vendor-search', a.dataset.vendor);
      }
      if (a.dataset.tab) {
        closeDevice();
        switchTab(a.dataset.tab);
      }
    });

    /* ── THE CARD IS A URL: #device=<key>. Back closes it, a reload keeps it. */
    function openDevice(key) {
      location.hash = 'device=' + encodeURIComponent(key);
    }
    function closeDevice() {
      if (location.hash.startsWith('#device=')) {
        history.pushState('', document.title, location.pathname + location.search);
      }
      showCard(null);
    }
    function cardKey() {
      const m = /^#device=(.+)$/.exec(location.hash);
      return m ? decodeURIComponent(m[1]) : null;
    }
    function showCard(key) {
      const card = document.getElementById('device-card');
      const back = document.getElementById('device-card-backdrop');
      const open = !!key;
      card.classList.toggle('open', open);
      back.classList.toggle('open', open);
      card.setAttribute('aria-hidden', open ? 'false' : 'true');
      if (open) renderDeviceCard();
      else renderDeviceConsole(null);
    }
    window.addEventListener('hashchange', () => showCard(cardKey()));
    document.addEventListener('keydown', (ev) => { if (ev.key === 'Escape' && cardKey()) closeDevice(); });

    function setProtocolFilter(proto, btn) {
      protocolFilter = proto;
      document.querySelectorAll('.filter-pill').forEach(p => p.classList.remove('active'));
      btn.classList.add('active');
      renderDevices();
    }

