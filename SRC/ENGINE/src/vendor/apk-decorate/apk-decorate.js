// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
/* 😀 APK DECORATE — right-click any piece of text, give it an emoji and a note.

   The site prints things it discovered; the operator knows what they ARE.
   "3Dconnexion SpaceNavigator" is the 🕹️ on the CAD desk; "Arturia MicroLab"
   is the 🎹 under the monitor. Right-click the words anywhere a page loads this
   module, pick an emoji, write a note. Every place that prints the same words
   (normalised: trimmed, inner whitespace collapsed) wears the same emoji, with
   the note as its tooltip — in every window, for everyone on the bench.

   ONE STORE, one writer: the OS API, GET/POST /api/os/decorations
   (WEB.OsApi osapi/decorations.py). A page on another origin (the Discovery
   Engine on :8120) points it at the OS with APKDecorate.setUrl(). The POST is
   sent as text/plain so it needs no CORS preflight.

   NOTHING IS INSERTED INTO THE TEXT. A decorated element gets
   data-apk-deco="<emoji>" and the emoji is drawn by ::before, so textContent
   stays the words — a table that re-renders every three seconds is matched
   again on the next mutation, and a copy of the cell copies only the cell.

   A specific menu still wins: anything that handles its own contextmenu and
   stops propagation keeps it. Shift+right-click is always the browser's menu.
   An element may name its words with data-apk-deco-text (an icon tile whose
   textContent also holds a subtitle).

       APKDecorate.get(text)        -> {emoji, note, at} | null
       APKDecorate.edit(text, x, y) -> open the editor for those words
       APKDecorate.onChange(fn)     -> fn(items) after every load or save
       APKDecorate.setUrl(url)      -> where the store is; reloads */
