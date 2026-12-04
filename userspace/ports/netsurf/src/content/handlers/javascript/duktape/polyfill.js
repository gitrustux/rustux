/* Polyfiller for Duktape for NetSurf
 *
 * This JavaScript will be loaded into heaps before the generics
 *
 * We only care for the side-effects of this, be careful.
 */

// Production steps of ECMA-262, Edition 6, 22.1.2.1
if (!Array.from) {
  Array.from = (function () {
    var toStr = Object.prototype.toString;
    var isCallable = function (fn) {
      return typeof fn === 'function' || toStr.call(fn) === '[object Function]';
    };
    var toInteger = function (value) {
      var number = Number(value);
      if (isNaN(number)) { return 0; }
      if (number === 0 || !isFinite(number)) { return number; }
      return (number > 0 ? 1 : -1) * Math.floor(Math.abs(number));
    };
    var maxSafeInteger = Math.pow(2, 53) - 1;
    var toLength = function (value) {
      var len = toInteger(value);
      return Math.min(Math.max(len, 0), maxSafeInteger);
    };

    // The length property of the from method is 1.
    return function from(arrayLike/*, mapFn, thisArg */) {
      // 1. Let C be the this value.
      var C = this;

      // 2. Let items be ToObject(arrayLike).
      var items = Object(arrayLike);

      // 3. ReturnIfAbrupt(items).
      if (arrayLike == null) {
        throw new TypeError('Array.from requires an array-like object - not null or undefined');
      }

      // 4. If mapfn is undefined, then let mapping be false.
      var mapFn = arguments.length > 1 ? arguments[1] : void undefined;
      var T;
      if (typeof mapFn !== 'undefined') {
        // 5. else
        // 5. a If IsCallable(mapfn) is false, throw a TypeError exception.
        if (!isCallable(mapFn)) {
          throw new TypeError('Array.from: when provided, the second argument must be a function');
        }

        // 5. b. If thisArg was supplied, let T be thisArg; else let T be undefined.
        if (arguments.length > 2) {
          T = arguments[2];
        }
      }

      // 10. Let lenValue be Get(items, "length").
      // 11. Let len be ToLength(lenValue).
      var len = toLength(items.length);

      // 13. If IsConstructor(C) is true, then
      // 13. a. Let A be the result of calling the [[Construct]] internal method 
      // of C with an argument list containing the single item len.
      // 14. a. Else, Let A be ArrayCreate(len).
      var A = isCallable(C) ? Object(new C(len)) : new Array(len);

      // 16. Let k be 0.
      var k = 0;
      // 17. Repeat, while k < len… (also steps a - h)
      var kValue;
      while (k < len) {
        kValue = items[k];
        if (mapFn) {
          A[k] = typeof T === 'undefined' ? mapFn(kValue, k) : mapFn.call(T, kValue, k);
        } else {
          A[k] = kValue;
        }
        k += 1;
      }
      // 18. Let putStatus be Put(A, "length", len, true).
      A.length = len;
      // 20. Return A.
      return A;
    };
  }());
}

// DOMTokenList formatter, in theory we can remove this if we do the stringifier IDL support

DOMTokenList.prototype.toString = function () {
  if (this.length == 0) {
    return "";
  }

  var ret = this.item(0);
  for (var index = 1; index < this.length; index++) {
    ret = ret + " " + this.item(index);
  }

  return ret;
}

// Inherit the same toString for settable lists
DOMSettableTokenList.prototype.toString = DOMTokenList.prototype.toString;

