// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
/* 🔲 APK ICON SIZE — the one fader that sizes the icons wherever a page groups
   things as icon tiles (Discovery Engine Icons view, the BIM library, …).

   THE SCALE IS THE SHARE OF THE WIDTH ONE TILE TAKES. Fader at 1 → one tile
   fills the row; at ½ → the screen is split, two tiles across; at ¼ → four.
   The page's CSS turns that share into sizes with container units:

       .my-grid  { container-type: inline-size; }
       .my-tile  { width: calc(var(--apk-icon-frac) * (100cqw + GAP) - GAP); }
       .my-glyph { font-size: calc(var(--apk-icon-frac) * 100cqw * .4); }

   so a tile at ½ is exactly half the row less half a gap — two fit.

   AUTO (the default) shows every icon at once: the largest share at which
   the whole grid fits between its top and the bottom of the window, found by
   halving, then the largest whole-column split above that which also fits
   (the wrap makes "fits" non-monotonic). Moving the fader leaves Auto; the ⤢ button returns to it. An icon
   and a card are the same thing — one tile — so there is one size.

       APKIconSize.mount(host, {key, target, min, value, fit}) -> the <label>
         host    element the fader is appended to (a header's action bar)
         key     localStorage name, one per page (default 'apk-icon-size')
         target  element that carries --apk-icon-frac (default <html>)
         min     smallest share (default .05)
         value   share when the operator double-clicks the fader (default .15)
         fit     () => the element that must fit on screen (the visible grid);
                 without it there is no Auto
       APKIconSize.refit()   -> re-fit now (call after the page re-renders tiles)
       APKIconSize.get(key)  -> the remembered share, or 'auto' */
(function () {
    'use strict';
    if (typeof window === 'undefined' || window.APKIconSize) return;

    const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
    function read(key, dflt) {
        try { const v = parseFloat(localStorage.getItem(key)); if (isFinite(v)) return v; } catch (_) { /* private window */ }
        return dflt;
    }
    function write(key, v) { try { localStorage.setItem(key, String(v)); } catch (_) { /* fine */ } }

    function style() {
        if (document.getElementById('apk-icon-size-css')) return;
        const s = document.createElement('style');
        s.id = 'apk-icon-size-css';
        s.textContent = `
.apk-icon-size { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: inherit; white-space: nowrap; }
.apk-icon-size input { width: 120px; accent-color: var(--apk-accent, var(--accent, #f7931e)); cursor: ew-resize; }
.apk-icon-size output { min-width: 3.2em; font-variant-numeric: tabular-nums; opacity: .75; }
.apk-icon-size .apk-icon-auto { font: inherit; padding: 2px 8px; border-radius: 6px; cursor: pointer;
  border: 1px solid var(--apk-border, var(--border, #444)); background: transparent; color: inherit; }
.apk-icon-size .apk-icon-auto.on { background: var(--apk-accent, var(--accent, #f7931e)); color: #111; border-color: transparent; }`;
        document.head.appendChild(s);
    }

    function label(v) {
        const n = 1 / v;
        return Math.abs(n - Math.round(n)) < .04 ? `${Math.round(n)}/row` : `${Math.round(v * 100)}%`;
    }

    function mount(host, opts) {
        const o = opts || {};
        const key = o.key || 'apk-icon-size';
        const target = o.target || document.documentElement;
        const min = o.min || .05;
        style();
        const wrap = document.createElement('label');
        wrap.className = 'apk-icon-size';
        wrap.title = 'ICON SIZE — the share of the width one tile takes: full = one tile across, half = the screen split in two';
        wrap.innerHTML = '<span aria-hidden="true">🔍</span><input type="range" step="0.01" aria-label="Icon size"><output></output>'
            + (o.fit ? '<button type="button" class="apk-icon-auto" title="AUTO — every icon on screen at once, as big as they fit">⤢ Auto</button>' : '');
        const input = wrap.querySelector('input');
        const out = wrap.querySelector('output');
        const autoBtn = wrap.querySelector('.apk-icon-auto');
        let auto = false;
        input.min = String(min);
        input.max = '1';
        const apply = (v, save) => {
            v = clamp(v, min, 1);
            // Snap onto the clean splits (½, ⅓, ¼) so "half" is exactly two across.
            for (const n of [1, 2, 3, 4, 5, 6]) if (Math.abs(v - 1 / n) < .012) v = 1 / n;
            target.style.setProperty('--apk-icon-frac', String(v));
            input.value = String(v);
            out.textContent = auto ? 'auto' : label(v);
            if (save) write(key, v);
        };
        // Fits = the grid's bottom is above the window's bottom with the page
        // scrolled to the top (where the grid's header and tabs sit).
        const fits = (el) => {
            const top = el.getBoundingClientRect().top + window.scrollY;
            return el.scrollHeight <= window.innerHeight - top - 8;
        };
        function refit() {
            if (!auto || !o.fit) return;
            const el = o.fit();
            if (!el || !el.offsetParent) return;
            let lo = min, hi = 1;
            target.style.setProperty('--apk-icon-frac', String(hi));
            if (fits(el)) { apply(hi, false); return; }
            for (let i = 0; i < 10; i++) {
                const mid = (lo + hi) / 2;
                target.style.setProperty('--apk-icon-frac', String(mid));
                if (fits(el)) lo = mid; else hi = mid;
            }
            /* The groups wrap, so "fits" is not monotonic in the share: halving
               can settle below a bigger size that fits. Every whole-column split
               larger than where it settled is tried, biggest first (ROAD-3622). */
            for (let n = 2; 1 / n > lo; n++) {
                target.style.setProperty('--apk-icon-frac', String(1 / n));
                if (fits(el)) { lo = 1 / n; break; }
            }
            target.style.setProperty('--apk-icon-frac', String(lo));
            input.value = String(lo);
            out.textContent = 'auto';
        }
        function setAuto(on) {
            auto = !!(on && o.fit);
            if (autoBtn) autoBtn.classList.toggle('on', auto);
            wrap.classList.toggle('auto', auto);
            if (auto) { try { localStorage.setItem(key, 'auto'); } catch (_) { /* fine */ } refit(); }
        }
        const saved = (() => { try { return localStorage.getItem(key); } catch (_) { return null; } })();
        apply(read(key, o.value || .15), false);
        setAuto(o.fit && (saved == null || saved === 'auto'));
        input.addEventListener('input', () => { setAuto(false); apply(parseFloat(input.value), true); });
        input.addEventListener('dblclick', () => { setAuto(false); apply(o.value || .15, true); });
        if (autoBtn) autoBtn.addEventListener('click', () => setAuto(true));
        let t = 0;
        window.addEventListener('resize', () => { clearTimeout(t); t = setTimeout(refit, 120); });
        refits.push(refit);
        if (host) host.appendChild(wrap);
        return wrap;
    }

    const refits = [];
    window.APKIconSize = {
        mount,
        refit: () => refits.forEach((f) => f()),
        get: (key) => { try { return localStorage.getItem(key || 'apk-icon-size'); } catch (_) { return null; } },
    };
})();