(function () {
    'use strict';
    if (typeof window === 'undefined' || window.APKDecorate) return;

    const MAX = 200;
    const QUICK = ['🎮', '🕹️', '🎹', '🎛️', '🎚️', '🎧', '🎤', '🔊', '📟', '🔬', '📡', '🖥️',
                   '⌨️', '🖱️', '💡', '🔌', '🔧', '📌', '⭐', '❤️', '✅', '⚠️', '❌', '🏷️'];
    const norm = (t) => String(t == null ? '' : t).split(/\s+/).filter(Boolean).join(' ').slice(0, MAX);

    let url = window.APK_DECORATIONS_URL || '/api/os/decorations';
    let items = {};
    const listeners = [];
    const channel = ('BroadcastChannel' in window) ? new BroadcastChannel('apk-decorations') : null;

    function changed() {
        listeners.forEach((fn) => { try { fn(items); } catch (_) { /* a listener's fault is its own */ } });
        schedule();
    }

    async function load() {
        try {
            const r = await fetch(url, { cache: 'no-store' });
            if (!r.ok) return;
            const doc = await r.json();
            if (doc && doc.items && typeof doc.items === 'object') {
                items = doc.items;
                changed();
            }
        } catch (_) { /* no OS API reachable: the page still works, undecorated */ }
    }

    async function save(text, emoji, note) {
        const key = norm(text);
        if (!key) return false;
        try {
            const r = await fetch(url, {
                method: 'POST',
                headers: { 'Content-Type': 'text/plain' },
                body: JSON.stringify({ text: key, emoji, note }),
            });
            const body = await r.json().catch(() => ({}));
            if (!r.ok) { alert(`Not saved: ${body.error || r.status}`); return false; }
            if (body.decoration) items[key] = body.decoration; else delete items[key];
            changed();
            if (channel) channel.postMessage('changed');
            return true;
        } catch (e) {
            alert(`Not saved — the OS API did not answer at ${url}`);
            return false;
        }
    }

    /* ── DRAWING ─────────────────────────────────────────────────────────── */
    const SKIP = new Set(['SCRIPT', 'STYLE', 'TEXTAREA', 'INPUT', 'SELECT', 'OPTION', 'TEMPLATE', 'SVG', 'CANVAS', 'IFRAME']);
    function keyOf(el) {
        if (el.hasAttribute('data-apk-deco-text')) return norm(el.getAttribute('data-apk-deco-text'));
        const t = el.textContent;
        return t && t.length <= MAX * 2 ? norm(t) : '';
    }
    function decorate(el, d) {
        if (el.getAttribute('data-apk-deco') !== (d.emoji || '·')) el.setAttribute('data-apk-deco', d.emoji || '·');
        if (!el.hasAttribute('data-apk-deco-title0')) el.setAttribute('data-apk-deco-title0', el.getAttribute('title') || '');
        const tip = d.note || '';
        if (el.getAttribute('title') !== tip && tip) el.setAttribute('title', tip);
        el.toggleAttribute('data-apk-deco-note', Boolean(tip));
    }
    function undecorate(el) {
        el.removeAttribute('data-apk-deco');
        el.removeAttribute('data-apk-deco-note');
        if (el.hasAttribute('data-apk-deco-title0')) {
            const t0 = el.getAttribute('data-apk-deco-title0');
            if (t0) el.setAttribute('title', t0); else el.removeAttribute('title');
            el.removeAttribute('data-apk-deco-title0');
        }
    }
    function apply() {
        if (!document.body) return;
        const want = new Set();
        if (Object.keys(items).length) {
            for (const el of document.body.querySelectorAll('*')) {
                if (SKIP.has(el.tagName.toUpperCase())) continue;
                // A label is a leaf or nearly: reading textContent of every
                // container would be quadratic on a page of tables.
                if (el.childElementCount > 3 && !el.hasAttribute('data-apk-deco-text')) continue;
                if (el.closest('.apk-deco-pop')) continue;
                const k = keyOf(el);
                if (!k || !items[k]) continue;
                // Innermost only: a child that prints the same words carries it.
                let inner = false;
                if (!el.hasAttribute('data-apk-deco-text')) {
                    for (const c of el.children) if (keyOf(c) === k) { inner = true; break; }
                }
                if (inner) continue;
                // A tile that names its words takes them; its own children don't repeat it.
                if (el.parentElement && el.parentElement.closest('[data-apk-deco-text]')
                    && norm(el.parentElement.closest('[data-apk-deco-text]').getAttribute('data-apk-deco-text')) === k) continue;
                want.add(el);
                decorate(el, items[k]);
            }
        }
        for (const el of document.querySelectorAll('[data-apk-deco]')) if (!want.has(el)) undecorate(el);
    }
    let pending = 0;
    function schedule() {
        if (pending) return;
        pending = setTimeout(() => { pending = 0; observer && observer.disconnect(); apply(); observe(); }, 120);
    }
    let observer = null;
    function observe() {
        if (!document.body || !('MutationObserver' in window)) return;
        observer = observer || new MutationObserver(schedule);
        observer.observe(document.body, { childList: true, subtree: true, characterData: true });
    }

    /* ── THE EDITOR ──────────────────────────────────────────────────────── */
    let pop = null;
    function close() { if (pop) { pop.remove(); pop = null; } }
    function esc(s) { return String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c])); }

    function edit(text, x, y) {
        const key = norm(text);
        if (!key) return;
        close();
        const cur = items[key] || {};
        pop = document.createElement('div');
        pop.className = 'apk-deco-pop';
        pop.setAttribute('role', 'dialog');
        pop.innerHTML = `
            <div class="apk-deco-head">Decorate <b>${esc(key)}</b></div>
            <div class="apk-deco-quick">${QUICK.map((e) => `<button type="button" data-e="${e}">${e}</button>`).join('')}</div>
            <label>Emoji <input class="apk-deco-emoji" value="${esc(cur.emoji || '')}" placeholder="any emoji"></label>
            <label>Note <textarea class="apk-deco-note" rows="3" maxlength="2000" placeholder="what it is, where it lives…">${esc(cur.note || '')}</textarea></label>
            <div class="apk-deco-actions">
              <button type="button" class="apk-deco-save">Save</button>
              ${items[key] ? '<button type="button" class="apk-deco-remove">Remove</button>' : ''}
              <button type="button" class="apk-deco-cancel">Cancel</button>
            </div>
            <div class="apk-deco-hint">Same words, same emoji — everywhere. Words typed as the emoji become the note. Every save is logged: <a href="${esc(url)}/log?format=csv" target="_blank" rel="noopener">📜 history (CSV)</a>. Shift+right-click: the browser's menu.</div>`;
        document.body.appendChild(pop);
        const w = pop.offsetWidth, h = pop.offsetHeight;
        pop.style.left = `${Math.max(8, Math.min(x, window.innerWidth - w - 8))}px`;
        pop.style.top = `${Math.max(8, Math.min(y, window.innerHeight - h - 8))}px`;
        const emoji = pop.querySelector('.apk-deco-emoji');
        const note = pop.querySelector('.apk-deco-note');
        pop.querySelectorAll('.apk-deco-quick button').forEach((b) => b.addEventListener('click', () => { emoji.value = b.dataset.e; }));
        pop.querySelector('.apk-deco-save').addEventListener('click', async () => {
            if (await save(key, emoji.value.trim(), note.value.trim())) close();
        });
        const rm = pop.querySelector('.apk-deco-remove');
        if (rm) rm.addEventListener('click', async () => { if (await save(key, '', '')) close(); });
        pop.querySelector('.apk-deco-cancel').addEventListener('click', close);
        pop.addEventListener('keydown', (e) => {
            if (e.key === 'Escape') close();
            if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) pop.querySelector('.apk-deco-save').click();
        });
        emoji.focus();
    }

    /* The words under the pointer: a selection, an element that names its
       words, or the innermost element with a label-sized text. */
    function wordsAt(target) {
        const sel = window.getSelection && String(window.getSelection() || '');
        if (sel && norm(sel) && target && window.getSelection().containsNode(target, true)) return norm(sel);
        const named = target.closest && target.closest('[data-apk-deco-text]');
        if (named) return norm(named.getAttribute('data-apk-deco-text'));
        for (let el = target; el && el !== document.body; el = el.parentElement) {
            const t = norm(el.textContent);
            if (t) return el.textContent.length <= MAX * 2 ? t : '';
        }
        return '';
    }

    document.addEventListener('contextmenu', (e) => {
        if (e.shiftKey || e.defaultPrevented) return;
        const t = e.target instanceof Element ? e.target : (e.target && e.target.parentElement);
        if (!t || t.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"], .apk-deco-pop, [data-apk-deco-skip]')) return;
        const words = wordsAt(t);
        if (!words) return;
        e.preventDefault();
        edit(words, e.clientX, e.clientY);
    });
    document.addEventListener('mousedown', (e) => { if (pop && !pop.contains(e.target)) close(); }, true);

    /* ── STYLE ───────────────────────────────────────────────────────────── */
    const css = `
      [data-apk-deco]::before { content: attr(data-apk-deco) "\\00a0"; font-style: normal; }
      [data-apk-deco-note] { text-decoration: underline dotted; text-underline-offset: 3px; }
      .apk-deco-pop { position: fixed; z-index: 2147483000; width: 300px; padding: 10px 12px;
        background: var(--panel, var(--bg-2, #1b1d22)); color: var(--ink, #e8e8e8);
        border: 1px solid var(--accent, #ff8c1a); border-radius: 8px; box-shadow: 0 8px 30px rgba(0,0,0,.45);
        font: 13px/1.35 system-ui, sans-serif; }
      .apk-deco-pop .apk-deco-head { margin-bottom: 6px; overflow-wrap: anywhere; }
      .apk-deco-pop .apk-deco-quick { display: grid; grid-template-columns: repeat(8, 1fr); gap: 2px; margin-bottom: 8px; }
      .apk-deco-pop .apk-deco-quick button { font-size: 18px; padding: 2px; background: transparent; border: 1px solid transparent; border-radius: 4px; cursor: pointer; }
      .apk-deco-pop .apk-deco-quick button:hover { border-color: var(--accent, #ff8c1a); }
      .apk-deco-pop label { display: block; margin: 4px 0; font-size: 12px; opacity: .85; }
      .apk-deco-pop input, .apk-deco-pop textarea { display: block; width: 100%; box-sizing: border-box; margin-top: 2px;
        background: rgba(0,0,0,.25); color: inherit; border: 1px solid rgba(255,255,255,.2); border-radius: 4px; padding: 4px 6px; font: inherit; }
      .apk-deco-pop .apk-deco-emoji { font-size: 18px; }
      .apk-deco-pop .apk-deco-actions { display: flex; gap: 6px; margin-top: 8px; }
      .apk-deco-pop .apk-deco-actions button { padding: 4px 10px; border-radius: 4px; cursor: pointer;
        border: 1px solid rgba(255,255,255,.25); background: transparent; color: inherit; font: inherit; }
      .apk-deco-pop .apk-deco-save { background: var(--accent, #ff8c1a) !important; color: #111 !important; border-color: transparent !important; }
      .apk-deco-pop .apk-deco-hint { margin-top: 6px; font-size: 11px; opacity: .6; }`;
    function boot() {
        const s = document.createElement('style');
        s.setAttribute('data-apk-decorate', '');
        s.textContent = css;
        document.head.appendChild(s);
        observe();
        load();
        setInterval(load, 15000);
        if (channel) channel.onmessage = () => load();
    }
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot); else boot();

    window.APKDecorate = {
        get: (text) => items[norm(text)] || null,
        edit,
        norm,
        onChange: (fn) => { listeners.push(fn); },
        setUrl: (u) => { if (u && u !== url) { url = u; load(); } },
        all: () => items,
    };
})();
