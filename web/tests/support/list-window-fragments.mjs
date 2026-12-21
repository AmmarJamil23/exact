import { expect } from 'bun:test';
import { once } from './differential.mjs';

export function fragmentSource(source, selection, port) {
  const stable = selection === '-fragment-stable-baked';
  const sibling = selection.startsWith('-sibling-');
  if (stable || sibling) {
    source = once(source, 'key=position - prepended:', 'key=position:');
  }
  if (sibling) {
    // A large detail view selects separate templates for the two routes.
    return once(source, '      else:', [
      '        button press=append testId="more":',
      '          text "More"',
      '        link href="/" testId="show":',
      '          text "Show"',
      '        text "' + 'Article '.repeat(160) + '"',
      '      if top(nav).name == "list":',
    ].join('\n'));
  }
  if (!selection.startsWith('-fragment-')) return source;
  source = once(source, '          row height=40:', [
    '          row height=40:',
    '            link href="#row-769" testId="far-fragment":',
    '              text "Far row"',
  ].join('\n'));
  if (selection === '-fragment-cold-baked') {
    const start = source.indexOf('component App');
    const action = source.indexOf('  action follow(');
    const body = source.indexOf('        column:\n');
    if (start < 0 || action < start || body < action) throw Error('missing cold list fixture section');
    source = source.slice(start, action) + '  view:\n    main:\n' +
      source.slice(body).split('\n').map(line => line.slice(2)).join('\n');
    return once(source, 'href="/detail"', 'href="#row-0"');
  }
  if (port === 'element') return source;
  source = once(source, ' id=`row-${position - prepended}`', '');
  const anchor = stable
    ? ['list virtualized=true estimated-item-height=32 height=32 overflow-y="auto":',
       '  for part in range(1) key=part:',
       '    row height=32:',
       '      text "Anchor" id=`row-${position - prepended + part}`']
    : ['if position >= 0:', '  text "Anchor" id=`row-${position - prepended}`'];
  return once(source, 'for card in ', [...anchor, 'for card in '].join('\n                '));
}

export async function fragmentLanding(page, target) {
  await page.evaluate(() => new Promise(done =>
    requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(done)))));
  const at = await page.evaluate(id => {
    const row = document.getElementById(id);
    const list = document.querySelector('[data-testid=list]');
    if (!row) return null;
    const box = row.getBoundingClientRect(), port = list.clientHeight < list.scrollHeight - 1
      ? list.getBoundingClientRect() : { top:0, bottom:innerHeight };
    return box.top < port.bottom && box.bottom > port.top;
  },target);
  expect(at, 'the fragment realizes and lands on its row').toBe(true);
}

export async function fragmentCost(page, size, port, fill, frames) {
  await fill(page,size);
  await frames(page);
  const started = performance.now();
  const id = 'row-'+(size-1);
  await page.evaluate(id=>{location.hash=id;},id);
  await fragmentLanding(page,id);
  const {fragments:reads,fragmentNodes:nodes} = await page.getByTestId('list')
    .evaluate(node=>node.windowRowWork);
  expect(reads,'a fragment discovers each id at most once').toBe(size);
  if(port==='document') {
    // The full row has eight descriptors. The target is its first child.
    expect(nodes,'a fragment visits each descendant at most once').toBe(8*(size-1)+2);
  } else expect(nodes).toBeUndefined();
  console.log(JSON.stringify({operation:'fragment',port,size,reads,nodes,elapsedMs:performance.now()-started}));
}
