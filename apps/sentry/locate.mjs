import { SourceMap } from 'node:module';
import { createInterface } from 'node:readline';
import { basename } from 'node:path';
import { contractLocation, nativeSymbols, webSymbols } from './symbols.mjs';

// enrich sentry local's event summaries without sending the map or source anywhere.
const args = process.argv.slice(2);
if (args[0] === '--contract') {
  if (args.length !== 6) {
    throw new Error('Usage: bun locate.mjs --contract <plan.map.json> <installed.plan> <source.contract> <kind> <subject>');
  }
  console.log(JSON.stringify(contractLocation(...args.slice(1))));
  process.exit(0);
}
const web = args[0] === '--web';
if (web) args.shift();
if (args.length !== 2) {
  throw new Error('Usage: bun locate.mjs <symbols> <installed.ibc> or bun locate.mjs --web <build.json> <asset.mjs>');
}
const file = web ? basename(args[1]) : 'app.bundle.mjs';
const map = new SourceMap((web ? webSymbols : nativeSymbols)(...args).map);
for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue;
  const event = JSON.parse(line);
  if ([file, 'app:///' + file].includes(event.filename) && event.lineno > 0 && event.colno > 0) {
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
