// Media Source Extensions for Servo on Rustux (W5b, 2026-12-08; media.rs
// says how): MediaSource, SourceBuffer and their lists in script, what is
// appended handed to the browser in console messages, the time ranges held
// coming back through window.__rxmse_reply. Fragmented MP4 (H.264, AAC).
(function () {
  'use strict';
  if (window.MediaSource || window.__rxmse_reply) return;
  var log = console.log.bind(console);
  var send = function (s) { log('\u0001rxmse ' + s); };
  var sourceId = function () { return String(Math.floor(Math.random() * 1e9)) + String(Date.now() % 100000); };
  var waiting = {};   // "sid/idx/seq" -> callback
  var seqNo = 1;

  function Emitter() { this.__l = {}; }
  Emitter.prototype.addEventListener = function (t, f) {
    if (!f) return;
    (this.__l[t] = this.__l[t] || []).indexOf(f) < 0 && this.__l[t].push(f);
  };
  Emitter.prototype.removeEventListener = function (t, f) {
    var l = this.__l[t]; if (!l) return;
    var i = l.indexOf(f); if (i >= 0) l.splice(i, 1);
  };
  Emitter.prototype.dispatchEvent = function (e) {
    var self = this, t = e.type;
    try { Object.defineProperty(e, 'target', { value: self, configurable: true }); } catch (x) {}
    try { Object.defineProperty(e, 'currentTarget', { value: self, configurable: true }); } catch (x) {}
    var h = this['on' + t];
    if (typeof h === 'function') { try { h.call(self, e); } catch (x) { setTimeout(function () { throw x; }); } }
    (this.__l[t] || []).slice().forEach(function (f) {
      try { typeof f === 'function' ? f.call(self, e) : f.handleEvent(e); } catch (x) { setTimeout(function () { throw x; }); }
    });
    return true;
  };
  function fire(target, type) { target.dispatchEvent(new Event(type)); }
  function inherit(C) { C.prototype = Object.create(Emitter.prototype); C.prototype.constructor = C; }

  function TimeRanges(r) { this.__r = r || []; }
  TimeRanges.prototype = {
    get length() { return this.__r.length; },
    start: function (i) { if (i >= this.__r.length) throw new DOMException('index', 'IndexSizeError'); return this.__r[i][0]; },
    end: function (i) { if (i >= this.__r.length) throw new DOMException('index', 'IndexSizeError'); return this.__r[i][1]; }
  };

  function base64(u8) {
    var s = '', C = 0x8000;
    for (var i = 0; i < u8.length; i += C) s += String.fromCharCode.apply(null, u8.subarray(i, i + C));
    return btoa(s);
  }

  function supported(type) {
    var t = String(type || '').toLowerCase();
    var m = /^\s*(video|audio)\/mp4\s*(;|$)/.exec(t);
    if (!m) return false;
    // (decoded in software: not past 1080p, nor 60 frames a second past 720p)
    var num = function (k) { var m = new RegExp(k + '\\s*=\\s*"?([0-9.]+)').exec(t); return m ? Number(m[1]) : 0; };
    var h = num('height'), fps = num('framerate');
    if (h > 1080 || (h > 720 && fps > 31)) return false;
    var c = /codecs\s*=\s*"?([^";]*)"?/.exec(t);
    if (!c) return true;
    return c[1].split(',').every(function (x) {
      x = x.trim();
      return /^avc[13]\./.test(x) || /^mp4a\.40\.(2|5|29)$/.test(x) || x === 'mp4a.40';
    });
  }

  function SourceBufferList() { Emitter.call(this); this.__a = []; }
  inherit(SourceBufferList);
  Object.defineProperty(SourceBufferList.prototype, 'length', { get: function () { return this.__a.length; } });
  SourceBufferList.prototype.__set = function () {
    var self = this;
    for (var i = 0; i < 8; i++) delete self[i];
    self.__a.forEach(function (b, i) { self[i] = b; });
  };

  function SourceBuffer(ms, idx, type) {
    Emitter.call(this);
    this.__ms = ms; this.__idx = idx; this.__type = type;
    this.__ranges = []; this.updating = false; this.mode = 'segments';
    this.timestampOffset = 0; this.appendWindowStart = 0; this.appendWindowEnd = Infinity;
    this.audioTracks = []; this.videoTracks = []; this.textTracks = [];
  }
  inherit(SourceBuffer);
  Object.defineProperty(SourceBuffer.prototype, 'buffered', { get: function () { return new TimeRanges(this.__ranges); } });
  SourceBuffer.prototype.__op = function (msg, done) {
    var self = this, ms = this.__ms;
    if (ms.readyState === 'closed') throw new DOMException('closed', 'InvalidStateError');
    if (this.updating) throw new DOMException('updating', 'InvalidStateError');
    if (ms.readyState === 'ended') { ms.readyState = 'open'; fire(ms, 'sourceopen'); }
    this.updating = true;
    var seq = seqNo++;
    var key = ms.__id + '/' + this.__idx + '/' + seq;
    Promise.resolve().then(function () { fire(self, 'updatestart'); });
    waiting[key] = function (ranges, err) {
      self.__ranges = ranges;
      self.updating = false;
      if (err) { fire(self, 'error'); }
      else { fire(self, 'update'); }
      fire(self, 'updateend');
      if (done) done();
    };
    send(msg(seq));
  };
  SourceBuffer.prototype.appendBuffer = function (data) {
    var u8 = data instanceof ArrayBuffer ? new Uint8Array(data)
      : new Uint8Array(data.buffer, data.byteOffset || 0, data.byteLength);
    var self = this;
    var b = base64(u8);
    this.__op(function (seq) {
      return 'append ' + self.__ms.__id + ' ' + self.__idx + ' ' + seq + ' ' + Number(self.timestampOffset || 0) + ' ' + b;
    });
  };
  SourceBuffer.prototype.remove = function (start, end) {
    var self = this;
    this.__op(function (seq) {
      return 'remove ' + self.__ms.__id + ' ' + self.__idx + ' ' + seq + ' ' + Number(start) + ' ' + Number(end);
    });
  };
  SourceBuffer.prototype.abort = function () {
    send('abort ' + this.__ms.__id + ' ' + this.__idx);
    if (this.updating) {
      // (the answer still comes; the buffer is free now)
      this.updating = false;
      fire(this, 'abort'); fire(this, 'updateend');
    }
  };
  SourceBuffer.prototype.changeType = function (type) {
    if (!supported(type)) throw new DOMException(type, 'NotSupportedError');
    this.__type = type;
  };

  function MediaSource() {
    Emitter.call(this);
    this.__id = sourceId();
    this.readyState = 'closed';
    this.__duration = NaN;
    this.sourceBuffers = new SourceBufferList();
    this.activeSourceBuffers = this.sourceBuffers;
    this.__n = 0;
    send('open ' + this.__id);
  }
  inherit(MediaSource);
  MediaSource.isTypeSupported = supported;
  MediaSource.canConstructInDedicatedWorker = false;
  Object.defineProperty(MediaSource.prototype, 'duration', {
    get: function () { return this.__duration; },
    set: function (d) {
      if (this.readyState !== 'open') throw new DOMException('not open', 'InvalidStateError');
      this.__duration = Number(d);
      send('duration ' + this.__id + ' ' + this.__duration);
      var el = this.__el;
      if (el) Promise.resolve().then(function () { fire(el, 'durationchange'); });
    }
  });
  MediaSource.prototype.addSourceBuffer = function (type) {
    if (!supported(type)) throw new DOMException(type, 'NotSupportedError');
    if (this.readyState !== 'open') throw new DOMException('not open', 'InvalidStateError');
    var idx = ++this.__n;
    var b = new SourceBuffer(this, idx, type);
    send('add ' + this.__id + ' ' + idx + ' ' + String(type).split(';')[0].trim());
    this.sourceBuffers.__a.push(b);
    this.sourceBuffers.__set();
    fire(this.sourceBuffers, 'addsourcebuffer');
    return b;
  };
  MediaSource.prototype.removeSourceBuffer = function (b) {
    var a = this.sourceBuffers.__a, i = a.indexOf(b);
    if (i < 0) throw new DOMException('not here', 'NotFoundError');
    a.splice(i, 1);
    this.sourceBuffers.__set();
    fire(this.sourceBuffers, 'removesourcebuffer');
  };
  MediaSource.prototype.endOfStream = function (err) {
    if (this.readyState !== 'open') throw new DOMException('not open', 'InvalidStateError');
    this.readyState = 'ended';
    send('eos ' + this.__id);
    fire(this, 'sourceended');
  };
  MediaSource.prototype.setLiveSeekableRange = function () {};
  MediaSource.prototype.clearLiveSeekableRange = function () {};
  MediaSource.prototype.__attach = function (el) {
    var self = this;
    if (this.readyState !== 'closed') return;
    this.__el = el;
    this.readyState = 'open';
    setTimeout(function () { fire(self, 'sourceopen'); }, 0);
  };

  window.__rxmse_reply = function (sid, idx, seq, ranges, err) {
    var key = sid + '/' + idx + '/' + seq, f = waiting[key];
    if (f) { delete waiting[key]; f(ranges, err); }
  };
  try { Object.defineProperty(window, '__rxmse_reply', { enumerable: false }); } catch (x) {}

  // A MediaSource's URL: a blob saying which one (the player reads it)
  var byUrl = {};
  var createObjectURL = URL.createObjectURL, revokeObjectURL = URL.revokeObjectURL;
  URL.createObjectURL = function (o) {
    if (o instanceof MediaSource) {
      var u = createObjectURL.call(URL, new Blob(['RXMSE:' + o.__id], { type: 'application/octet-stream' }));
      byUrl[u] = o;
      return u;
    }
    return createObjectURL.apply(URL, arguments);
  };
  URL.revokeObjectURL = function (u) {
    if (byUrl[u]) return;   // (kept: the element still plays from it)
    return revokeObjectURL.apply(URL, arguments);
  };
  var proto = HTMLMediaElement.prototype;
  var src = Object.getOwnPropertyDescriptor(proto, 'src');
  if (src && src.set) {
    Object.defineProperty(proto, 'src', {
      configurable: true, enumerable: true,
      get: function () { return src.get.call(this); },
      set: function (v) {
        var ms = byUrl[String(v)];
        if (this.__rxms && this.__rxms !== ms) { this.__rxms.readyState = 'closed'; fire(this.__rxms, 'sourceclose'); }
        this.__rxms = ms;
        src.set.call(this, v);
        if (ms) ms.__attach(this);
      }
    });
  }
  var setAttribute = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (n, v) {
    var r = setAttribute.apply(this, arguments);
    if (this instanceof HTMLMediaElement && String(n).toLowerCase() === 'src' && byUrl[String(v)]) byUrl[String(v)].__attach(this);
    return r;
  };
  if (window.HTMLVideoElement && !HTMLVideoElement.prototype.getVideoPlaybackQuality) {
    HTMLVideoElement.prototype.getVideoPlaybackQuality = function () {
      return { creationTime: performance.now(), droppedVideoFrames: 0, totalVideoFrames: Math.floor((this.currentTime || 0) * 30), corruptedVideoFrames: 0 };
    };
  }
  window.MediaSource = MediaSource;
  window.SourceBuffer = SourceBuffer;
  window.SourceBufferList = SourceBufferList;
  // (sites that see a WebKit one use it the same way)
  window.WebKitMediaSource = MediaSource;
})();
