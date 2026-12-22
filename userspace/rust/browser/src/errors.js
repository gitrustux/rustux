// Pages' errors with their stacks (G1, 2026-12-22): put into every page and
// frame by the browser (sv.rs). Servo reports an uncaught exception without
// its stack, and Gmail's and Drive's "int64" could not be traced without
// one. Each uncaught error and unhandled rejection goes to the browser as a
// console message starting "\u0001rxerr ", a flat JSON object: k (error or
// rejection), m (the message), w (file:line:column), s (the stack).
(function () {
  if (window.__rxerr) return;
  window.__rxerr = true;
  var M = '\u0001rxerr ';
  var log = console.log.bind(console);
  var sent = 0;
  function text(v) {
    try {
      return String(v);
    } catch (_) {
      return '?';
    }
  }
  function send(kind, err, msg, where) {
    if (sent++ > 200) return; // a page throwing in a loop
    try {
      var m = msg || (err && err.message !== undefined ? (err.name ? err.name + ': ' : '') + err.message : text(err));
      var s = err && typeof err.stack === 'string' ? err.stack : '';
      log(M + JSON.stringify({ k: kind, m: text(m).slice(0, 600), w: where || '', s: s.slice(0, 6000) }));
    } catch (_) {}
  }
  window.addEventListener(
    'error',
    function (ev) {
      // (a picture or script that failed to load also arrives here, with
      // neither an error nor a message: not a script error)
      if (!ev || (!ev.error && !ev.message)) return;
      send('error', ev.error, ev.message, ev.filename ? ev.filename + ':' + ev.lineno + ':' + ev.colno : '');
    },
    true
  );
  window.addEventListener(
    'unhandledrejection',
    function (ev) {
      send('rejection', ev ? ev.reason : undefined, null, '');
    },
    true
  );
})();
