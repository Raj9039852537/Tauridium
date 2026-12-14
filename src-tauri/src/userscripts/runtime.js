(function () {
  "use strict";
  if (window.top !== window) return;
  var CFG = __CONFIG__;
  var href = String(location.href).split("#")[0];
  var hit = function (list) { return list.some(function (p) { try { return new RegExp(p).test(href); } catch (_) { return false; } }); };
  if (!hit(CFG.include) || hit(CFG.exclude)) return;

  // Captured before any page code runs, so the page cannot observe the token.
  var stringify = JSON.stringify, parse = JSON.parse;
  var host = window.chrome && window.chrome.webview;
  var post = host ? host.postMessage.bind(host) : null;
  var bare = function (source) { return Object.assign(Object.create(null), source); };
  var send = function (message) {
    if (!post) throw new Error("Userscript bridge is unavailable");
    post(CFG.prefix + stringify(bare(Object.assign(message, { token: CFG.token }))));
  };

  var pending = new Map();
  var nonce = Math.random().toString(36).slice(2);
  var next = 0;
  Object.defineProperty(window, CFG.reply, {
    value: function (r) {
      var entry = pending.get(r.id);
      if (!entry) return;
      pending.delete(r.id);
      entry(r);
    }
  });

  function request(details) {
    var id = nonce + "-" + (++next);
    var done = false;
    var type = String(details.responseType || "");
    var finish = function (name, value) {
      if (done) return;
      done = true;
      var run = function (fn) { if (typeof fn === "function") { try { fn.call(details, value); } catch (e) { console.error(e); } } };
      run(details[name]);
      run(details.onloadend);
    };
    pending.set(id, function (r) {
      if (r.error) return finish(r.timeout ? "ontimeout" : "onerror", { error: r.error, status: 0, readyState: 4 });
      var out = {
        readyState: 4, status: r.status, statusText: r.statusText, finalUrl: r.finalUrl,
        responseHeaders: r.headers, context: details.context
      };
      try {
        if (type === "arraybuffer" || type === "blob") {
          var bytes = Uint8Array.from(atob(r.body), function (c) { return c.charCodeAt(0); });
          out.response = type === "blob" ? new Blob([bytes], { type: r.contentType }) : bytes.buffer;
        } else {
          out.responseText = r.body;
          if (type === "json") { try { out.response = parse(r.body); } catch (_) { out.response = null; } }
          else out.response = r.body;
        }
      } catch (e) {
        return finish("onerror", { error: String(e), status: r.status, readyState: 4 });
      }
      if (typeof details.onreadystatechange === "function") { try { details.onreadystatechange(out); } catch (e) { console.error(e); } }
      finish("onload", out);
    });
    try {
      var headers = bare(details.headers || {});
      Object.keys(headers).forEach(function (k) { headers[k] = String(headers[k]); });
      var data = details.data == null ? null
        : details.data instanceof URLSearchParams ? details.data.toString() : details.data;
      if (data !== null && typeof data !== "string") throw new Error("Only string request data is supported");
      if (data !== null && details.data instanceof URLSearchParams && !headers["Content-Type"])
        headers["Content-Type"] = "application/x-www-form-urlencoded";
      send({
        op: "xhr", id: id, reply: CFG.reply, method: String(details.method || "GET"),
        url: new URL(String(details.url), location.href).href, headers: headers, data: data,
        binary: type === "arraybuffer" || type === "blob", timeout: Number(details.timeout) || 0
      });
    } catch (e) {
      pending.delete(id);
      setTimeout(function () { finish("onerror", { error: String(e), status: 0, readyState: 4 }); }, 0);
    }
    return {
      abort: function () {
        if (!pending.delete(id)) return;
        finish("onabort", { status: 0, readyState: 4 });
      }
    };
  }

  var values = new Map(Object.entries(CFG.values));
  var getValue = function (k, d) { return values.has(k) ? parse(values.get(k)) : d; };
  var setValue = function (k, v) {
    var text = stringify(v);
    if (text === undefined) return deleteValue(k);
    values.set(String(k), text);
    send({ op: "set", key: String(k), value: text });
  };
  var deleteValue = function (k) { values.delete(String(k)); send({ op: "set", key: String(k), value: null }); };
  var listValues = function () { return Array.from(values.keys()); };

  var addStyle = function (css) {
    var style = document.createElement("style");
    style.textContent = String(css);
    var attach = function () { (document.head || document.documentElement).appendChild(style); };
    if (document.documentElement) attach(); else document.addEventListener("DOMContentLoaded", attach, { once: true });
    return style;
  };
  var clipboard = function (text) { return navigator.clipboard.writeText(String(text)); };
  var openTab = function (url) { window.open(String(url), "_blank", "noopener"); };
  var menu = function () { console.warn("[" + CFG.info.script.name + "] menu commands are not supported in Tauridium"); };
  var promise = function (fn) { return function () { var a = arguments; return new Promise(function (ok) { ok(fn.apply(null, a)); }); }; };

  var GM = {
    info: CFG.info, getValue: promise(getValue), setValue: promise(setValue), deleteValue: promise(deleteValue),
    listValues: promise(listValues), addStyle: promise(addStyle), setClipboard: clipboard, openInTab: promise(openTab),
    registerMenuCommand: menu,
    xmlHttpRequest: function (d) {
      var handle;
      var result = new Promise(function (ok, fail) {
        var copy = Object.assign({}, d);
        var wrap = function (name, settle) { copy[name] = function (r) { if (d[name]) d[name](r); settle(r); }; };
        wrap("onload", ok); wrap("onerror", fail); wrap("ontimeout", fail); wrap("onabort", fail);
        handle = request(copy);
      });
      result.abort = handle.abort;
      return result;
    }
  };

  function script(GM, GM_info, GM_xmlhttpRequest, GM_getValue, GM_setValue, GM_deleteValue, GM_listValues,
    GM_addStyle, GM_setClipboard, GM_openInTab, GM_registerMenuCommand, GM_log, unsafeWindow) {
/*__SOURCE__*/
  }

  function start() {
    // Pages that enforce Trusted Types reject `element.innerHTML = "..."`, which
    // ordinary userscripts rely on (extensions are exempt from that rule).
    if (window.trustedTypes) {
      try { document.createElement("div").innerHTML = "<i></i>"; }
      catch (_) {
        try { window.trustedTypes.createPolicy("default", { createHTML: function (s) { return s; } }); }
        catch (e) { console.warn("[" + CFG.info.script.name + "] page forbids HTML strings", e); }
      }
    }
    try {
      script.call(window, GM, CFG.info, request, getValue, setValue, deleteValue, listValues,
        addStyle, clipboard, openTab, menu, console.log.bind(console), window);
    } catch (e) {
      console.error("[" + CFG.info.script.name + "]", e);
    }
  }

  var ready = function (fn) {
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", fn, { once: true });
    else fn();
  };
  if (CFG.runAt === "document-start") start();
  else if (CFG.runAt === "document-end") ready(start);
  else ready(function () { setTimeout(start, 0); });
})();