// Rustica (2026-11-30, W2a): what most scripts use and NetSurf's bindings
// lack, in ECMAScript 5 (Duktape): querySelector(All), getElementsByClassName,
// matches, closest, children, remove, requestAnimationFrame, and
// localStorage and sessionStorage (in memory: kept for the page only)
(function () {
  // Each definition on its own: one that fails (a name the bindings
  // already define, say) must not take the others, or the page's
  // scripts, with it
  var global = (function () { return this; })();
  // The generated bindings define every name in the IDL, unimplemented ones
  // as stubs returning undefined: replaced, as configurable properties
  function def(obj, name, value) {
    try {
      if (obj) Object.defineProperty(obj, name, { value: value, writable: true, configurable: true });
    } catch (e) {}
  }
  function getter(obj, name, get) {
    try {
      if (obj) Object.defineProperty(obj, name, { get: get, configurable: true });
    } catch (e) {}
  }
  function elementsUnder(root, out, test) {
    var e = root.firstElementChild;
    while (e) {
      if (!test || test(e)) out.push(e);
      elementsUnder(e, out, test);
      e = e.nextElementSibling;
    }
    return out;
  }
  function listOf(arr) {
    arr.item = function (i) { return i < this.length ? this[i] : null; };
    return arr;
  }
  function hasClass(e, c) {
    var cn = e.className;
    return typeof cn === 'string' && (' ' + cn.replace(/[\t\r\n\f]/g, ' ') + ' ').indexOf(' ' + c + ' ') >= 0;
  }

  // A selector: groups of compounds joined by combinators
  function parse(sel) {
    var groups = [], cur = [], comp = null, i = 0, n = sel.length, comb = null;
    function newComp() { comp = { tag: null, id: null, cls: [], attrs: [], pseudo: [], comb: comb }; comb = null; cur.push(comp); }
    function ident() {
      var m = /^(?:\\.|[\w -￿-])+/.exec(sel.slice(i));
      if (!m) throw new Error('querySelector: bad selector: ' + sel);
      i += m[0].length;
      return m[0].replace(/\\(.)/g, '$1');
    }
    while (i < n) {
      var ch = sel.charAt(i);
      if (/\s/.test(ch)) {
        while (i < n && /\s/.test(sel.charAt(i))) i++;
        if (comp && i < n && ',>+~'.indexOf(sel.charAt(i)) < 0) { comb = ' '; comp = null; }
        continue;
      }
      if (ch === ',') { groups.push(cur); cur = []; comp = null; comb = null; i++; continue; }
      if (ch === '>' || ch === '+' || ch === '~') { comb = ch; comp = null; i++; continue; }
      if (!comp) newComp();
      if (ch === '*') { i++; continue; }
      if (ch === '#') { i++; comp.id = ident(); continue; }
      if (ch === '.') { i++; comp.cls.push(ident()); continue; }
      if (ch === '[') {
        var end = sel.indexOf(']', i);
        var body = sel.slice(i + 1, end); i = end + 1;
        var m = /^\s*([\w-:]+)\s*(?:([~|^$*]?=)\s*(?:"([^"]*)"|'([^']*)'|([^\s\]]*)))?\s*$/.exec(body);
        if (!m) throw new Error('querySelector: bad selector: ' + sel);
        comp.attrs.push({ name: m[1], op: m[2], val: m[3] !== undefined ? m[3] : (m[4] !== undefined ? m[4] : m[5]) });
        continue;
      }
      if (ch === ':') {
        i++; if (sel.charAt(i) === ':') i++;
        var name = ident(), arg = null;
        if (sel.charAt(i) === '(') {
          var depth = 1, j = i + 1;
          while (j < n && depth) { if (sel.charAt(j) === '(') depth++; else if (sel.charAt(j) === ')') depth--; j++; }
          arg = sel.slice(i + 1, j - 1); i = j;
        }
        comp.pseudo.push({ name: name.toLowerCase(), arg: arg });
        continue;
      }
      comp.tag = ident().toUpperCase();
    }
    groups.push(cur);
    return groups;
  }

  function attrOk(e, a) {
    if (!e.hasAttribute(a.name)) return false;
    if (!a.op) return true;
    var v = e.getAttribute(a.name) || '', w = a.val;
    switch (a.op) {
      case '=': return v === w;
      case '~=': return (' ' + v + ' ').indexOf(' ' + w + ' ') >= 0;
      case '|=': return v === w || v.indexOf(w + '-') === 0;
      case '^=': return w !== '' && v.indexOf(w) === 0;
      case '$=': return w !== '' && v.slice(-w.length) === w;
      case '*=': return w !== '' && v.indexOf(w) >= 0;
    }
    return false;
  }
  function index(e, fromEnd) {
    var k = 1, s = fromEnd ? e.nextElementSibling : e.previousElementSibling;
    while (s) { k++; s = fromEnd ? s.nextElementSibling : s.previousElementSibling; }
    return k;
  }
  function nth(arg, k) {
    arg = arg.replace(/\s/g, '').toLowerCase();
    if (arg === 'odd') return k % 2 === 1;
    if (arg === 'even') return k % 2 === 0;
    var m = /^([+-]?\d*)n([+-]\d+)?$/.exec(arg);
    if (!m) return k === parseInt(arg, 10);
    var a = m[1] === '' || m[1] === '+' ? 1 : (m[1] === '-' ? -1 : parseInt(m[1], 10));
    var b = m[2] ? parseInt(m[2], 10) : 0;
    return a === 0 ? k === b : (k - b) / a >= 0 && (k - b) % a === 0;
  }
  function compOk(e, c) {
    if (c.tag && e.nodeName.toUpperCase() !== c.tag) return false;
    if (c.id && e.id !== c.id) return false;
    for (var i = 0; i < c.cls.length; i++) if (!hasClass(e, c.cls[i])) return false;
    for (i = 0; i < c.attrs.length; i++) if (!attrOk(e, c.attrs[i])) return false;
    for (i = 0; i < c.pseudo.length; i++) {
      var p = c.pseudo[i];
      switch (p.name) {
        case 'first-child': if (e.previousElementSibling) return false; break;
        case 'last-child': if (e.nextElementSibling) return false; break;
        case 'only-child': if (e.previousElementSibling || e.nextElementSibling) return false; break;
        case 'nth-child': if (!nth(p.arg, index(e, false))) return false; break;
        case 'nth-last-child': if (!nth(p.arg, index(e, true))) return false; break;
        case 'not': if (matchesSel(e, p.arg)) return false; break;
        case 'checked': if (!e.hasAttribute('checked') && !e.hasAttribute('selected')) return false; break;
        case 'disabled': if (!e.hasAttribute('disabled')) return false; break;
        case 'enabled': if (e.hasAttribute('disabled')) return false; break;
        case 'empty': if (e.firstChild) return false; break;
        case 'root': if (e.parentNode !== e.ownerDocument) return false; break;
        default: return false; // hover, focus and the rest: not known here
      }
    }
    return true;
  }
  function chainOk(e, chain, k) {
    if (!compOk(e, chain[k])) return false;
    if (k === 0) return true;
    var comb = chain[k].comb, p;
    if (comb === '>') { p = e.parentNode; return !!(p && p.nodeType === 1 && chainOk(p, chain, k - 1)); }
    if (comb === '+') { p = e.previousElementSibling; return !!(p && chainOk(p, chain, k - 1)); }
    if (comb === '~') {
      for (p = e.previousElementSibling; p; p = p.previousElementSibling) if (chainOk(p, chain, k - 1)) return true;
      return false;
    }
    for (p = e.parentNode; p && p.nodeType === 1; p = p.parentNode) if (chainOk(p, chain, k - 1)) return true;
    return false;
  }
  var cache = {};
  function compiled(sel) {
    if (!cache.hasOwnProperty(sel)) cache[sel] = parse(sel);
    return cache[sel];
  }
  function matchesSel(e, sel) {
    var g = compiled(sel);
    for (var i = 0; i < g.length; i++) if (g[i].length && chainOk(e, g[i], g[i].length - 1)) return true;
    return false;
  }
  function qsa(root, sel) { return listOf(elementsUnder(root, [], function (e) { return matchesSel(e, sel); })); }
  function qs(root, sel) {
    var found = null;
    (function walk(r) {
      for (var e = r.firstElementChild; e && !found; e = e.nextElementSibling) {
        if (matchesSel(e, sel)) found = e; else walk(e);
      }
    })(root);
    return found;
  }
  function byClass(root, names) {
    var want = String(names).split(/\s+/).filter(function (s) { return s; });
    return listOf(elementsUnder(root, [], function (e) {
      for (var i = 0; i < want.length; i++) if (!hasClass(e, want[i])) return false;
      return want.length > 0;
    }));
  }
  function docRoot(d) { return { firstElementChild: d.documentElement }; }

  var EP = global.Element && global.Element.prototype;
  var DP = global.Document && global.Document.prototype;
  def(EP, 'querySelectorAll', function (s) { return qsa(this, s); });
  def(EP, 'querySelector', function (s) { return qs(this, s); });
  def(EP, 'getElementsByClassName', function (c) { return byClass(this, c); });
  def(EP, 'matches', function (s) { return matchesSel(this, s); });
  def(EP, 'closest', function (s) {
    for (var e = this; e && e.nodeType === 1; e = e.parentNode) if (matchesSel(e, s)) return e;
    return null;
  });
  getter(EP, 'children', function () {
    var a = []; for (var e = this.firstElementChild; e; e = e.nextElementSibling) a.push(e); return listOf(a);
  });
  getter(EP, 'tagName', function () { return this.nodeName.toUpperCase(); });
  def(EP, 'remove', function () { if (this.parentNode) this.parentNode.removeChild(this); });
  def(DP, 'querySelectorAll', function (s) { return qsa(docRoot(this), s); });
  def(DP, 'querySelector', function (s) { return qs(docRoot(this), s); });
  def(DP, 'getElementsByClassName', function (c) { return byClass(docRoot(this), c); });

  if (typeof global.requestAnimationFrame !== 'function' || global.requestAnimationFrame(function () {}) === undefined) {
    def(global, 'requestAnimationFrame', function (f) {
      return global.setTimeout(function () { f(new Date().getTime()); }, 16);
    });
    def(global, 'cancelAnimationFrame', function (id) { global.clearTimeout(id); });
  }

  function MemoryStorage() { this._d = {}; }
  MemoryStorage.prototype.getItem = function (k) { k = String(k); return this._d.hasOwnProperty(k) ? this._d[k] : null; };
  MemoryStorage.prototype.setItem = function (k, v) { this._d[String(k)] = String(v); };
  MemoryStorage.prototype.removeItem = function (k) { delete this._d[String(k)]; };
  MemoryStorage.prototype.clear = function () { this._d = {}; };
  MemoryStorage.prototype.key = function (i) { var k = Object.keys(this._d); return i < k.length ? k[i] : null; };
  getter(MemoryStorage.prototype, 'length', function () { return Object.keys(this._d).length; });
  if (!global.localStorage) def(global, 'localStorage', new MemoryStorage());
  if (!global.sessionStorage) def(global, 'sessionStorage', new MemoryStorage());

  // Rustica (2026-12-04): a page in a tab of its own is its own parent,
  // top and self (redirect pages call window.parent.location.replace;
  // NetSurf's window had none of them, so the script failed)
  if (typeof global.self === 'undefined') def(global, 'self', global);
  if (typeof global.parent === 'undefined') def(global, 'parent', global);
  if (typeof global.top === 'undefined') def(global, 'top', global);
  if (typeof global.frames === 'undefined') def(global, 'frames', global);
  if (typeof global.opener === 'undefined') def(global, 'opener', null);
})();

