import { readFileSync } from 'node:fs';
import { SourceMap } from 'node:module';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

// enrich sentry local's event summaries without sending the map or source anywhere.
const [directory, bytecode] = process.argv.slice(2);
if (!directory || !bytecode) {
  throw new Error('Usage: bun locate.mjs <symbols directory> <app.ibc from the installed build>');
}
const expected = readFileSync(join(directory, 'app.ibc'));
if (!expected.length || !expected.equals(readFileSync(bytecode))) {
  throw new Error('The symbols do not match the application bytecode.');
}
const map = new SourceMap(JSON.parse(readFileSync(join(directory, 'app.bundle.mjs.map'), 'utf8')));
for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue;
  const event = JSON.parse(line);
  if (event.filename === 'app.bundle.mjs' && event.lineno > 0 && event.colno > 0) {
    const entry = map.findEntry(event.lineno - 1, event.colno - 1);
    if (entry?.originalSource && entry.generatedLine === event.lineno - 1) {
      event.original = {
        filename: entry.originalSource,
        lineno: entry.originalLine + 1,
        colno: entry.originalColumn + 1,
      };
    }
  }
  console.log(JSON.stringify(event));
}
