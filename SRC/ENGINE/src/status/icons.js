// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   the OS windows that claim USB things, and the icon view's tiles and tile menu.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    /* ── WHO IS THE INTERFACE. Each OS window says, in its own display.json
       `usb`, which USB things it is the interface for: a vendor ("054c"), a
       product ("046d:c626"), a product prefix ("046d:c62*"), or an interface
       class.subclass any device may carry ("if:01.03" — MIDI streaming). The
       registry is the OS API's /api/os/displays; this page lists no device. */
    let osDisplays = [];
    let osDisplaysAt = 0;
    function osRoot() {
      const inOs = /\/APK(:|%3A)OS\//i.test(location.pathname);
      if (inOs) return location.origin;
      return (currentData && currentData.os_url) ? currentData.os_url.replace('{host}', location.hostname) : '';
    }
    async function loadOsDisplays() {
      const root = osRoot();
      if (!root || Date.now() - osDisplaysAt < 60000) return;
      osDisplaysAt = Date.now();
      if (window.APKDecorate) APKDecorate.setUrl(`${root}/api/os/decorations`);
      try {
        const r = await fetch(`${root}/api/os/displays`, { cache: 'no-store' });
        const doc = await r.json();
        osDisplays = (Array.isArray(doc) ? doc : (doc.displays || [])).filter(x => Array.isArray(x.usb) && x.usb.length);
        if (currentData) { renderSerial(currentData.serial); renderIcons(); }
      } catch (_) { osDisplaysAt = Date.now() - 45000; /* try again in 15 s */ }
    }
    function claimMatches(claim, d) {
      const c = String(claim).toLowerCase();
      if (c.startsWith('if:')) {
        const [cls, sub] = c.slice(3).split('.');
        return (d.interfaces || []).some(i => String(i.class_code).toLowerCase() === cls
          && (sub === undefined || String(i.subclass_code || '').toLowerCase() === sub));
      }
      const [v, p] = c.split(':');
      if (String(d.vendor_id).toLowerCase() !== v) return false;
      if (p === undefined) return true;
      const pid = String(d.product_id).toLowerCase();
      return p.endsWith('*') ? pid.startsWith(p.slice(0, -1)) : pid === p;
    }
    function usbClaim(d) {
      for (const display of osDisplays) {
        const claim = display.usb.find(c => claimMatches(c, d));
        if (claim) return { display, claim };
      }
      return null;
    }
    /* The window, solo, on the OS: the same `?solo=` door consoleUrl uses. */
    function windowUrl(display, extra) {
      const inOs = /\/APK(:|%3A)OS\//i.test(location.pathname);
      const base = inOs ? new URL('../index.html', location.href).href
        : (osRoot() ? `${osRoot()}/APK%3AOS/index.html` : '');
      if (!base) return '';
      const q = new URLSearchParams({ solo: display.id, ...(extra || {}) });
      return `${base}?${q}`;
    }

    /* ── 🔲 THE ICON VIEW. Default. Every tab that lists things draws them
       as tiles too; the tables are the CONFIG view. A tile with an interface
       opens it; one without says so and opens its row in Config. The glyph is
       the operator's decoration first (right-click → emoji), then the window
       that claims it, then what the wire says it is. */
    const NO_ICON_TABS = new Set(['tab-looking-for', 'tab-maps', 'tab-events', 'tab-graveyard']);
    const USB_CLASS_GLYPH = { '01': '🔊', '02': '📟', '03': '⌨️', '06': '📷', '07': '🖨️', '08': '💾', '09': '🔀',
                              '0a': '📟', '0b': '💳', '0e': '📹', '0f': '❤️', '10': '📺', 'dc': '🧪', 'e0': '📶',
                              'ef': '🧩', 'fe': '🔬', 'ff': '🔌' };
    const TAB_GLYPH = { 'tab-devices': '🖧', 'tab-ips': '🌐', 'tab-macs': '🔖', 'tab-vendors': '🏭', 'tab-visa': '🔬',
                        'tab-plugins': '🧩', 'tab-mdns': '📻', 'tab-ptp': '⏱️', 'tab-sap': '📡', 'tab-ravenna': '📻',
                        'tab-ping': '🏓', 'tab-serial': '🔌', 'tab-midi': '🎹', 'tab-nic': '🖧', 'tab-wifi': '📶',
                        'tab-bluetooth': '🦷', 'tab-dante': '🎚️' };
    let currentView = 'icons';
    try { currentView = localStorage.getItem('apk-discovery-view') || 'icons'; } catch (_) { /* private window */ }
    function setView(v) {
      currentView = v === 'config' ? 'config' : 'icons';
      try { localStorage.setItem('apk-discovery-view', currentView); } catch (_) { /* fine */ }
      document.body.classList.toggle('view-icons', currentView === 'icons');
      document.getElementById('btn-view-icons')?.classList.toggle('active', currentView === 'icons');
      document.getElementById('btn-view-config')?.classList.toggle('active', currentView === 'config');
      renderIcons();
    }
    function iconTile(t) {
      const esc = escapeHtmlSafe;
      const deco = window.APKDecorate ? APKDecorate.get(t.text) : null;
      const glyph = (deco && deco.emoji) || t.glyph || '❔';
      const open = t.open || t.href || '';
      const attrs = `data-apk-deco-text="${esc(t.text)}" title="${esc((deco && deco.note) || t.tip || '')}"`
        + (open ? ` data-open="${esc(open)}"` : '') + (t.card ? ` data-card="${esc(t.card)}"` : '')
        + (t.row ? ` data-config-row="${esc(t.row)}"` : '');
      const body = `<div class="icon-glyph">${esc(glyph)}</div>
          <div class="icon-name">${esc(t.label || t.text)}</div>
          ${t.sub ? `<div class="icon-sub">${t.sub}</div>` : ''}
          ${t.found ? `<div class="icon-found" title="How it was found">found by ${esc(t.found)}</div>` : ''}
          <div class="icon-ui">${t.card ? 'Open its card' : t.href ? `${esc(t.uiName || 'Open')} ↗` : 'no interface · Config'}</div>`;
      const cls = `icon-tile${t.href || t.card ? '' : ' no-ui'}${t.offline ? ' offline' : ''}`;
      /* LEFT CLICK ALWAYS OPENS THE CARD (owner, 2026-11-07); right click is
         the menu — OPEN (the touch panel) first, then Properties, Decorate,
         Config. A tile with no card falls back to its interface. */
      if (t.card) return `<a class="${cls}" ${attrs} href="#device=${encodeURIComponent(t.card)}">${body}</a>`;
      if (t.href) return `<a class="${cls}" ${attrs} href="${esc(t.href)}" target="_blank" rel="noopener">${body}</a>`;
      return `<div class="${cls}" ${attrs} role="button" tabindex="0">${body}</div>`;
    }
    /* A TILE IS NAMED BY WHAT THE THING IS — maker and model — never by a
       MAC or an address: those are serial-number-like, the small print under
       it. An mDNS name's trailing hash ("Chromecast-Audio-5587bf…") is dropped
       for the same reason. */
    const ADDRESS_LIKE = /^(([0-9a-f]{2}[:-]){5}[0-9a-f]{2}|\d{1,3}(\.\d{1,3}){3}(:\d+)?|res:.*|mac:.*)$/i;
    function deviceTitle(d) {
      const id = d.identity || {};
      if (id.make || id.model) return [id.make, id.model].filter(Boolean).join(' ');
      const name = String(d.name || '').replace(/[-_ ]?[0-9a-f]{12,}(-\d+)?$/i, '').trim();
      if (name && !ADDRESS_LIKE.test(name)) return name;
      return d.vendor || d.hostname || d.name || d.address || d.key;
    }
    /* NOT IN THE LIBRARY YET: GROUPED BY WHAT IT ANSWERS ON. A thing with no
       BIM part still said what it speaks — the service kinds on its roster
       row are wire constants (mDNS service types, Dante's _netaudio-*, SAP,
       PTP), not a list of known devices — so it goes under the protocol it
       answered first, and only a thing that said nothing but ping falls back
       to its MAC's maker. Owner, 2026-11-07: "look for groupings … look for
       other data". First match wins, so the richer protocol leads. */
    const WIRE_GROUPS = [
      [/^_netaudio-/, 'Audio over IP', 'Dante', '🎚️'],
      [/^_ravenna|^SAP session$|^_nmos-node/, 'Audio over IP', 'AES67 · RAVENNA', '📻'],
      [/^_googlecast\./, 'Cast', 'Google Cast', '📺'],
      [/^_airplay\.|^_raop\./, 'Cast', 'AirPlay', '🍏'],
      [/^_ipp\.|^_ipps\.|^_printer\.|^_pdl-datastream\./, 'Printers', 'IPP', '🖨️'],
      [/^_hap\.|^_matter/, 'Home', 'HomeKit · Matter', '🏠'],
      [/^_ssh\.|^_sftp-ssh\.|^_workstation\./, 'Computers', 'SSH', '💻'],
      [/^_http\.|^_https\./, 'Web', 'HTTP', '🌐'],
      [/^PTP domain/, 'Clocks', 'PTP', '⏱️'],
    ];
    function wireGroup(d) {
      const kinds = (d.services || []).filter(x => !x.stale).map(x => String(x.kind || ''));
      for (const [re, cat, kind, glyph] of WIRE_GROUPS) {
        if (kinds.some(k => re.test(k))) return { group: [cat, kind], glyph };
      }
      return { group: [kinds.some(k => k === 'ping') ? 'Answers ping only' : 'Heard only', d.vendor || 'Maker unknown'], glyph: '' };
    }
    function deviceTile(d, glyph, small) {
      const title = deviceTitle(d);
      const fine = [...(small || []), d.address, d.mac && String(d.mac).toUpperCase(), d.identity && d.identity.serial && `S/N ${d.identity.serial}`]
        .filter(Boolean).filter((x, i, a) => a.indexOf(x) === i && x !== title);
      const part = bimPartFor(d);
      const wires = [...new Set([d.identity && 'visa', ...(d.services || []).map(s => s.kind)].filter(Boolean))];
      const wired = wireGroup(d);
      return {
        text: title,
        sub: escapeHtmlSafe([d.vendor && !title.startsWith(String(d.vendor).split(/[ ,]/)[0]) ? d.vendor : '', ...fine].filter(Boolean).join(' · ')),
        part,
        group: wired.group,
        found: wires.join(' · '),
        glyph: (part && part.symbol) || (d.identity ? '🔬' : (wired.glyph || glyph)),
        card: d.key,
        open: deviceOpenUrl(d),
        offline: d.is_online === false,
      };
    }
    /* OPEN = THE DEVICE WINDOW, ONE DOOR (owner, 2026-11-12, ROAD-3746: "run.html
       and the devices interface should be the same"). Every box — instrument or
       not — opens the OS device window: `?solo=Device_Consoles&device=<serial or
       MAC>`, the panel it presents on the bus drawn by the OS frame engine
       (certificate strip, haze, asks while open, puck, Failed Commands). The
       Touch Panel Builder's run.html is the builder's preview, not a door. */
    function deviceOpenUrl(d) {
      const id = d.identity || {};
      const serial = id.serial && !/^0*$/.test(String(id.serial).trim()) ? id.serial : '';
      // A VISA unit without a serial by its own resource, never the gateway's MAC.
      return consoleUrl(serial || id.resource || d.mac || '');
    }
    /* Framed by the OS (same origin), the shell opens the device window in
       place; standalone (or another origin), false and the caller follows the
       link to the same window solo. */
    function launchDeviceWindow(who) {
      try {
        const shell = window.parent !== window && window.parent.OS;
        const app = shell && (shell.appDatabase || []).find(a => a.id === 'Device_Consoles');
        if (who && app && typeof shell.launchApp === 'function') {
          shell.launchApp(Object.assign({}, app, { deviceMatch: who }));
          return true;
        }
      } catch (_) { /* another origin: the link instead */ }
      return false;
    }
    /* ONLINE ▸ on the Instruments tab is the same door as the tile. */
    document.addEventListener('click', (ev) => {
      const a = ev.target instanceof Element && ev.target.closest('a.run-pad[data-who]');
      if (a && launchDeviceWindow(a.dataset.who)) { ev.preventDefault(); ev.stopPropagation(); }
    }, true);
    /* RIGHT-CLICK A TILE → its menu, OPEN first (owner, 2026-11-07). The
       decorator is still there, one line down; Shift+right-click is the
       browser's own menu. Capture phase, so it runs before apk-decorate. */
    let tileMenu = null;
    function closeTileMenu() { if (tileMenu) { tileMenu.remove(); tileMenu = null; } }
    document.addEventListener('contextmenu', (ev) => {
      if (ev.shiftKey) return;
      const tile = ev.target instanceof Element && ev.target.closest('.icon-tile');
      if (!tile) return;
      ev.preventDefault();
      ev.stopPropagation();
      closeTileMenu();
      const words = tile.dataset.apkDecoText || '';
      const items = [];
      const go = (u) => () => window.open(u, '_blank', 'noopener');
      /* THE ORDER IS THE OWNER'S (2026-11-07): open, edit, parameters, the two
         APIs, then the card. Each line only when this device has it. */
      const d = tile.dataset.card && IDX.byKey && IDX.byKey.get(tile.dataset.card);
      const id = d && d.identity;
      const res = id && id.resource;
      const OSAPI = ((currentData && currentData.os_url) || '').replace('{host}', location.hostname);
      const known = !!(OSAPI && id && id.model && id.model !== 'Unknown' && res);
      const box = known ? new URLSearchParams({ protocol: 'visa', resource: res, model: id.model, family: id.family || '' }) : null;
      const spec = known ? new URLSearchParams({ model: id.model, family: id.family || '' }) : null;
      if (tile.dataset.open || tile.dataset.card) items.push(['▶', 'OPEN TOUCH PANEL', 'Its device window, live (double-click the tile)', () => openTilePanel(tile)]);
      if (known) {
        const edit = touchPanelUrl(id, res, 'index.html');
        if (edit) items.push(['✏️', 'EDIT TOUCH PANEL', 'The Touch Panel Builder, on this box', go(edit)]);
        items.push(['🎛', 'EDIT PARAMETER GUI', 'The GUI this box presents', go(`${OSAPI}/api/instrument/gui?${box}`)]);
        items.push(['📘', 'API SPECIFICATIONS', `The ${id.model} spec`, go(`${OSAPI}/api/instrument/api?${spec}`)]);
        items.push(['📡', 'API STATUS', 'This box, now', go(`${OSAPI}/api/instrument/status?${box}`)]);
      }
      if (tile.dataset.card) items.push(['🗂', 'PROPERTIES', 'Its card: everything the engine knows and its configuration', () => { location.hash = 'device=' + encodeURIComponent(tile.dataset.card); }]);
      if (window.APKDecorate && words) items.push(['😀', 'Decorate…', 'Emoji + note', () => APKDecorate.edit(words, ev.clientX, ev.clientY)]);
      if (tile.dataset.configRow || tile.dataset.card) items.push(['⚙', 'Show in Config', '', () => setView('config')]);
      if (!items.length) return;
      tileMenu = document.createElement('div');
      tileMenu.className = 'tile-menu';
      tileMenu.setAttribute('role', 'menu');
      tileMenu.innerHTML = items.map(([g, name, tip], i) =>
        `<button type="button" role="menuitem" data-i="${i}" class="${i === 0 ? 'first' : ''}" title="${escapeHtmlSafe(tip)}"><span>${g}</span>${escapeHtmlSafe(name)}</button>`).join('');
      document.body.appendChild(tileMenu);
      const r = tileMenu.getBoundingClientRect();
      tileMenu.style.left = Math.min(ev.clientX, innerWidth - r.width - 4) + 'px';
      tileMenu.style.top = Math.min(ev.clientY, innerHeight - r.height - 4) + 'px';
      tileMenu.addEventListener('click', (e) => {
        const b = e.target.closest('button[data-i]');
        if (!b) return;
        const run = items[+b.dataset.i][3];
        closeTileMenu();
        run();
      });
      tileMenu.querySelector('button')?.focus();
    }, true);
    /* DOUBLE-CLICK A TILE → ITS TOUCH PANEL (owner, 2026-11-11: "launch the touch
       panel from the discovery — double click to open the thing"). Left click is
       still the card. Framed by the OS (same origin), the shell opens the device's
       own window (Device Consoles for this serial or MAC, as the card's 🎛 Console
       does); standalone, the tile's link — the same device window, solo — in a tab. */
    function openTilePanel(tile) {
      const d = tile.dataset.card && IDX.byKey && IDX.byKey.get(tile.dataset.card);
      const who = d ? ((d.identity && d.identity.serial) || d.mac || '') : '';
      if (launchDeviceWindow(who)) return true;
      if (tile.dataset.open) { window.open(tile.dataset.open, '_blank', 'noopener'); return true; }
      return false;
    }
    document.addEventListener('dblclick', (ev) => {
      const tile = ev.target instanceof Element && ev.target.closest('.icon-tile');
      if (!tile) return;
      if (openTilePanel(tile)) { ev.preventDefault(); ev.stopPropagation(); }
    }, true);
    document.addEventListener('mousedown', (e) => { if (tileMenu && !tileMenu.contains(e.target)) closeTileMenu(); }, true);
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeTileMenu(); });
    window.addEventListener('scroll', closeTileMenu, true);
    function rosterTiles(list, glyph) {
      return list.map(d => deviceTile(d, glyph));
    }
    /* The device a table row is about, by the links the row already carries. */
    function rowDevice(r) {
      const dev = r.querySelector('[data-dev]');
      if (dev && IDX.byKey.get(dev.dataset.dev)) return IDX.byKey.get(dev.dataset.dev);
      const mac = r.querySelector('[data-mac]');
      if (mac && IDX.byMac.get(mac.dataset.mac)) return IDX.byMac.get(mac.dataset.mac);
      const ip = r.querySelector('[data-ip]');
      return ip ? deviceForIp(ip.dataset.ip) : null;
    }
    function usbTiles() {
      const serial = (currentData && currentData.serial) || {};
      return (serial.usb || []).filter(d => !d.is_hub).map(d => {
        const name = [d.manufacturer, d.product].filter(Boolean);
        const title = name.length ? (name[1] && name[0] && name[1].startsWith(name[0]) ? name[1] : name.join(' ')) : d.class_name;
        const ui = usbClaim(d);
        const inst = usbInstrument(d);
        const ttys = (d.tty_ports || []).join(', ');
        const glyph = ui ? ui.display.icon
          : inst ? '🔬'
          : USB_CLASS_GLYPH[String(d.class_code).toLowerCase()]
            || USB_CLASS_GLYPH[String(((d.interfaces || [])[0] || {}).class_code || '').toLowerCase()] || '🔌';
        return {
          text: title,
          sub: escapeHtmlSafe([d.class_name, ttys, `${d.vendor_id}:${d.product_id}`].filter(Boolean).join(' · ')),
          glyph,
          href: ui ? windowUrl(ui.display, { usb: d.key }) : (inst ? consoleUrl(inst.identity && inst.identity.serial) : ''),
          uiName: ui ? ui.display.name : 'Console',
          found: 'USB',
          group: ['USB', d.class_name || 'Device'],
          card: !ui && inst ? inst.key : '',
          row: d.sysfs_id,
        };
      });
    }
    function midiTiles() {
      const ports = (currentData && currentData.midi && currentData.midi.ports) || [];
      const midi = osDisplays.find(x => x.usb.some(c => String(c).toLowerCase() === 'if:01.03'));
      return ports.map(p => ({
        text: p.name,
        sub: escapeHtmlSafe(p.direction || ''),
        glyph: '🎹',
        href: midi ? windowUrl(midi, { port: p.key }) : '',
        uiName: midi ? midi.name : '',
        found: 'MIDI',
        group: ['MIDI', p.direction === 'input' ? 'Inputs' : 'Outputs'],
        row: p.key,
      }));
    }
    /* Plugins: every one, by who starts it — the engine (on sighting /
       always on) or compose with the stack (VISA, PING, NETGEAR, …). */
    function pluginTiles() {
      return ((currentData && currentData.plugins) || []).map(p => ({
        text: String(p.service_name || '').toUpperCase(),
        sub: escapeHtmlSafe([p.container_name, p.is_active ? 'RUNNING' : (p.docker_status === 'absent' ? 'NOT CREATED' : 'STOPPED / IDLE')].join(' · ')),
        glyph: '🧩',
        group: ['Plugins', p.raised_by === 'compose' ? 'Started with the stack (compose)' : 'Started by the engine'],
        offline: !p.is_active,
        row: p.service_name,
      }));
    }
    /* Any other tab: its first table's rows, the first cell that says
       something as the name. No interface — the tile opens the row. */
    function genericTiles(tab) {
      const body = tab.querySelector('tbody[id]:not([id^="graveyard-body"])');
      if (!body) return [];
      /* ONE TILE PER DEVICE. A tab whose rows are records (mDNS lists a
         device once per service it advertises) drew the same Chromecast four
         times; a row that resolves to a device already drawn adds nothing. */
      const drawn = new Set();
      return [...body.rows].filter(r => !r.querySelector('.empty-state')).map((r, i) => {
        const cells = [...r.cells].map(c => c.textContent.trim().replace(/\s+/g, ' ')).filter(Boolean);
        const named = [...r.cells].find(c => c.textContent.trim() && !(c.children.length === 1 && c.firstElementChild.classList.contains('badge')));
        const text = named ? named.textContent.trim().replace(/\s+/g, ' ') : (cells[0] || '');
        const d = rowDevice(r);
        if (d) {
          if (drawn.has(d.key)) return null;
          drawn.add(d.key);
          return deviceTile(d, TAB_GLYPH[tab.id], ADDRESS_LIKE.test(text) ? [text] : []);
        }
        const label = (document.querySelector(`.tab-btn[onclick*="'${tab.id}'"]`)?.textContent || tab.id).replace(/\d+(\/\d+)?\s*$/, '').replace(/[▲▼]/g, '').trim();
        return { text, sub: escapeHtmlSafe(cells.filter(c => c !== text).slice(0, 2).join(' · ')), glyph: TAB_GLYPH[tab.id], row: `${body.id}:${i}`, group: ['Heard', label] };
      }).filter(t => t && t.text);
    }
