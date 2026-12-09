// Saved passwords (2026-12-09): put into every page by the browser
// (passwords.rs). When a form with a password is sent, the user name and
// password go to the browser, which offers to keep them; on a page with a
// password field the browser fills in the ones it keeps for the site.
// Messages to the browser are console messages starting "\u0001rxpw ".
(function () {
  // (the page itself only: the browser takes the site from its address,
  // a frame's would be another's)
  if (window.__rxpw || window.top !== window) return;
  window.__rxpw = true;
  var M = '\u0001rxpw ';
  function fields(root) {
    return Array.prototype.filter.call((root || document).querySelectorAll('input[type=password]'), function (e) {
      return !e.disabled;
    });
  }
  // The user name: the last text, e-mail or telephone field before the
  // password, in its form if it has one
  function userFor(pw) {
    var all = (pw.form || document).querySelectorAll('input'), u = null;
    for (var i = 0; i < all.length; i++) {
      var e = all[i];
      if (e === pw) break;
      var t = (e.getAttribute('type') || 'text').toLowerCase();
      if ((t === 'text' || t === 'email' || t === 'tel') && !e.disabled) u = e;
    }
    return u;
  }
  function set(e, v) {
    e.value = v;
    e.dispatchEvent(new Event('input', { bubbles: true }));
    e.dispatchEvent(new Event('change', { bubbles: true }));
  }
  var asked = false;
  function ask() {
    if (asked || !fields().length) return;
    asked = true;
    console.log(M + 'ask');
  }
  // The browser's answer: [{u: name, p: password}, ...]
  window.__rxpwFill = function (list) {
    var pws = fields();
    if (!pws.length || !list || !list.length) return;
    var pw = pws[0], uf = userFor(pw), c = list[0];
    if (uf && uf.value) {
      c = null;
      for (var i = 0; i < list.length; i++) if (list[i].u === uf.value) c = list[i];
      if (!c) return;
    }
    if (uf && !uf.value && c.u) set(uf, c.u);
    if (!pw.value) set(pw, c.p);
  };
  var last = '';
  function capture(scope) {
    var pws = fields(scope).filter(function (e) { return e.value; });
    if (!pws.length) return;
    var pw = pws[0], uf = userFor(pw);
    var msg = JSON.stringify({ u: uf ? uf.value : '', p: pw.value });
    if (msg === last) return;
    last = msg;
    console.log(M + 'save ' + msg);
  }
  document.addEventListener('submit', function (ev) { capture(ev.target); }, true);
  // (sites that send with a script: the button pressed, Enter in the field)
  document.addEventListener('click', function (ev) {
    var b = ev.target && ev.target.closest ? ev.target.closest('button, input[type=submit], [role=button]') : null;
    if (b) capture(b.form || document);
  }, true);
  document.addEventListener('keydown', function (ev) {
    if (ev.key === 'Enter' && ev.target && ev.target.type === 'password') capture(ev.target.form || document);
  }, true);
  document.addEventListener('focusin', function (ev) {
    if (ev.target && ev.target.type === 'password') ask();
  }, true);
  document.addEventListener('DOMContentLoaded', ask);
  window.addEventListener('load', function () {
    ask();
    // (fields a page's script adds later)
    setTimeout(ask, 1500);
    setTimeout(ask, 4000);
  });
})();
