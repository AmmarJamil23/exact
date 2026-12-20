(() => {
'use strict';
const origins = new Set(document.querySelector('script[data-preview-origins]').dataset.previewOrigins.split(' '));
const frames = new Map();
const selector = 'exact-preview[data-exact-preview]';

function unmount(host) {
  const frame = frames.get(host);
  if (!frame) return;
  frames.delete(host);
  frame.port?.close();
  frame.element.remove();
}

function update(host) {
  let source;
  try { source = new URL(host.getAttribute('src')); } catch {}
  const sandbox = host.getAttribute('sandbox');
  const tokens = sandbox?.trim().split(/\s+/).filter(Boolean);
  const valid = tokens?.every(t => ['allow-scripts','allow-forms','allow-same-origin'].includes(t));
  const isolated = tokens?.includes('allow-same-origin');
  // CSP can upgrade an HTTP source to HTTPS. Use HTTP previews with an HTTP editor.
  const sharedOrigin = source?.origin === location.origin ||
    (source?.protocol === 'http:' && location.protocol !== 'http:');
  if (!source || source.username || source.password || !origins.has(source.origin) ||
      !valid || (isolated && sharedOrigin)) {
    return unmount(host);
  }
  const previous = frames.get(host);
  if (previous?.url === source.href && previous.sandbox === sandbox) {
    previous.authored = host.getAttribute('src');
    previous.element.title = host.title;
    return;
  }
  unmount(host);
  const root = host.shadowRoot ?? host.attachShadow({mode:'open'});
  const element = document.createElement('iframe');
  element.part.add('frame');
  const frame = {url:source.href, authored:host.getAttribute('src'), sandbox, element, port:null};
  frames.set(host, frame);
  const current = () => host.isConnected && frames.get(host) === frame &&
    host.getAttribute('src') === frame.authored && host.getAttribute('sandbox') === sandbox;
  element.setAttribute('sandbox', sandbox);
  element.referrerPolicy = 'no-referrer';
  element.title = host.title;
  element.style.cssText = 'display:block;width:100%;height:100%;border:0';
  element.addEventListener('load', () => {
    if (!current()) return;
    frame.port?.close();
    if (isolated && element.sandbox.contains('allow-scripts')) {
      const guest = element.contentWindow;
      const {port1, port2} = new MessageChannel();
      frame.port = port1;
      port1.onmessage = ({data}) => {
        if (frame.port !== port1 || element.contentWindow !== guest || !current() || typeof data !== 'string') return;
        host.dispatchEvent(new MessageEvent('message', {data, origin:source.origin}));
      };
      guest.postMessage('exact-preview-connect', source.origin, [port2]);
    }
    host.dispatchEvent(new Event('load'));
  });
  element.src = source.href;
  root.append(element);
}

function collect(node, into) {
  if (node.nodeType !== 1) return;
  if (node.matches(selector)) into.add(node);
  for (const child of node.querySelectorAll(selector)) into.add(child);
}
const observer = new MutationObserver(records => {
  const touched = new Set();
  for (const record of records) {
    if (record.type === 'attributes') {
      if (record.target.matches(selector)) touched.add(record.target);
    } else {
      for (const node of record.removedNodes) collect(node, touched);
      for (const node of record.addedNodes) collect(node, touched);
    }
  }
  for (const host of touched) {
    if (host.isConnected) update(host);
    else unmount(host);
  }
});
function mount() {
  observer.observe(document.body, {subtree:true, childList:true, attributes:true,
    attributeFilter:['src','sandbox','title']});
  for (const host of document.querySelectorAll(selector)) update(host);
}
addEventListener('pagehide', () => {
  observer.disconnect();
  for (const host of frames.keys()) unmount(host);
});
addEventListener('pageshow', event => { if (event.persisted) mount(); });
mount();
})();
