import { SourceMap } from 'node:module';
import { createInterface } from 'node:readline';
import { nativeSymbols } from './symbols.mjs';

// enrich sentry local's event summaries without sending the map or source anywhere.
const [directory, bytecode] = process.argv.slice(2);
if (!directory || !bytecode) {
  throw new Error('Usage: bun locate.mjs <symbols directory> <app.ibc from the installed build>');
}
const map = new SourceMap(nativeSymbols(directory, bytecode).map);
for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue;
  const event = JSON.parse(line);
  if (['app.bundle.mjs', 'app:///app.bundle.mjs'].includes(event.filename) && event.lineno > 0 && event.colno > 0) {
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
