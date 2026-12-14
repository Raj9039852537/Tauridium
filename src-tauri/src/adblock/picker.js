// Element hider and picker, ported from Sift (Raj9039852537/sift, `patched`).
(function() {
  if (window.__officeVeil) return;
  var post = function(message) {
    // Copying stays in the page; the application never writes the clipboard for a site.
    if (message.type === 'veilCopy') {
      try { navigator.clipboard.writeText(message.text); } catch (e) {}
      return;
    }
    try { window.chrome.webview.postMessage('tauridium-veil:' + JSON.stringify(message)); } catch (e) {}
  };
  window.__officeSheet = function(id, css) {
    var all = window.__officeSheets || (window.__officeSheets = {});
    try {
      var made = all[id] || (all[id] = new CSSStyleSheet());
      made.replaceSync(css || '');
      if (document.adoptedStyleSheets.indexOf(made) < 0) document.adoptedStyleSheets = document.adoptedStyleSheets.concat([made]);
    } catch (e) {}
  };

if (!window.__officePrint) (function() {
  window.__officePrint = function(el) {
    var media = /^(IMG|VIDEO|IFRAME)$/.test(el.tagName) ? el : el.querySelector('img,video,iframe');
    var src = media ? (media.getAttribute('src') || '').split('?')[0].slice(0, 200) : '';
    var text = (el.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 160);
    return el.tagName.toLowerCase() + '\n' + src + '\n' + text;
  };
  var parts = function(p) {
    var a = p.indexOf('\n'), b = p.indexOf('\n', a + 1);
    return { tag: p.slice(0, a), src: p.slice(a + 1, b), text: p.slice(b + 1) };
  };
  var words = function(t) {
    var s = {}; t.toLowerCase().split(' ').forEach(function(w) { if (w) s[w] = true; });
    return Object.keys(s);
  };
  var alike = function(el, p) {
    var was = parts(p), now = parts(window.__officePrint(el));
    if (was.tag !== now.tag) return false;
    if (!was.text || !now.text) return !was.text && !now.text && was.src === now.src;
    var a = words(was.text), b = words(now.text), shared = 0;
    a.forEach(function(w) { if (b.indexOf(w) >= 0) shared++; });
    return shared / (a.length + b.length - shared) >= 0.75;
  };
  var guards = [], seen = null;
  var mark = function(el, key, on) {
    var list = (el.getAttribute('data-office-veiled') || '').split(' ').filter(function(k) { return k && k !== key; });
    if (on) list.push(key);
    if (list.length) el.setAttribute('data-office-veiled', list.join(' '));
    else el.removeAttribute('data-office-veiled');
  };
  var pass = function() {
    guards.forEach(function(g) {
      var found = [];
      try { found = Array.prototype.filter.call(document.querySelectorAll(g.s), function(el) { return alike(el, g.p); }); } catch (e) {}
      var said = parts(g.p).text;
      if (!found.length && g.f && said.length >= 4) {
        try {
          var kin = document.querySelectorAll(g.f);
          for (var i = 0; i < kin.length && i < 1000; i++) { if (window.__officePrint(kin[i]) === g.p) found.push(kin[i]); }
        } catch (e) {}
      }
      if (found.length !== 1) found = [];
      document.querySelectorAll('[data-office-veiled~="' + g.k + '"]').forEach(function(el) { if (found.indexOf(el) < 0) mark(el, g.k, false); });
      found.forEach(function(el) { mark(el, g.k, true); });
    });
  };
  var passQueued = false;
  var schedulePass = function() {
    if (passQueued || !guards.length) return;
    passQueued = true;
    (window.requestAnimationFrame || function(cb){ return setTimeout(cb, 16); })(function() {
      passQueued = false;
      pass();
    });
  };
  window.__officeGuard = function(css) {
    guards = [];
    if (!css) return;
    var re = /\/\*office-guard (.*?)\*\//g, m;
    while ((m = re.exec(css))) { try { guards.push(JSON.parse(m[1])); } catch (e) {} }
    if (guards.length && !seen) {
      seen = new MutationObserver(function() { if (guards.length) schedulePass(); });
      seen.observe(document, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ['src','class','id'] });
    }
    pass();
  };
})();

(function() {
  if (window.__officeVeil) return;
  var frame = null, tag = null, selFrame = null, host = null, ui = null;
  var target = null, picked = null, pickedSel = null, pickedAll = false;
  var live = false, under = null, trail = [], all = false, atTop = false;

  function mk(t, css, txt) {
    var n = document.createElement(t);
    if (css) n.style.cssText = css;
    if (txt != null) n.textContent = txt;
    return n;
  }
  function boxCss(color, fill) {
    return 'position:fixed;z-index:2147483646;pointer-events:none;border:2px solid ' + color + ';background:' + fill + ';border-radius:4px;display:none';
  }
  function btn(text, primary) {
    var b = mk('button', 'cursor:pointer;border:0;border-radius:7px;padding:5px 11px;font:600 12px "Segoe UI",sans-serif;color:' + (primary ? '#fff' : '#f2f2f2') + ';background:' + (primary ? '#d93025' : '#333') + ';', text);
    b.type = 'button';
    return b;
  }
  function field(label, readonly) {
    var row = mk('div', 'display:flex;align-items:center;gap:6px');
    row.appendChild(mk('span', 'width:44px;flex:none;color:#9a9a9a;font-size:11px', label));
    var inp = mk('input', 'flex:1;min-width:0;background:#262626;color:#f2f2f2;border:1px solid #3a3a3a;border-radius:6px;padding:5px 8px;font:11.5px ui-monospace,Consolas,monospace;outline:none');
    inp.type = 'text'; inp.spellcheck = false; inp.readOnly = !!readonly;
    row.appendChild(inp);
    var cp = btn('Copy', false);
    row.appendChild(cp);
    return { row: row, input: inp, copy: cp };
  }

  function chrome() {
    if (frame) return;
    frame = mk('div', boxCss('rgba(23,23,23,.9)', 'rgba(23,23,23,.08)') + ';transition:all .06s ease-out');
    tag = mk('div', 'position:absolute;font:500 11px "Segoe UI",sans-serif;color:#fff;background:#171717;padding:2px 7px;border-radius:5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis');
    frame.appendChild(tag);
    selFrame = mk('div', boxCss('#e8710a', 'rgba(232,113,10,.16)'));
    document.documentElement.appendChild(frame);
    document.documentElement.appendChild(selFrame);

    host = mk('div', 'all:initial;position:fixed;z-index:2147483647;left:50%;transform:translateX(-50%);bottom:16px');
    var root = host.attachShadow({ mode: 'closed' });
    var box = mk('div', 'box-sizing:border-box;width:min(680px,94vw);background:#171717;color:#f2f2f2;font:12px/1.4 "Segoe UI",sans-serif;border-radius:12px;box-shadow:0 8px 32px rgba(0,0,0,.38);padding:10px 12px;display:flex;flex-direction:column;gap:7px');
    ['keydown', 'keyup', 'keypress'].forEach(function(k) { box.addEventListener(k, function(e) { e.stopPropagation(); }); });

    var head = mk('div', 'display:flex;align-items:center;gap:8px');
    var title = mk('span', 'font-weight:600;font-size:13px;flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis', 'Hide element');
    var bMove = btn('Move', false);
    var bClose = btn('Done (Esc)', false);
    head.appendChild(title); head.appendChild(bMove); head.appendChild(bClose);

    var fCss = field('CSS', false), fXp = field('XPath', true);
    var status = mk('div', 'color:#b8b8b8;font-size:11.5px;min-height:16px');
    var acts = mk('div', 'display:flex;gap:6px;align-items:center;flex-wrap:wrap');
    var bUp = btn('Parent', false), bDown = btn('Child', false), bClear = btn('Clear', false), bHide = btn('Hide element', true);
    var spacer = mk('div', 'flex:1');
    acts.appendChild(bUp); acts.appendChild(bDown); acts.appendChild(bClear); acts.appendChild(spacer); acts.appendChild(bHide);

    box.appendChild(head); box.appendChild(fCss.row); box.appendChild(fXp.row); box.appendChild(status); box.appendChild(acts);
    root.appendChild(box);
    document.documentElement.appendChild(host);

    ui = { title: title, css: fCss.input, xp: fXp.input, status: status, up: bUp, down: bDown, clear: bClear, hide: bHide };
    bClose.addEventListener('click', function() { off(); });
    bMove.addEventListener('click', function() {
      atTop = !atTop;
      host.style.bottom = atTop ? 'auto' : '16px';
      host.style.top = atTop ? '16px' : 'auto';
    });
    fCss.copy.addEventListener('click', function() { copyText(ui.css.value, fCss.copy); });
    fXp.copy.addEventListener('click', function() { copyText(ui.xp.value, fXp.copy); });
    bUp.addEventListener('click', function() { climb(true); });
    bDown.addEventListener('click', function() { climb(false); });
    bClear.addEventListener('click', function() { clearPick(); });
    bHide.addEventListener('click', function() { hidePicked(); });
    fCss.input.addEventListener('input', function() { check(); });
    fCss.input.addEventListener('keydown', function(e) { if (e.key === 'Enter') { e.preventDefault(); check(); if (!ui.hide.disabled) hidePicked(); } });
    refresh();
  }

  function copyText(text, b) {
    if (!text) return;
    post({ type: 'veilCopy', text: text });
    var was = b.textContent;
    b.textContent = 'Copied';
    setTimeout(function() { b.textContent = 'Copy'; }, 1200);
  }

  function clip(t, n) { return t.length > n ? t.slice(0, n) + '...' : t; }
  function name(el) {
    var s = el.getAttribute && (el.getAttribute('aria-label') || el.getAttribute('title'));
    if (s && s.trim()) return clip(s.trim(), 40);
    var t = el.tagName.toLowerCase();
    var known = { nav:'Navigation', header:'Header', footer:'Footer', aside:'Sidebar', form:'Form', dialog:'Dialog', video:'Video', img:'Image', button:'Button', iframe:'Embed' };
    if (known[t]) return known[t];
    var txt = (el.innerText || '').trim().replace(/\s+/g, ' ');
    return txt ? clip(txt, 40) : t;
  }
  function steady(c) { return /^[a-zA-Z][\w-]{2,29}$/.test(c) && !/\d{3,}/.test(c) && !/^(css|sc|jsx|emotion|svelte|styles?)-/.test(c); }
  function steadyId(id) { return /^[a-zA-Z][\w-]{0,59}$/.test(id) && !/\d{3,}/.test(id); }
  function only(sel, el) { try { var q = document.querySelectorAll(sel); return q.length === 1 && q[0] === el; } catch (e) { return false; } }
  function step(node) {
    var tn = node.tagName.toLowerCase(), p = node.parentElement;
    if (!p) return tn;
    var kin = Array.prototype.filter.call(p.children, function(c) { return c.tagName === node.tagName; });
    return tn + ':nth-of-type(' + (kin.indexOf(node) + 1) + ')';
  }
  function path(el, anchored) {
    var parts = [], node = el;
    while (node && node.nodeType === 1 && node !== document.documentElement) {
      if (node === document.body) { parts.unshift('body'); break; }
      if (anchored && node !== el && node.id && steadyId(node.id) && only('#' + CSS.escape(node.id), node)) {
        parts.unshift('#' + CSS.escape(node.id)); break;
      }
      var here = step(node);
      if (node === el) {
        var cls = (typeof el.className === 'string' ? el.className.trim().split(/\s+/) : []).filter(steady).slice(0, 2);
        if (cls.length) here = here.replace(/:nth-of-type/, '.' + cls.map(CSS.escape).join('.') + ':nth-of-type');
      }
      parts.unshift(here);
      node = node.parentElement;
    }
    return parts.join(' > ');
  }
  function pattern(el) {
    var cls = (typeof el.className === 'string' ? el.className.trim().split(/\s+/) : []).filter(steady).slice(0, 6);
    return cls.length ? el.tagName.toLowerCase() + '.' + cls.map(CSS.escape).join('.') : '';
  }
  function selectorFor(el) {
    if (el.id && steadyId(el.id) && only('#' + CSS.escape(el.id), el)) return { s: '#' + CSS.escape(el.id) };
    var p = window.__officePrint(el);
    var anc = path(el, true);
    if (only(anc, el)) return { s: anc, p: p };
    var full = path(el, false);
    return only(full, el) ? { s: full, p: p } : null;
  }
  function xpathFor(el) {
    if (el.id && steadyId(el.id)) {
      var q = '//*[@id="' + el.id + '"]';
      try {
        if (document.evaluate('count(' + q + ')', document, null, XPathResult.NUMBER_TYPE, null).numberValue === 1) return q;
      } catch (e) {}
    }
    var parts = [];
    for (var n = el; n && n.nodeType === 1; n = n.parentElement) {
      var tn = n.tagName.toLowerCase(), html = n.namespaceURI === 'http://www.w3.org/1999/xhtml';
      var same = n.parentElement ? Array.prototype.filter.call(n.parentElement.children, function(c) { return c.tagName === n.tagName; }) : [n];
      var seg = html ? tn : "*[name()='" + tn + "']";
      if (same.length > 1) seg += '[' + (same.indexOf(n) + 1) + ']';
      parts.unshift(seg);
      if (n === document.documentElement) break;
    }
    return '/' + parts.join('/');
  }

  function putBox(box, el) {
    var r = el.getBoundingClientRect();
    box.style.display = 'block';
    box.style.left = r.left + 'px'; box.style.top = r.top + 'px';
    box.style.width = r.width + 'px'; box.style.height = r.height + 'px';
    return r;
  }
  function place(el) {
    var r = putBox(frame, el);
    var n = all && pattern(el) ? document.querySelectorAll(pattern(el)).length : 0;
    tag.textContent = name(el) + (all ? (n > 1 ? ' - all ' + n + ' like it' : '') : '');
    tag.style.top = r.top >= 26 ? '-21px' : '3px';
    tag.style.left = Math.max(2, -r.left + 4) + 'px';
  }

  // Keeps the panel in step with the hovered or selected element.
  function refresh() {
    if (!ui) return;
    var el = picked || target;
    var busy = !!picked;
    ui.up.disabled = ui.down.disabled = ui.clear.disabled = !busy;
    ui.css.readOnly = !busy;
    ui.css.style.opacity = busy ? '1' : '.65';
    ui.xp.style.opacity = busy ? '1' : '.65';
    if (!el) {
      ui.title.textContent = 'Hide element';
      ui.css.value = ''; ui.xp.value = '';
      ui.status.textContent = 'Move over the page and click an element to select it.';
      ui.hide.disabled = true;
      return;
    }
    ui.title.textContent = (busy ? 'Selected: ' : 'Under cursor: ') + name(el);
    ui.xp.value = xpathFor(el);
    if (busy) {
      ui.css.value = pickedSel ? pickedSel.s : '';
      check();
    } else {
      var sel = all ? { s: pattern(el) } : selectorFor(el);
      ui.css.value = sel && sel.s ? sel.s : '(no unique selector - click to select, then edit)';
      ui.status.textContent = 'Click to select. Alt+Click selects all similar. Esc to stop.';
      ui.hide.disabled = true;
    }
  }
  function check() {
    var v = ui.css.value.trim(), n = 0, ok = false;
    if (v) { try { n = document.querySelectorAll(v).length; ok = true; } catch (e) {} }
    ui.status.textContent = !v ? 'No unique selector for this element - type one or use Parent.'
      : !ok ? 'Not a valid CSS selector.'
      : n === 0 ? 'Matches nothing on this page.'
      : n === 1 ? 'Matches 1 element. Press Hide element to hide it.'
      : 'Matches ' + n + ' elements - all of them will be hidden.';
    ui.hide.disabled = !(ok && n > 0);
  }

  function setPicked(el, wantAll) {
    picked = el; pickedAll = !!wantAll;
    pickedSel = wantAll ? { s: pattern(el) } : selectorFor(el);
    if (!pickedSel) pickedSel = { s: '' };
    putBox(selFrame, el);
    refresh();
  }
  function clearPick() {
    picked = null; pickedSel = null; pickedAll = false; trail = [];
    if (selFrame) selFrame.style.display = 'none';
    refresh();
  }
  function climb(up) {
    var base = picked || target;
    if (!base) return;
    if (up) {
      var p = base.parentElement;
      if (!p || p === document.body || p === document.documentElement) return;
      trail.push(base); base = p;
    } else {
      if (!trail.length) return;
      base = trail.pop();
    }
    if (picked) setPicked(base, pickedAll);
    else { target = base; place(base); refresh(); }
  }
  function hidePicked() {
    if (!picked || !ui) return;
    var v = ui.css.value.trim();
    if (!v) return;
    var computed = !!pickedSel && pickedSel.s === v;
    var xp = '';
    try { var q = document.querySelectorAll(v); if (q.length === 1) xp = xpathFor(q[0]); } catch (e) { return; }
    var label = pickedAll ? 'All like "' + name(picked) + '"' : (computed ? name(picked) : 'Custom: ' + clip(v, 30));
    post({ type: 'veilHide', selector: v, print: computed && !pickedAll && pickedSel.p ? pickedSel.p : '', label: label, xpath: xp });
    clearPick();
    target = null; under = null;
    if (frame) frame.style.display = 'none';
    refresh();
  }

  function inPanel(e) {
    var p = e.composedPath ? e.composedPath() : [];
    return !!host && p.indexOf(host) >= 0;
  }
  function onMove(e) {
    if (!live || inPanel(e)) return;
    all = e.altKey;
    var el = document.elementFromPoint(e.clientX, e.clientY);
    if (!el || el === frame || el === selFrame || el === host || el === document.documentElement || el === document.body) return;
    if (el === under && target) { place(target); return; }
    under = el; trail = []; target = el; place(el);
    if (!picked) refresh();
  }
  function onKey(e) {
    if (!live) return;
    if (e.type === 'keydown' && e.key === 'Escape') {
      e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation();
      off();
      return;
    }
    if (inPanel(e)) return;
    if (e.key === 'Alt') { all = e.type === 'keydown'; if (target) place(target); return; }
    if (e.type !== 'keydown') return;
    if (e.key === 'ArrowUp') { e.preventDefault(); e.stopPropagation(); climb(true); }
    else if (e.key === 'ArrowDown') { e.preventDefault(); e.stopPropagation(); climb(false); }
    else if (e.key === 'Enter' && picked && ui && !ui.hide.disabled) { e.preventDefault(); e.stopPropagation(); hidePicked(); }
  }
  function swallow(e) {
    if (!live || inPanel(e)) return;
    e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation();
  }
  function onPress(e) {
    if (!live || inPanel(e)) return;
    swallow(e);
    var el = target || document.elementFromPoint(e.clientX, e.clientY);
    if (!el || el === frame || el === selFrame || el === host || el === document.documentElement || el === document.body) return;
    setPicked(el, e.altKey && !!pattern(el));
  }
  function onShift() { if (live && picked) putBox(selFrame, picked); }

  var EVS = ['pointerdown','mousedown','pointerup','mouseup','click','contextmenu'];
  function off() {
    if (!live) return;
    live = false; target = null; under = null; trail = []; picked = null; pickedSel = null;
    [frame, selFrame, host].forEach(function(n) { if (n && n.parentNode) n.parentNode.removeChild(n); });
    frame = selFrame = host = tag = ui = null;
    document.documentElement.style.cursor = '';
    document.removeEventListener('mousemove', onMove, true);
    document.removeEventListener('pointermove', onMove, true);
    document.removeEventListener('keydown', onKey, true);
    document.removeEventListener('keyup', onKey, true);
    window.removeEventListener('scroll', onShift, true);
    window.removeEventListener('resize', onShift, true);
    EVS.forEach(function(k) {
      document.removeEventListener(k, k === 'pointerdown' ? onPress : swallow, true);
    });
    post({ type: 'veilOff' });
  }
  window.__officeVeil = {
    isLive: function() { return live; },
    on: function() {
      if (live) return;
      live = true; chrome();
      document.documentElement.style.cursor = 'crosshair';
      document.addEventListener('mousemove', onMove, true);
      document.addEventListener('pointermove', onMove, true);
      document.addEventListener('keydown', onKey, true);
      document.addEventListener('keyup', onKey, true);
      window.addEventListener('scroll', onShift, true);
      window.addEventListener('resize', onShift, true);
      EVS.forEach(function(k) {
        document.addEventListener(k, k === 'pointerdown' ? onPress : swallow, true);
      });
    },
    off: off,
    apply: function(css) {
      window.__officeSheet('office-veil', css);
      window.__officeGuard(css);
    }
  };
})();
})();
