// Guacable on Rustica: the same window.GuacableNative bridge the Android,
// iOS and desktop (Electron) wrappers give the site, so its existing
// "running in the app" code works here too. The browser runs this file
// only on pages inside the web app's Scope, before the page's own scripts.
// It adds nothing the page could not do itself: no device access.
(function () {
  "use strict";
  var bridge = window.GuacableNative || {};
  bridge.isNative = function () { return true; };
  bridge.isDesktop = function () { return true; };
  bridge.isElectron = function () { return false; };
  bridge.isRustica = function () { return true; };
  bridge.getPlatform = function () { return "rustica"; };
  // Links outside guacable.com open in the user's default browser: the web
  // app's window sends any address outside its Scope there by itself.
  bridge.openUrl = function (url) { window.open(url, "_blank", "noopener"); };
  // Not on Rustica yet: camera, location and push notifications. The site
  // falls back to its web versions (a file picker for photos, a typed
  // location, no push), as in a desktop browser.
  bridge.hasCamera = function () { return false; };
  bridge.hasLocation = function () { return false; };
  bridge.hasPush = function () { return false; };
  window.GuacableNative = bridge;

  function mark() {
    document.body.classList.add("desktop-app");
    document.body.classList.add("rustica-app");
  }
  if (document.body) { mark(); }
  else { document.addEventListener("DOMContentLoaded", mark); }
})();
