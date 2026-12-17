import { NodeType } from '@sentry/rrweb-snapshot';
import { EventType, IncrementalSource, MouseInteractions } from '@sentry/rrweb-types';

// build a new, inert replay document. no source text, attributes, urls or identifiers enter it.
function element(id, tagName, style, childNodes = []) {
  return { type: NodeType.Element, id, tagName, attributes: { style }, childNodes };
}

function rgb(color) {
  return /^rgba?\([\d., ]{1,40}\)$/.test(color) ? color : null;
}

function box(id, x, y, width, height, color, radius) {
  const shape = 'left:' + x + 'px;top:' + y + 'px;width:' + width + 'px;height:' + height + 'px;';
  return element(id, 'div', 'position:absolute;' + shape + 'background:' + color + ';border-radius:' + radius + 'px');
}

export function layout(root) {
  const rect = root.getBoundingClientRect();
  const width = Math.min(4096, Math.round(rect.width));
  const height = Math.min(4096, Math.round(rect.height));
  if (width < 1 || height < 1) return;
  const boxes = [];
  const range = root.ownerDocument.createRange();
  let budget = 256;

  function add(r, color, radius, text = false) {
    const x = Math.max(0, Math.round(r.left - rect.left));
    const y = Math.max(0, Math.round(r.top - rect.top));
    const w = Math.min(width - x, Math.round(r.width));
    const h = Math.min(height - y, Math.round(r.height));
    if (w < 1 || h < 1 || boxes.length >= 256) return;
    if (text) {
      boxes.push(box(6 + boxes.length, x, y + Math.floor(h / 4), Math.ceil(w / 8) * 8, Math.ceil(h / 2), color, 3));
    } else {
      boxes.push(box(6 + boxes.length, x, y, w, h, color, radius));
    }
  }

  function visit(node) {
    const style = getComputedStyle(node);
    if (style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') return;
    const bounds = node.getBoundingClientRect();
    const radius = Math.min(100, parseInt(style.borderRadius, 10) || 0);
    if (node.matches('input, textarea, select, img, video, audio, svg, canvas, object, embed, iframe, [contenteditable]')) {
      add(bounds, '#999', radius);
      return;
    }
    const color = rgb(style.backgroundColor);
    if (color && color !== 'rgba(0, 0, 0, 0)') add(bounds, color, radius);
    for (const child of node.childNodes) {
      if (--budget < 0 || boxes.length >= 256) break;
      if (child.nodeType === Node.ELEMENT_NODE) visit(child);
      if (child.nodeType === Node.TEXT_NODE) {
        range.selectNodeContents(child);
        for (const line of range.getClientRects()) {
          if (boxes.length >= 256) break;
          add(line, rgb(style.color) ?? '#777', 0, true);
        }
      }
    }
  }

  visit(root);
  const theme = matchMedia('(prefers-color-scheme: dark)').matches ? '#151515' : '#fff';
  const body = element(5, 'body', 'margin:0;overflow:hidden;background:' + theme, boxes);
  const html = element(3, 'html', '', [element(4, 'head', ''), body]);
  const doctype = { type: NodeType.DocumentType, id: 2, name: 'html', publicId: '', systemId: '' };
  const node = { type: NodeType.Document, id: 1, childNodes: [doctype, html] };
  return [
    { type: EventType.Meta, data: { href: 'https://app.invalid/', width, height } },
    { type: EventType.FullSnapshot, data: { node, initialOffset: { left: 0, top: 0 } } },
  ];
}

export function click(root, event) {
  const bounds = root.getBoundingClientRect();
  const x = Math.round(event.clientX - bounds.left), y = Math.round(event.clientY - bounds.top);
  if (x < 0 || x > bounds.width || y < 0 || y > bounds.height) return;
  return {
    type: EventType.IncrementalSnapshot,
    data: { source: IncrementalSource.MouseInteraction, type: MouseInteractions.Click, id: 5, x, y },
  };
}
