(function () {
  if (window.top !== window) return;
  var go = window.location.assign.bind(window.location);
  window.addEventListener("keydown", function (e) {
    if (!e.isTrusted || !e.ctrlKey || e.altKey || e.metaKey) return;
    var key = e.key.toLowerCase();
    var action = e.shiftKey
      ? (key === "t" ? "reopen" : null)
      : { t: "new", w: "close", l: "address", pageup: "previous", pagedown: "next", h: "history" }[key];
    if (!action || !(__BROWSER__ || /^(close|previous|next|address)$/.test(action))) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    go("tauridium-tab://__NONCE__/" + action);
  }, true);
})();
