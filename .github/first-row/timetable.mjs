// Supply the data on #1375's timetable. The last byte and the second tap
// both get their time from the Mac clock, even when the app is stuck.
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { pathToFileURL } from 'node:url';

const stamp = () => ({ wall: Date.now(), mono: String(process.hrtime.bigint()) });
const host = '127.0.0.1';
const port = 18736;

export async function supply({ delay = 400, series = randomBytes(2).toString('hex').toUpperCase(), mark = () => {} } = {}) {
  assert(Number.isInteger(delay) && delay >= 0 && delay <= 5000);
  assert.match(series, /^[A-F0-9]{4}$/);
  let serial = 0, sent;
  const first = new Promise(resolve => { sent = resolve; });
  const log = [];
  const server = createServer((req, res) => {
    const start = stamp();
    const count = Number(/^\/departures\/(1|5|20|40|80)$/.exec(req.url)?.[1]);
    if (!count || req.method !== 'GET' || req.headers.host !== host + ':' + port) {
      mark({ refused: ++serial, start });
      return res.writeHead(404).end();
    }
    const rows = Array.from({ length: count }, (_, i) =>
      ({ number: i + 1, code: `${series} ${i + 1}`, line: i % 7 }));
    const body = Buffer.from(JSON.stringify(rows));
    const entry = { serial: ++serial, start, delay, count, series,
      bytes: body.length, sha256: createHash('sha256').update(body).digest('hex') };
    mark({ asked: entry });
    const timer = setTimeout(() => {
      entry.write = stamp();
      if (/^http:\/\/127\.0\.0\.1:\d+$/.test(req.headers.origin)) {
        res.setHeader('access-control-allow-origin', req.headers.origin);
        res.setHeader('vary', 'origin');
      }
      res.writeHead(200, { 'cache-control': 'no-store', 'content-type': 'application/json', 'content-length': body.length });
      res.end(body, () => {
        entry.end = stamp();
        log.push(entry);
        sent(entry);
        mark({ sent: entry });
      });
    }, delay);
    res.on('close', () => clearTimeout(timer));
  });
  server.listen({ host, port, exclusive: true });
  await once(server, 'listening');
  return { series, first, log, issued: () => serial, async close() {
    const done = once(server, 'close');
    server.close();
    server.closeAllConnections();
    await done;
  } };
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  const feed = await supply({ mark: event => console.log(JSON.stringify(event)) });
  console.log('Serving', feed.series);
  for (const signal of ['SIGTERM', 'SIGINT']) process.once(signal, () => feed.close());
}
