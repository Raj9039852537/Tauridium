(function() {
  var ytHosts = ['youtube.com','www.youtube.com','m.youtube.com','music.youtube.com','youtube-nocookie.com','www.youtube-nocookie.com'];
  if (ytHosts.indexOf(location.hostname) < 0) return;
  var apply = Reflect.apply, owns = Object.prototype.hasOwnProperty, define = Object.defineProperty, isArray = Array.isArray;
  var ads = ['adPlacements', 'adSlots', 'playerAds', 'adBreakHeartbeatParams'];
  var marks = ['responseContext', 'playabilityStatus', 'streamingData', 'videoDetails'];
  function plain(o) { return o !== null && typeof o === 'object' && !isArray(o); }
  function youtubes(o) { for (var i = 0; i < marks.length; i++) if (apply(owns, o, [marks[i]])) return true; return false; }
  function strip(o) {
    if (!plain(o) || !youtubes(o)) return false;
    var cut = false;
    for (var i = 0; i < ads.length; i++) if (apply(owns, o, [ads[i]])) { delete o[ads[i]]; cut = true; }
    return cut;
  }
  function prune(v) {
    try {
      if (isArray(v)) { for (var i = 0; i < v.length && i < 8; i++) { strip(v[i]); if (plain(v[i]) && plain(v[i].playerResponse)) strip(v[i].playerResponse); } }
      else if (plain(v)) { strip(v); if (plain(v.playerResponse)) strip(v.playerResponse); }
    } catch (e) {}
    return v;
  }
  try {
    var p = JSON.parse;
    if (typeof p === 'function') define(JSON, 'parse', { value: function() { return prune(apply(p, JSON, arguments)); }, writable: true, enumerable: false, configurable: true });
  } catch (e) {}
  try {
    if (typeof Response === 'function' && typeof Response.prototype.json === 'function') {
      var j = Response.prototype.json, then = Promise.prototype.then;
      define(Response.prototype, 'json', { value: function() { return apply(then, apply(j, this, []), [prune]); }, writable: true, enumerable: true, configurable: true });
    }
  } catch (e) {}
  ['ytInitialPlayerResponse', 'ytInitialData'].forEach(function(name) {
    try {
      if (apply(owns, window, [name])) return;
      var held;
      define(window, name, {
        get: function() { return held; },
        set: function(v) { held = prune(v); },
        enumerable: true, configurable: true
      });
    } catch (e) {}
  });
  var heldMute = new WeakMap();
  var playerCache = new WeakMap();
  var lastCheckAt = new WeakMap();
  function checkAd(video, force) {
    if (!(video instanceof HTMLVideoElement)) return;
    var now = Date.now();
    if (!force && (now - (lastCheckAt.get(video) || 0)) < 350) return;
    lastCheckAt.set(video, now);
    var player = playerCache.get(video);
    if (player === undefined) {
      player = video.closest('.html5-video-player') || null;
      playerCache.set(video, player);
    }
    var ad = !!player && player.classList.contains('ad-showing');
    var was = heldMute.get(video);
    try {
      if (ad) {
        if (!was) { heldMute.set(video, { muted: video.muted }); video.muted = true; }
        var skip = player.querySelector('.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern');
        if (skip) skip.click();
      } else if (was) {
        heldMute.delete(video); video.muted = was.muted;
      }
    } catch (err) {}
  }
  ['playing', 'durationchange', 'emptied'].forEach(function(type) {
    document.addEventListener(type, function(e) { checkAd(e.target, true); }, true);
  });
  document.addEventListener('timeupdate', function(e) { checkAd(e.target, false); }, true);
})();
