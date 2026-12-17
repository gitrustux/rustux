// The popover API (B1, 2026-12-17; docs/BROWSER.md "Popovers"). Servo 0.8
// has none: no showPopover(), and no rule hiding a closed popover, so a
// page's menus and side panels marked `popover` were drawn in the page
// (Google's results: a panel over them). With popover.css (a user
// stylesheet: closed popovers hidden, open ones fixed in the middle and
// above everything), this gives the API: popover, showPopover(),
// hidePopover(), togglePopover(), the beforetoggle and toggle events,
// buttons with popovertarget, light dismiss (a click outside, Escape) for
// "auto" popovers, and :popover-open in matches() and closest(). An open
// popover carries the attribute data-rx-popover-open.
(() => {
  if (typeof HTMLElement === 'undefined' || 'showPopover' in HTMLElement.prototype) return;
  const OPEN = 'data-rx-popover-open';
  const P = HTMLElement.prototype;
  const kind = el => {
    const v = el.getAttribute('popover');
    if (v === null) return null;
    const l = v.toLowerCase();
    return l === 'manual' ? 'manual' : l === 'hint' ? 'hint' : 'auto';
  };
  const isOpen = el => el.hasAttribute(OPEN);
  const fire = (el, type, oldState, newState) => {
    let e;
    try {
      e = new Event(type, { cancelable: type === 'beforetoggle' });
      Object.defineProperty(e, 'oldState', { value: oldState });
      Object.defineProperty(e, 'newState', { value: newState });
    } catch (x) {
      return true;
    }
    return el.dispatchEvent(e);
  };
  const stack = []; // open auto popovers, the last on top
  function show() {
    if (kind(this) === null) throw new DOMException('Not a popover', 'NotSupportedError');
    if (isOpen(this)) return;
    if (!fire(this, 'beforetoggle', 'closed', 'open')) return;
    if (kind(this) === 'auto') {
      // the others close, but not the ones this is inside of
      for (let i = stack.length - 1; i >= 0; i--) if (!stack[i].contains(this)) hide.call(stack[i]);
      stack.push(this);
    }
    this.setAttribute(OPEN, '');
    setTimeout(() => fire(this, 'toggle', 'closed', 'open'));
  }
  function hide() {
    if (!isOpen(this)) return;
    fire(this, 'beforetoggle', 'open', 'closed');
    this.removeAttribute(OPEN);
    const i = stack.indexOf(this);
    if (i >= 0) stack.splice(i, 1);
    setTimeout(() => fire(this, 'toggle', 'open', 'closed'));
  }
  const def = (name, value) => Object.defineProperty(P, name, { value, writable: true, configurable: true });
  def('showPopover', function () { show.call(this); });
  def('hidePopover', function () {
    if (kind(this) === null) throw new DOMException('Not a popover', 'NotSupportedError');
    hide.call(this);
  });
  def('togglePopover', function (force) {
    const f = typeof force === 'boolean' ? force : force && typeof force.force === 'boolean' ? force.force : undefined;
    const want = f === undefined ? !isOpen(this) : f;
    if (want) show.call(this);
    else hide.call(this);
    return isOpen(this);
  });
  Object.defineProperty(P, 'popover', {
    get() { return kind(this); },
    set(v) { if (v === null) this.removeAttribute('popover'); else this.setAttribute('popover', v); },
    configurable: true,
  });
  // buttons that open, close or toggle one
  for (const C of [typeof HTMLButtonElement !== 'undefined' && HTMLButtonElement, typeof HTMLInputElement !== 'undefined' && HTMLInputElement]) {
    if (!C) continue;
    Object.defineProperty(C.prototype, 'popoverTargetElement', {
      get() { const id = this.getAttribute('popovertarget'); return id ? this.ownerDocument.getElementById(id) : null; },
      set(el) { if (el && el.id) this.setAttribute('popovertarget', el.id); else this.removeAttribute('popovertarget'); },
      configurable: true,
    });
    Object.defineProperty(C.prototype, 'popoverTargetAction', {
      get() { const a = (this.getAttribute('popovertargetaction') || '').toLowerCase(); return a === 'show' || a === 'hide' ? a : 'toggle'; },
      set(v) { this.setAttribute('popovertargetaction', v); },
      configurable: true,
    });
  }
  // :popover-open (Servo's selectors know the name but never match it)
  const fix = s => typeof s === 'string' && s.includes(':popover-open') ? s.split(':popover-open').join('[' + OPEN + ']') : s;
  const m = Element.prototype.matches, c = Element.prototype.closest;
  Element.prototype.matches = function (s) { return m.call(this, fix(s)); };
  if (c) Element.prototype.closest = function (s) { return c.call(this, fix(s)); };
  for (const T of [Document, Element, DocumentFragment]) {
    const q = T.prototype.querySelector, qa = T.prototype.querySelectorAll;
    if (q) T.prototype.querySelector = function (s) { return q.call(this, fix(s)); };
    if (qa) T.prototype.querySelectorAll = function (s) { return qa.call(this, fix(s)); };
  }
  document.addEventListener('click', e => {
    const t = e.target instanceof Element ? e.target : null;
    const b = t && t.closest('button[popovertarget], input[popovertarget]');
    if (b && !b.disabled) {
      const p = b.popoverTargetElement;
      if (p && kind(p) !== null) {
        const a = b.popoverTargetAction;
        if (a === 'show') show.call(p);
        else if (a === 'hide') hide.call(p);
        else if (isOpen(p)) hide.call(p);
        else show.call(p);
        return;
      }
    }
    // light dismiss: a click outside the open auto popovers closes them
    for (let i = stack.length - 1; i >= 0; i--) if (!t || !stack[i].contains(t)) hide.call(stack[i]);
  }, true);
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && stack.length) hide.call(stack[stack.length - 1]);
  }, true);
})();
