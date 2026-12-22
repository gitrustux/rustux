// A tab's sound off and on again (the tab's menu and its speaker, G2,
// 2026-12-22): put into every page and frame by the browser (sv.rs). The
// browser calls window.__rxSetMute(true or false) in the tab's page, which
// mutes its audio and video elements, those that start later too, and
// passes it on to its frames; a frame that appears later asks its parent.
// What the page had muted itself stays muted when the tab is unmuted.
// Web Audio is not covered.
(function () {
  if (window.__rxmuteInit) return;
  window.__rxmuteInit = true;
  var on = false;
  function one(e) {
    try {
      if (on) {
        if (!e.__rxm) {
          e.__rxwas = e.muted;
          e.__rxm = true;
        }
        e.muted = true;
      } else if (e.__rxm) {
        e.__rxm = false;
        e.muted = !!e.__rxwas;
      }
    } catch (_) {}
  }
  function all() {
    try {
      var els = document.querySelectorAll('audio,video');
      for (var i = 0; i < els.length; i++) one(els[i]);
    } catch (_) {}
  }
  // (through the iframe elements: 2026-12-22, window.frames[i] did not
  // reach the frame in Servo; one of this page's origin directly, others
  // by a message)
  function frames(msg) {
    var fs;
    try {
      fs = document.querySelectorAll('iframe,frame');
    } catch (_) {
      return;
    }
    for (var i = 0; i < fs.length; i++) {
      var w = null;
      try {
        w = fs[i].contentWindow;
      } catch (_) {}
      if (!w) continue;
      try {
        if (typeof w.__rxSetMute === 'function') {
          w.__rxSetMute(msg.__rxmute);
          continue;
        }
      } catch (_) {}
      try {
        w.postMessage(msg, '*');
      } catch (_) {}
    }
  }
  function set(v) {
    on = !!v;
    all();
    frames({ __rxmute: on });
    return on ? 'muted' : 'unmuted';
  }
  window.__rxSetMute = set;
  // (an element that starts playing, or is made, after the tab was muted)
  ['play', 'playing', 'loadstart', 'volumechange'].forEach(function (k) {
    document.addEventListener(
      k,
      function (ev) {
        var e = ev.target;
        if (on && e && (e.tagName === 'AUDIO' || e.tagName === 'VIDEO') && !e.muted) one(e);
      },
      true
    );
  });
  window.addEventListener('message', function (ev) {
    var d = ev.data;
    if (!d || typeof d !== 'object') return;
    // (from whichever window: a page can unmute its own elements anyway)
    if (typeof d.__rxmute === 'boolean' && window.parent !== window) set(d.__rxmute);
    else if (d.__rxmuteAsk === 1 && on && ev.source) {
      try {
        ev.source.postMessage({ __rxmute: true }, '*');
      } catch (_) {}
    }
  });
  if (window.parent !== window) {
    try {
      window.parent.postMessage({ __rxmuteAsk: 1 }, '*');
    } catch (_) {}
  }
})();
