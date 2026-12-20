{
  const root = document.currentScript.parentElement;
  let current, timer, touch, pointerX, pointerY;
  const observer = new MutationObserver(() => {
    if (current && !valid(current)) dismiss();
  });
  function tooltipFor(anchor) {
    for (const attribute of ['aria-controls', 'aria-describedby']) {
      for (const id of anchor.getAttribute(attribute)?.split(/\s+/) ?? []) {
        const tip = document.getElementById(id);
        if (tip?.matches('[role=tooltip][popover=manual]') && root.contains(tip)) return tip;
      }
    }
  }
  /*chord{*/function shortcutLabel(anchor) {
    const chords = anchor.getAttribute('aria-keyshortcuts')?.trim().split(/\s+/);
    if (!chords?.length) return '';
    const apple = /Mac|iPad|iPhone|iPod/i.test(navigator.platform);
    const modifier = apple ? 'Meta' : 'Control';
    const chord = chords.find(c => c.split('+').includes(modifier)) ?? chords[0];
    const names = new Map(apple ? [['Meta','⌘'],['Control','⌃'],['Shift','⇧'],['Alt','⌥']] : [['Control','Ctrl']]);
    const plus = chord === '+' || chord.endsWith('++');
    const parts = (plus ? chord.slice(0,-1).replace(/\+$/, '') : chord).split('+').filter(Boolean);
    if (plus) parts.push('Plus');
    return parts.map(key => names.get(key) ?? (key === 'Plus' ? '+' : key)).join(apple ? '' : '+');
  }/*}else{*//*}chord*/
  function valid({anchor, tip, dialog}) {
    return root.contains(anchor) && tooltipFor(anchor) === tip && anchor.getClientRects().length &&
      anchor.closest('dialog') === dialog && (!dialog || dialog.open && dialog.contains(tip)) &&
      (tip.textContent.trim() || tip.querySelector('img,svg,math,canvas,video,audio[controls],[role=img]'));
  }
  function restoreLimits(entry) {
    for (const [property, previous, limit] of entry.limits ?? []) {
      if (entry.tip.style[property] === limit) entry.tip.style[property] = previous;
    }
    entry.limits = undefined;
  }
  function inScrollport(anchor, node) {
    const {left, right, top, bottom} = anchor.getBoundingClientRect();
    const port = node === document ? document.documentElement : node;
    if (!port.clientWidth || !port.clientHeight) return false;
    if (node === document) return bottom > 0 && top < port.clientHeight && right > 0 && left < port.clientWidth;
    // Client bounds exclude borders and scrollbars. Compare in the same rounded, unscaled CSS pixels.
    const box = port.getBoundingClientRect();
    const x = port.offsetWidth / box.width, y = port.offsetHeight / box.height;
    return Math.round((bottom - box.top) * y) > port.clientTop &&
      Math.round((top - box.top) * y) < port.clientTop + port.clientHeight &&
      Math.round((right - box.left) * x) > port.clientLeft &&
      Math.round((left - box.left) * x) < port.clientLeft + port.clientWidth;
  }
  function dismiss(event) {
    // Text inputs can match :focus-visible even when a tap focused them.
    if (event?.type === 'pointerdown') touch = event.pointerType === 'touch';
    if (event?.type === 'blur' || event?.type === 'pointercancel') touch = false;
    if (!current) return;
    const {anchor, tip, keyboard} = current;
    const open = tip.matches(':popover-open');
    // Tab can scroll a row into view before or after focusin.
    if (!open && keyboard && event?.type === 'scroll' && event.target.contains?.(anchor) &&
        inScrollport(anchor, event.target)) return;
    clearTimeout(timer);
    observer.disconnect();
    /*chord{*/tip.removeAttribute('data-tooltip-shortcut');/*}else{*//*}chord*/
    restoreLimits(current);
    /*follow{*/resizeObserver?.disconnect(); cancelAnimationFrame(tracking);/*}else{*//*}follow*/
    current = undefined;
    if (open) tip.hidePopover();
  }
  function position(entry) {
    const {anchor, tip} = entry;
    const rect = anchor.getBoundingClientRect();
    /*follow{*/entry.rect = rect;/*}else{*//*}follow*/
    const viewport = window.visualViewport;
    const width = viewport?.width ?? document.documentElement.clientWidth;
    const height = viewport?.height ?? document.documentElement.clientHeight;
    const inset = Math.min(/*inset*/0, width / 2, height / 2);
    const left = (viewport?.offsetLeft ?? 0) + inset, top = (viewport?.offsetTop ?? 0) + inset;
    const right = left + width - 2 * inset, bottom = top + height - 2 * inset;
    let size = tip.getBoundingClientRect();
    for (const [dimension, property, available] of [
      ['width', 'maxWidth', right - left], ['height', 'maxHeight', bottom - top],
    ]) {
      if (size[dimension] <= available) continue;
      const limit = available + 'px';
      (entry.limits ??= []).push([property, tip.style[property], limit]);
      tip.style[property] = limit;
      size = tip.getBoundingClientRect();
    }
    const above = rect.top - size.height - 6, below = rect.bottom + 6;
    const y = /*below{*/below + size.height <= bottom ? below : above/*}else{*/above >= top ? above : below/*}below*/;
    tip.style.left = Math.max(left, Math.min(right - size.width, rect.left + (/*center{*/rect.width <= /*centerWidth*/0 ? 0.5 : /*}else{*//*}center*/entry.fraction) * rect.width - size.width / 2)) + 'px';
    tip.style.top = Math.max(top, Math.min(bottom - size.height, y)) + 'px';
  }
  /*follow{*/let resizeObserver, tracking;
  function trackPosition() {
    if (!current || !current.tip.matches(':popover-open')) return dismiss();
    const {left, top} = current.anchor.getBoundingClientRect();
    if (left !== current.rect.left || top !== current.rect.top) follow();
    if (current) tracking = requestAnimationFrame(trackPosition);
  }
  function follow() {
    if (!current) return;
    const {anchor, keyboard, tip} = current;
    if (!valid(current) || !anchor.matches(keyboard ? ':focus-visible' : ':hover')) return dismiss();
    if (tip.matches(':popover-open')) {
      restoreLimits(current);
      position(current);
    }
  }/*}else{*//*}follow*/
  function arm(event, keyboard) {
    const anchor = event.target.closest?.('[aria-controls],[aria-describedby]');
    /*background{*/if (!keyboard && !anchor && current?.keyboard && event.target.getClientRects().length) return dismiss();/*}else{*//*}background*/
    if (!anchor || keyboard && !anchor.matches(':focus-visible')) return;
    if (current?.anchor === anchor && current.keyboard === keyboard) return;
    if (!keyboard && !current && event.relatedTarget?.closest?.('[aria-controls],[aria-describedby]') === anchor) return;
    dismiss();
    const tip = tooltipFor(anchor);
    if (!tip || typeof tip.showPopover !== 'function') return;
    const rect = anchor.getBoundingClientRect();
    const fraction = keyboard || !rect.width ? 0.5 : Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width));
    const entry = {anchor, tip, keyboard, fraction, dialog: anchor.closest('dialog')};
    current = entry;
    const reveal = keyboard && new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    timer = setTimeout(async () => {
      if (keyboard) await reveal;
      if (entry !== current) return;
      if (!valid(entry)) return dismiss();
      /*chord{*/if (anchor.getAttribute('aria-controls')?.split(/\s+/).includes(tip.id)) {
        const label = shortcutLabel(anchor);
        if (label) tip.setAttribute('data-tooltip-shortcut',label);
      }/*}else{*//*}chord*/
      tip.showPopover();
      position(entry);
      /*follow{*/tracking = requestAnimationFrame(trackPosition);
      resizeObserver = new ResizeObserver(follow);
      resizeObserver.observe(anchor);
      resizeObserver.observe(tip, {box:'border-box'});
      if (anchor.parentElement) resizeObserver.observe(anchor.parentElement);/*}else{*//*}follow*/
      observer.observe(root, {subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['aria-controls','aria-describedby','id','open','popover','role','hidden']});
    }, keyboard ? /*focus*/180 : /*hover*/380);
  }
  function leave(event, keyboard) {
    if (current?.keyboard === keyboard && current.anchor.contains(event.target) &&
        !current.anchor.contains(event.relatedTarget instanceof Node ? event.relatedTarget : null)) dismiss();
  }
  function hover(event) {
    if (event.pointerType === 'touch') return;
    const moved = event.clientX !== pointerX || event.clientY !== pointerY;
    pointerX = event.clientX;
    pointerY = event.clientY;
    // Layout can fire pointerover under a still pointer. After dismissal, wait for a new entry.
    /*drag{*/if (event.buttons) return;/*}else{*//*}drag*/
    if (current?.keyboard ? moved && !event.buttons : event.type === 'pointerover') arm(event, false);
  }
  // Below a short body, the browser targets the document element.
  const pointerRoot = /*background{*/root === document.body ? document.documentElement : /*}else{*//*}background*/root;
  for (const type of ['pointerover', 'pointermove']) pointerRoot.addEventListener(type, hover);
  root.addEventListener('pointerout', event => leave(event, false));
  root.addEventListener('focusin', event => !touch && arm(event, true));
  root.addEventListener('focusout', event => leave(event, true));
  for (const type of ['pointerdown', 'pointercancel', 'scroll', 'close'])
    root.addEventListener(type, dismiss, true);
  root.addEventListener('beforetoggle', event => {
    if (current && event.newState === 'open' && event.target !== current.tip && event.target.popover === 'auto') dismiss();
  }, true);
  root.addEventListener('keydown', event => {
    touch = false;
    /*keydown{*/dismiss();/*}else{*/if (event.key !== 'Escape' || !current) return;
    if (current.tip.matches(':popover-open')) event.preventDefault();
    dismiss();/*}keydown*/
  }, true);
  for (const type of ['blur', 'pagehide', 'scroll']) window.addEventListener(type, dismiss);
  window.addEventListener('resize', /*follow{*/follow/*}else{*/dismiss/*}follow*/);
  /*follow{*/window.visualViewport?.addEventListener('resize', follow);/*}else{*//*}follow*/
}
