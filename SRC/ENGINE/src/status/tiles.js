// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   BIM parts, Bluetooth and grouped tiles, renderIcons and the icon-size fader.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    /* ── THESE ARE THEIR BIMs. The BIM library already ties every discovered
       instance to its part (GET /api/bim/instances: each instance with its
       part's category, kind and symbol). The icon view groups by that, the way
       📖 the Catalog does — a section per category, a run per kind under its
       mnemonic — using the catalog's own script (APKBimCatalog: SYMBOLS via
       symbol(), mnemonics(tree)), loaded from the library, not copied. How a
       thing was found (VISA, mDNS, USB…) is a line on its tile, not the split.
       Not yet in the library: grouped by what the wire says it is. */
    let bim = { items: [], codes: null, at: 0 };
    function loadBim() {
      const root = osRoot();
      if (!root || Date.now() - bim.at < 30000) return;
      bim.at = Date.now();
      fetch(`${root}/api/bim/instances`, { cache: 'no-store' }).then(r => r.json()).then(doc => {
        bim.items = (doc && doc.items) || [];
        renderIcons();
      }).catch(() => {});
      if (!window.APKBimCatalog && !document.getElementById('apk-bim-catalog-js')) {
        const s = document.createElement('script');
        s.id = 'apk-bim-catalog-js';
        s.src = `${root}/api/bim/ui/apk-bim-catalog.js`;
        s.onload = () => fetch(`${root}/api/bim/tree`).then(r => r.json()).then(tree => {
          try { bim.codes = APKBimCatalog.mnemonics(tree); } catch (_) { bim.codes = null; }
          renderIcons();
        }).catch(() => renderIcons());
        document.head.appendChild(s);
      }
    }
    /* The instance a roster row is: its VISA resource, then its serial (not
       the "0" a mainframe module answers), then the cast id inside an mDNS
       name, then a MAC or address only one instance holds. */
    function bimPartFor(d) {
      const items = bim.items;
      if (!items.length) return bimPartByName(d) || null;
      const id = d.identity || {};
      const low = (x) => String(x || '').toLowerCase();
      const hit = (f) => items.find(f);
      let i = id.resource && hit(x => x.resource === id.resource);
      if (!i && id.serial && String(id.serial).length > 2) i = hit(x => low(x.serial) === low(id.serial));
      if (!i) {
        const name = low(d.name).replace(/-/g, '');
        if (name) i = hit(x => x.serial && String(x.serial).length > 8 && name.includes(low(x.serial).replace(/-/g, '')));
      }
      const only = (f) => { const all = items.filter(f); return all.length === 1 ? all[0] : null; };
      if (!i && d.mac) i = only(x => low(x.mac) === low(d.mac));
      if (!i && d.address) i = only(x => x.address === d.address);
      return i && i.part ? i.part : (bimPartByName(d) || null);
    }
    /* NO INSTANCE, BUT A PART (ROAD-3664). A row no instance claims can
       still name its type: an mDNS / IPP name that IS the model
       ("Metro16-DANTE2AVB", "Brother HL-L2405W"), its identity's model, or a
       maker whose library holds one part only (Raspberry Pi Foundation). The
       library's search (/api/bim/search) answers each candidate once; a hit
       counts only when it is the ONE part found and the candidate really
       names it (its model inside the name, or its maker equal to the
       vendor) — never a guess from a friendly name like "Living Room". */
    bim.byName = new Map();
    function bimPartByName(d) {
      const id = d.identity || {};
      const name = String(d.name || '').replace(/^[0-9a-f]{12}@/i, '').trim();
      /* WHAT THE BOX SAYS IT IS (ROAD-3680): the engine carries every
         plugin's `model` for the row — "AppleTV5,3", "PlayStation 5", the
         gateway page's "Agilent E5810" — tried right after *IDN?'s. */
      const said = (d.models || []).map(m => [m, 'said']);
      const tries = [[id.model, 'model'], ...said, [!ADDRESS_LIKE.test(name) && name, 'model'], [d.vendor, 'maker']]
        .filter(([q]) => q && String(q).length > 2);
      for (const [q, how] of tries) {
        const key = `${how}\u0000${q}`;
        if (!bim.byName.has(key)) { bim.byName.set(key, undefined); searchPart(key, q, how); continue; }
        const part = bim.byName.get(key);
        if (part) return part;
      }
      return null;
    }
    /* ONLY A REAL ANSWER IS CACHED (ROAD-3720). A fetch that fails (the
       library restarting, a 502, a body that is not its JSON) is not "no
       part": the key stays pending and the search is tried again after 2 s,
       4 s, 8 s ... up to a minute, so the page heals without a reload. */
    bim.tries = new Map();
    function searchPart(key, q, how) {
      const root = osRoot();
      if (!root) { bim.byName.delete(key); return; }
      const norm = (x) => String(x || '').toLowerCase().replace(/[^a-z0-9]/g, '');
      fetch(`${root}/api/bim/search?q=${encodeURIComponent(q)}&per=${how === 'said' ? 10 : 2}`, { cache: 'no-store' }).then(r => {
        if (!r.ok) throw new Error(`HTTP ${r.status}`);
        return r.json();
      }).then(doc => {
        if (!doc || !Array.isArray(doc.parts)) throw new Error('not a search answer');
        bim.tries.delete(key);
        const parts = doc.parts;
        /* A model the box itself stated may find several parts ("Google
           Home" also finds the Mini); the ONE whose model or name IS it wins. */
        const exact = how === 'said' ? parts.filter(x => norm(x.model) === norm(q) || norm(x.name) === norm(q)) : [];
        const p = exact.length === 1 ? exact[0] : doc && doc.total === 1 ? parts[0] : null;
        const n = p && norm(p.name);
        const named = p && (how === 'maker' ? norm(q).startsWith(norm(p.manufacturer))
          : (norm(p.model).length > 2 && norm(q).includes(norm(p.model)))
            || (how === 'said' && n.length > 2 && (n.includes(norm(q)) || norm(q).includes(n))));
        bim.byName.set(key, named ? p : null);
        if (named) renderIcons();
      }).catch(() => {
        const n = (bim.tries.get(key) || 0) + 1;
        bim.tries.set(key, n);
        setTimeout(() => searchPart(key, q, how), Math.min(60000, 1000 * 2 ** n));
      });
    }
    /* 🦷 BLUETOOTH, GROUPED BY WHAT IT OFFERS (ROAD-3663). A peer's own name
       says nothing reliable ("Charge 6" is a Fitbit band, not a speaker). Its
       record carries `services`: the 16-bit UUIDs it advertises, named by
       Plugin-BLUETOOTH from the SIG's lists ("0x180d Heart Rate · 0xfd62
       Google LLC"). The numbers below are Bluetooth SIG assigned numbers —
       wire constants, not a list of devices. First match wins; a member UUID
       (0xfc00–0xfeff, assigned to a company) groups it under that company,
       then the ManufacturerData company, then "Heard". */
    const BLE_GROUPS = [
      [[0x180d, 0x1814, 0x1816, 0x1818, 0x1826, 0x183e], 'Wearables', '⌚'],
      [[0x1809, 0x1810, 0x1808, 0x181f, 0x1822], 'Health', '🩺'],
      [[0x110a, 0x110b, 0x110d, 0x111e, 0x1108, 0x1112, 0x1131, 0x184e, 0x184f, 0x1850, 0x1844, 0x1853, 0x1855, 0x1856], 'Audio', '🎧'],
      [[0x1812, 0x1124], 'Input', '⌨️'],
    ];
    function bleServices(r) {
      return String(r.services || '').split(' · ').map(s => s.match(/^0x([0-9a-f]{4})\s*(.*)$/i)).filter(Boolean)
        .map(m => ({ id: parseInt(m[1], 16), name: m[2] || `0x${m[1]}` }));
    }
    function bleGroup(r) {
      const svc = bleServices(r);
      for (const [ids, cat, glyph] of BLE_GROUPS) {
        const hit = svc.find(s => ids.includes(s.id));
        if (hit) return { group: [cat, hit.name], glyph };
      }
      const member = svc.find(s => s.id >= 0xfc00 && s.id <= 0xfeff && !/^0x/.test(s.name));
      const company = String(r.manufacturer || '').replace(/\s*\(0x[0-9a-f]{4}\)$/i, '') || r.oui_vendor;
      if (member || company) return { group: ['Bluetooth · by maker', member ? member.name : company], glyph: '🦷' };
      return { group: ['Heard', 'Bluetooth'], glyph: '🦷' };
    }
    function bluetoothTiles() {
      const bt = ((currentData && currentData.hardware) || {}).bluetooth || {};
      const rowOf = (bodyId, text) => {
        const body = document.getElementById(bodyId);
        const i = body ? [...body.rows].findIndex(tr => tr.textContent.includes(text)) : -1;
        return i >= 0 ? `${bodyId}:${i}` : '';
      };
      const controllers = (bt.controllers || []).map(c => ({
        text: c.name || c.adapter || c.key, glyph: '📡', group: ['This machine', 'Bluetooth controllers'],
        sub: escapeHtmlSafe([c.adapter, c.address, c.status].filter(Boolean).join(' · ')),
        row: rowOf('bluetooth-controllers-body', c.address || c.adapter || ''),
      }));
      const peers = (bt.peers || []).map(r => {
        const g = bleGroup(r);
        const company = String(r.manufacturer || '').replace(/\s*\(0x[0-9a-f]{4}\)$/i, '');
        return {
          text: r.name || r.address || r.key, glyph: g.glyph, group: g.group,
          sub: escapeHtmlSafe([company, ...bleServices(r).map(s => s.name).filter(n => n !== company), r.address]
            .filter((x, i, a) => x && a.indexOf(x) === i).join(' · ')),
          row: rowOf('bluetooth-peers-body', r.address || r.key || ''),
        };
      });
      return [...controllers, ...peers].filter(t => t.text);
    }
    function catGlyph(category) {
      return window.APKBimCatalog ? APKBimCatalog.symbol({ category }) : '';
    }
    function mnemonicOf(category, cls) {
      const code = bim.codes && bim.codes.get(`${category}\u0000${cls}`);
      if (code) return code;
      return window.APKBimCatalog && APKBimCatalog.baseMnemonic ? APKBimCatalog.baseMnemonic(cls || category) : '';
    }
    function groupedTiles(tiles) {
      const esc = escapeHtmlSafe;
      const cats = new Map();
      for (const t of tiles) {
        const [cat, kind] = t.part ? [t.part.category || 'Other', t.part.class || ''] : (t.group || ['Not in the library yet', '']);
        const inLib = Boolean(t.part);
        if (!cats.has(cat)) cats.set(cat, { cat, inLib, kinds: new Map(), n: 0, devices: false });
        const c = cats.get(cat);
        // Only a device can be missing from the library; a plugin never is.
        if (t.card) c.devices = true;
        c.n++;
        if (!c.kinds.has(kind)) c.kinds.set(kind, []);
        c.kinds.get(kind).push(t);
      }
      // The library's categories first, largest first; what is only heard last.
      const order = [...cats.values()].sort((a, b) => (b.inLib - a.inLib) || (b.n - a.n) || a.cat.localeCompare(b.cat));
      const slug = (x) => 'icons-' + String(x).toLowerCase().replace(/[^a-z0-9]+/g, '-');
      const jump = order.length > 1 ? `<nav class="icon-jump">${order.map(c =>
        `<a href="#" data-jump="${slug(c.cat)}">${c.inLib ? catGlyph(c.cat) + ' ' : ''}${esc(c.cat)}<b>${c.n}</b></a>`).join('')}</nav>` : '';
      return jump + order.map(c => {
        const kinds = [...c.kinds.entries()].sort((a, b) => b[1].length - a[1].length || a[0].localeCompare(b[0]));
        return `<section class="icon-cat" id="${slug(c.cat)}"><h3>${c.inLib ? catGlyph(c.cat) + ' ' : ''}${esc(c.cat)}<small>${c.n} · ${kinds.length} kind${kinds.length === 1 ? '' : 's'}${c.inLib || !c.devices || /library/.test(c.cat) ? '' : ' · not in the library yet'}</small></h3>
          <div class="icon-kinds">${kinds.map(([kind, list]) => {
            const code = c.inLib ? mnemonicOf(c.cat, kind) : '';
            return `<div class="icon-kind">${kind ? `<h4>${code ? `<span class="mnemonic" title="The catalog's mnemonic for this kind">${esc(code)}</span>` : ''}${esc(kind)}<small>${list.length}</small></h4>` : ''}
              <div class="icon-tiles">${list.map(iconTile).join('')}</div></div>`;
          }).join('')}</div></section>`;
      }).join('');
    }
    document.addEventListener('click', (ev) => {
      const a = ev.target.closest('.icon-jump a[data-jump]');
      if (!a) return;
      ev.preventDefault();
      document.getElementById(a.dataset.jump)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    });

    function renderIcons() {
      if (!document.body) return;
      document.body.classList.toggle('view-icons', currentView === 'icons');
      document.getElementById('btn-view-icons')?.classList.toggle('active', currentView === 'icons');
      document.getElementById('btn-view-config')?.classList.toggle('active', currentView === 'config');
      if (currentView !== 'icons' || !currentData) return;
      loadOsDisplays();
      loadBim();
      const tab = document.querySelector('.tab-content.active');
      if (!tab || NO_ICON_TABS.has(tab.id)) return;
      tab.classList.add('has-icons');
      let grid = tab.querySelector(':scope > .icon-grid');
      if (!grid) { grid = document.createElement('div'); grid.className = 'icon-grid'; tab.prepend(grid); }
      const roster = currentData.roster || [];
      const tiles = tab.id === 'tab-serial' ? usbTiles()
        : tab.id === 'tab-midi' ? midiTiles()
        : tab.id === 'tab-devices' ? rosterTiles(roster.filter(d => !d.identity), '🖧')
        : tab.id === 'tab-visa' ? rosterTiles(roster.filter(d => d.identity), '🔬')
        : tab.id === 'tab-plugins' ? pluginTiles()
        : tab.id === 'tab-bluetooth' ? bluetoothTiles()
        : genericTiles(tab);
      grid.innerHTML = tiles.length ? groupedTiles(tiles)
        : `<div class="icon-empty">Nothing discovered here yet. <a href="#" onclick="setView('config');return false">⚙ Config</a> shows the tables.</div>`;
      if (window.APKIconSize) APKIconSize.refit();
    }
    /* A tile with no interface opens its row in Config. */
    document.addEventListener('click', (ev) => {
      const tile = ev.target.closest('.icon-tile.no-ui');
      if (!tile) return;
      setView('config');
      const ref = tile.dataset.configRow || '';
      const [bodyId, idx] = ref.split(':');
      const row = idx !== undefined ? document.getElementById(bodyId)?.rows[+idx]
        : [...document.querySelectorAll('.tab-content.active tr')].find(r => r.textContent.includes(ref));
      if (row) { row.scrollIntoView({ block: 'center' }); row.style.outline = '2px solid var(--accent)'; setTimeout(() => { row.style.outline = ''; }, 2500); }
    });
    if (window.APKIconSize) APKIconSize.mount(document.getElementById('icon-size-host'), {
      key: 'apk-discovery-icon-size', value: .15,
      fit: () => document.querySelector('.tab-content.active > .icon-grid'),
    });
    if (window.APKDecorate) APKDecorate.onChange(() => { if (currentView === 'icons') renderIcons(); });
    document.addEventListener('DOMContentLoaded', () => setView(currentView));

