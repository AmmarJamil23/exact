// draw into a blank, detached canvas. never copy from a live element.
function png({ width, height, boxes }) {
  try {
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext('2d', { alpha: false });
    if (!context) return null;
    context.fillStyle = '#ffffff';
    context.fillRect(0, 0, width, height);
    for (const box of boxes) {
      const { x, y, width: w, height: h, radius, color } = box;
      if (![x, y, w, h, radius, color].every(Number.isInteger) ||
          x < 0 || y < 0 || w < 1 || h < 1 || x + w > width || y + h > height ||
          radius < 0 || radius > 9 || color < 0 || color > 0xffffff) return null;
      context.fillStyle = '#' + color.toString(16).padStart(6, '0');
      context.beginPath();
      if (context.roundRect) context.roundRect(x, y, w, h, radius);
      else context.rect(x, y, w, h);
      context.fill();
    }
    const encoded = canvas.toDataURL('image/png');
    if (!encoded.startsWith('data:image/png;base64,')) return null;
    const bytes = atob(encoded.split(',')[1]);
    return Uint8Array.from(bytes, c => c.charCodeAt(0));
  } catch {
    // a browser may disable canvas readback. the event and hierarchy still work.
    return null;
  }
}

export function addLayout(scope, layout, attachments) {
  if (!layout || ![layout.width, layout.height].every(n => Number.isInteger(n) && n > 0 && n <= 640) ||
      layout.boxes.length < 1 || layout.boxes.length > 64 || !(layout.hierarchy instanceof Uint8Array) ||
      !layout.hierarchy.length || layout.hierarchy.length > 16384 || attachments.length > 2 ||
      attachments.some(file => ['view-hierarchy.json', 'screenshot.png'].includes(file.filename))) return;
  let remaining = 128 * 1024;
  for (const file of attachments) remaining -= file.data.length;
  if (layout.hierarchy.length <= remaining) {
    scope.addAttachment({
      filename: 'view-hierarchy.json', contentType: 'application/json',
      attachmentType: 'event.view_hierarchy', data: new Uint8Array(layout.hierarchy),
    });
    remaining -= layout.hierarchy.length;
  }
  if (remaining > 0) {
    const data = png(layout);
    if (data?.length && data.length <= remaining) {
      scope.addAttachment({ filename: 'screenshot.png', contentType: 'image/png', data });
    }
  }
}