// Rustica (2026-12-02, W2a): XMLHttpRequest, on the native __nsFetch,
// __nsFetchPoll and __nsFetchAbort (dukky.c): asynchronous only, to the
// document's own origin only (no CORS yet), GET and POST (the body sent
// URL-encoded; request headers are not sent). The response's status,
// headers and text; responseType 'json' parsed
(function () {
  var global = (function () { return this; })();
  var start = global.__nsFetch, poll = global.__nsFetchPoll, stop = global.__nsFetchAbort;
  if (typeof start !== 'function') return;
  var texts = { 200: 'OK', 201: 'Created', 202: 'Accepted', 204: 'No Content', 206: 'Partial Content',
    301: 'Moved Permanently', 302: 'Found', 304: 'Not Modified', 400: 'Bad Request', 401: 'Unauthorized',
    403: 'Forbidden', 404: 'Not Found', 405: 'Method Not Allowed', 409: 'Conflict', 410: 'Gone',
    429: 'Too Many Requests', 500: 'Internal Server Error', 502: 'Bad Gateway', 503: 'Service Unavailable' };

  function XMLHttpRequest() {
    this.readyState = 0;
    this.status = 0;
    this.statusText = '';
    this.responseText = '';
    this.response = '';
    this.responseURL = '';
    this.responseType = '';
    this.timeout = 0;
    this.withCredentials = false;
    this.onreadystatechange = this.onload = this.onerror = this.onabort = null;
    this.ontimeout = this.onloadend = this.onloadstart = this.onprogress = null;
    this._listeners = {};
    this._headers = '';
    this._id = 0;
  }
  var P = XMLHttpRequest.prototype;
  var states = ['UNSENT', 'OPENED', 'HEADERS_RECEIVED', 'LOADING', 'DONE'];
  for (var i = 0; i < states.length; i++) { XMLHttpRequest[states[i]] = i; P[states[i]] = i; }

  P.open = function (method, url, async) {
    if (async === false) throw new Error('XMLHttpRequest: synchronous requests are not supported');
    if (this._id) { stop(this._id); this._id = 0; }
    this._method = String(method).toUpperCase();
    this._url = String(url);
    this.status = 0; this.statusText = ''; this.responseText = ''; this.response = ''; this._headers = '';
    this._state(1);
  };
  P.setRequestHeader = function () {};
  P.overrideMimeType = function () {};
  P.addEventListener = function (type, fn) {
    if (typeof fn !== 'function') return;
    (this._listeners[type] = this._listeners[type] || []).push(fn);
  };
  P.removeEventListener = function (type, fn) {
    var l = this._listeners[type];
    if (!l) return;
    for (var i = 0; i < l.length; i++) if (l[i] === fn) { l.splice(i, 1); return; }
  };
  P._fire = function (type) {
    var n = this.responseText.length;
    var ev = { type: type, target: this, currentTarget: this, lengthComputable: true, loaded: n, total: n,
               preventDefault: function () {}, stopPropagation: function () {} };
    var h = this['on' + type];
    if (typeof h === 'function') h.call(this, ev);
    var l = (this._listeners[type] || []).slice();
    for (var i = 0; i < l.length; i++) l[i].call(this, ev);
  };
  P._state = function (s) { this.readyState = s; this._fire('readystatechange'); };
  P._fail = function (kind) {
    this.status = 0; this.statusText = ''; this.responseText = ''; this.response = '';
    this._state(4); this._fire(kind); this._fire('loadend');
  };
  P.send = function (body) {
    if (this.readyState !== 1) throw new Error('XMLHttpRequest: send() before open()');
    var self = this, t0 = new Date().getTime();
    var id = start(this._method, this._url, body === undefined || body === null ? null : String(body));
    this._fire('loadstart');
    if (id < 0) {
      if (id === -2 && global.console) console.log('XMLHttpRequest: ' + this._url + ': another origin (not allowed yet)');
      global.setTimeout(function () { self._fail('error'); }, 0);
      return;
    }
    this._id = id;
    function check() {
      if (self._id !== id) return;
      var r = poll(id);
      if (r === undefined) {
        if (self.timeout > 0 && new Date().getTime() - t0 > self.timeout) {
          stop(id); self._id = 0; self._fail('timeout');
        } else {
          global.setTimeout(check, 20);
        }
        return;
      }
      self._id = 0;
      if (!r || r.error) { self._fail('error'); return; }
      self.status = r.status;
      self.statusText = texts[r.status] || '';
      self.responseURL = r.url;
      self._headers = r.headers;
      self._state(2);
      self._state(3);
      self.responseText = r.body;
      if (self.responseType === 'json') {
        try { self.response = JSON.parse(r.body); } catch (e) { self.response = null; }
      } else {
        self.response = r.body;
      }
      self._state(4);
      self._fire('load');
      self._fire('loadend');
    }
    global.setTimeout(check, 0);
  };
  P.abort = function () {
    if (!this._id) return;
    stop(this._id); this._id = 0;
    this.readyState = 0;
    this._fire('abort'); this._fire('loadend');
  };
  P.getResponseHeader = function (name) {
    name = String(name).toLowerCase();
    var lines = this._headers.split('\r\n'), found = null;
    for (var i = 0; i < lines.length; i++) {
      var c = lines[i].indexOf(':');
      if (c > 0 && lines[i].slice(0, c).toLowerCase() === name) {
        var v = lines[i].slice(c + 1).replace(/^\s+/, '');
        found = found === null ? v : found + ', ' + v;
      }
    }
    return found;
  };
  P.getAllResponseHeaders = function () { return this._headers; };

  try {
    Object.defineProperty(global, 'XMLHttpRequest', { value: XMLHttpRequest, writable: true, configurable: true });
  } catch (e) {
    global.XMLHttpRequest = XMLHttpRequest;
  }
})();
