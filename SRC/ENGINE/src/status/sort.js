// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   sortable tables, remembered per table.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    /* ── CLICK A HEADER, SORT THE TABLE. Every table on this page, without any
     * of them knowing about it: the tables are re-rendered wholesale on each
     * poll, so a sort held in the rows themselves would be thrown away twice a
     * second. This holds the CHOICE (which table, which column, which way) and
     * re-applies it after every render, which is also why it is delegated from
     * the document rather than bound to the headers a renderer just replaced.
     * TYPE IS SNIFFED FROM THE CELLS, not declared per column: a number sorts
     * numerically, a `12s ago` / `1m ago` age sorts by the seconds it means
     * (so `2m` follows `59s` instead of preceding it, which is what a string
     * sort does), and everything else sorts as text, case-insensitively.
     * A `domain-head` row is a GROUP HEADER, not data — the PTP table has them
     * — so tables containing one are left alone rather than shuffled into
     * nonsense. */
    /* THE CHOICE SURVIVES A RELOAD: it is kept in the browser, per table. A
     * bench left open on this page is reloaded constantly, and a sort that
     * forgot itself every time was a sort nobody could rely on. Storage can
     * be missing (private window, blocked site data), so every touch of it is
     * guarded and the page works without it. */
    const SORT_STORE = 'apk-discovery-sort-v2';
    const sortState = new Map((() => {
      try { return Object.entries(JSON.parse(localStorage.getItem(SORT_STORE) || '{}')); }
      catch (e) { return []; }
    })());
    function saveSorts() {
      try { localStorage.setItem(SORT_STORE, JSON.stringify(Object.fromEntries(sortState))); }
      catch (e) { /* no storage: the sort still holds for this visit */ }
    }

    function tableKey(table) {
      const body = table.tBodies[0];
      return (body && body.id) || table.id || '';
    }

    /* `3s ago` / `4m ago` / `2h ago` → seconds, so ages order by age. */
    function ageToSeconds(text) {
      const m = /^([\d.]+)\s*([smhd])\b/i.exec(text.trim());
      if (!m) return null;
      const n = parseFloat(m[1]);
      const mult = { s: 1, m: 60, h: 3600, d: 86400 }[m[2].toLowerCase()];
      return n * mult;
    }

    /* A cell's sort key, as [rank, value]: numbers (ages, addresses, plain
     * numbers) rank before text, so a column mixing `2.0 ms` and `ARP only`
     * orders the measurements and puts the words after them rather than
     * comparing a number with a string, which JavaScript answers arbitrarily.
     * AN ADDRESS IS FOUR NUMBERS: read as one float, `44.44.44.1` and
     * `44.44.44.222` were both 44.44 and the column never sorted at all. */
    function cellValue(row, index) {
      const cell = row.cells[index];
      if (!cell) return [2, ''];
      const text = (cell.textContent || '').trim();
      if (text === '' || text === '—' || text === '-') return [3, ''];
      const ip = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?::(\d+))?$/.exec(text);
      if (ip) {
        return [0, ((+ip[1] * 256 + +ip[2]) * 256 + +ip[3]) * 256 + +ip[4] + (ip[5] ? +ip[5] / 65536 : 0)];
      }
      const age = ageToSeconds(text);
      if (age !== null) return [0, age];
      const num = parseFloat(text.replace(/,/g, ''));
      if (!isNaN(num) && /^[-+]?[\d,]*\.?\d+\s*\w{0,4}$/.test(text)) return [0, num];
      return [1, text.toLowerCase()];
    }

    function compareKeys(a, b) {
      if (a[0] !== b[0]) return a[0] - b[0];
      return a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0;
    }

    /* Rows remember the order the renderer drew them in, so "unsorted" can
     * put them back exactly — and so equal keys keep a stable order instead of
     * shuffling on every poll. */
    function stampOrder(body) {
      [...body.rows].forEach((row, i) => {
        if (row.dataset.order === undefined) row.dataset.order = String(i);
      });
    }

    let sorting = false;
    function applySort(table) {
      const body = table.tBodies[0];
      if (!body || !table.tHead) return;
      const rows = [...body.rows];
      // Group headers and the empty-state row are structure, not data.
      if (rows.some(r => r.classList.contains('domain-head'))) return;
      if (rows.length < 2 || rows.some(r => r.querySelector('.empty-state'))) return;
      stampOrder(body);
      const state = sortState.get(tableKey(table));

      const sorted = rows.slice().sort((a, b) => {
        if (state) {
          const ka = cellValue(a, state.index);
          const kb = cellValue(b, state.index);
          // An empty cell has nothing to order by: it sinks in both directions.
          if ((ka[0] === 3) !== (kb[0] === 3)) return ka[0] === 3 ? 1 : -1;
          const c = compareKeys(ka, kb);
          if (c !== 0) return state.dir === 'asc' ? c : -c;
        }
        return +a.dataset.order - +b.dataset.order;
      });
      sorting = true;
      if (sorted.some((row, i) => row !== rows[i])) {
        for (const row of sorted) body.append(row);
      }
      [...table.tHead.rows[0].cells].forEach((th, i) => {
        th.classList.toggle('sorted-asc', !!state && i === state.index && state.dir === 'asc');
        th.classList.toggle('sorted-desc', !!state && i === state.index && state.dir === 'desc');
      });
      sorting = false;
    }

    function applyAllSorts() {
      document.querySelectorAll('table').forEach(applySort);
    }

    /* ANY RENDER, NOT JUST THE POLL. The search box, a tab's own refresh and
     * the poll all replace rows, and only the poll used to put the sort back.
     * Watching the table bodies catches every one of them; `sorting` keeps the
     * sorter's own moves from waking it again. */
    new MutationObserver((mutations) => {
      if (sorting) return;
      const tables = new Set();
      for (const m of mutations) {
        const table = m.target.closest && m.target.closest('table');
        if (table) tables.add(table);
      }
      tables.forEach(applySort);
    }).observe(document.body, { childList: true, subtree: true });

    /* One click cycles the column: ▼ descending, ▲ ascending, then back to
     * the order the engine sent. A different column starts again at ▼. */
    document.addEventListener('click', (ev) => {
      const th = ev.target.closest('thead th');
      if (!th) return;
      const table = th.closest('table');
      if (!table || !table.tHead) return;
      const index = [...th.parentElement.cells].indexOf(th);
      const key = tableKey(table);
      if (!key) return;
      const current = sortState.get(key);
      if (!current || current.index !== index) {
        sortState.set(key, { index, dir: 'desc' });
      } else if (current.dir === 'desc') {
        sortState.set(key, { index, dir: 'asc' });
      } else {
        sortState.delete(key);
      }
      saveSorts();
      applySort(table);
    });

