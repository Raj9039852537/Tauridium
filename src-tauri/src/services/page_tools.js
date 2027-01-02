(function () {
  if (window.top !== window || window.__tauridiumPageTools) return;
  window.__tauridiumPageTools = true;
  var go = window.location.assign.bind(window.location);
  var BASE = "tauridium-page://__NONCE__/";

  // Alt+click on a link (or anything inside one) opens it in the default browser.
  window.addEventListener("click", function (e) {
    if (!e.isTrusted || !e.altKey || e.ctrlKey || e.shiftKey || e.metaKey || e.button !== 0) return;
    var path = e.composedPath ? e.composedPath() : [];
    for (var i = 0; i < path.length; i++) {
      var node = path[i];
      if (node && node.tagName && node.tagName.toLowerCase() === "a" && typeof node.href === "string" && /^https?:/i.test(node.href)) {
        e.preventDefault();
        e.stopImmediatePropagation();
        go(BASE + "open-external?u=" + encodeURIComponent(node.href));
        return;
      }
    }
  }, true);

  // Hover an image and press Ctrl twice to magnify it.
  var pointer = { x: -1, y: -1 };
  var lastCtrl = 0;
  window.addEventListener("mousemove", function (e) { pointer.x = e.clientX; pointer.y = e.clientY; }, { capture: true, passive: true });

  function imageUrlAt(x, y) {
    if (x < 0 || y < 0) return null;
    var list = document.elementsFromPoint(x, y);
    for (var i = 0; i < list.length; i++) {
      var el = list[i];
      var box = el.getBoundingClientRect();
      if (box.width < 24 || box.height < 24) continue;
      if (el.tagName === "IMG" && (el.currentSrc || el.src)) return el.currentSrc || el.src;
      var bg = window.getComputedStyle(el).backgroundImage;
      var match = bg && bg !== "none" && /url\(["']?([^"')]+)["']?\)/.exec(bg);
      if (match) return new URL(match[1], document.baseURI).href;
    }
    return null;
  }

  var open = null;
  function close() {
    if (!open) return;
    window.removeEventListener("keydown", open.keys, true);
    open.root.remove();
    open = null;
  }

  function magnify(src) {
    close();
    var root = document.createElement("div");
    root.setAttribute("style", "all:initial;position:fixed;inset:0;z-index:2147483647;background:rgba(0,0,0,.88);overflow:hidden;cursor:grab;");
    var img = document.createElement("img");
    img.setAttribute("style", "all:initial;position:absolute;left:0;top:0;transform-origin:0 0;user-select:none;-webkit-user-drag:none;max-width:none;");
    img.draggable = false;
    var x = 0, y = 0, scale = 1, fit = 1;
    function apply() { img.style.transform = "translate(" + x + "px," + y + "px) scale(" + scale + ")"; }
    function fitToWindow() {
      var w = img.naturalWidth || 1, h = img.naturalHeight || 1;
      fit = Math.min(window.innerWidth * 0.94 / w, window.innerHeight * 0.94 / h);
      scale = fit;
      x = (window.innerWidth - w * scale) / 2;
      y = (window.innerHeight - h * scale) / 2;
      apply();
    }
    img.onload = fitToWindow;
    img.src = src;
    var hint = document.createElement("div");
    hint.textContent = "Scroll to zoom \u00b7 drag to move \u00b7 double-click to reset \u00b7 Esc to close";
    hint.setAttribute("style", "all:initial;position:absolute;left:50%;bottom:12px;transform:translateX(-50%);color:#ddd;font:12px sans-serif;background:rgba(0,0,0,.55);padding:4px 10px;border-radius:10px;pointer-events:none;");
    root.appendChild(img);
    root.appendChild(hint);
    root.addEventListener("wheel", function (e) {
      e.preventDefault();
      var next = Math.min(Math.max(scale * Math.exp(-e.deltaY * 0.0015), fit * 0.2), 40);
      var k = next / scale;
      x = e.clientX - (e.clientX - x) * k;
      y = e.clientY - (e.clientY - y) * k;
      scale = next;
      apply();
    }, { passive: false });
    var drag = null, moved = false;
    root.addEventListener("mousedown", function (e) {
      if (e.button !== 0) return;
      drag = { x: e.clientX - x, y: e.clientY - y };
      moved = false;
      root.style.cursor = "grabbing";
      e.preventDefault();
    });
    window.addEventListener("mousemove", function (e) {
      if (!drag || !open) return;
      moved = true;
      x = e.clientX - drag.x;
      y = e.clientY - drag.y;
      apply();
    }, true);
    window.addEventListener("mouseup", function () { drag = null; if (open) root.style.cursor = "grab"; }, true);
    root.addEventListener("click", function (e) {
      if (!moved && e.target === root) close();
    });
    root.addEventListener("dblclick", function (e) {
      e.preventDefault();
      if (Math.abs(scale - fit) < 0.001) { scale = 1; x = e.clientX - (e.clientX - x) / fit; y = e.clientY - (e.clientY - y) / fit; apply(); }
      else fitToWindow();
    });
    function keys(e) {
      if (e.key === "Escape") { e.preventDefault(); e.stopImmediatePropagation(); close(); }
    }
    window.addEventListener("keydown", keys, true);
    (document.body || document.documentElement).appendChild(root);
    open = { root: root, keys: keys };
  }

  window.addEventListener("keydown", function (e) {
    if (!e.isTrusted) return;
    if (e.key !== "Control") { lastCtrl = 0; return; }
    if (e.repeat) return;
    var now = Date.now();
    if (lastCtrl && now - lastCtrl < 450) {
      lastCtrl = 0;
      var src = imageUrlAt(pointer.x, pointer.y);
      if (src) magnify(src);
    } else {
      lastCtrl = now;
    }
  }, true);
})();
