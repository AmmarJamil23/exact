import { build } from 'esbuild';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { readFile, writeFile } from 'node:fs/promises';

// the browser client combines each new scope with the page's global and isolation scopes.
// keep the sdk's registry private to this bundle. leave the dom, fetch and timers untouched.
const manifest = fileURLToPath(import.meta.resolve('@sentry/core/package.json'));
const core = join(dirname(manifest), 'build/esm');
const expected = new Set([join(core, 'carrier.js'), join(core, 'utils/envelope.js')]);
if (JSON.parse(await readFile(manifest, 'utf8')).version !== '11.27.0') {
  throw new Error('Check browser scope isolation before changing the Sentry SDK version');
}

const bundle = await build({
  stdin: {
    contents: `
      export {
        BrowserClient, Scope, captureFeedback, defaultStackParser, featureFlagsIntegration, logger,
        makeFetchTransport, metrics, spanToBaggageHeader, spanToTraceHeader, withActiveSpan, withScope,
      } from '@sentry/browser';
      // the core span start does not install the sdk's own span streaming. the reporter installs its own.
      export {
        SpanBuffer, captureSpan, closeSession, createEnvelope, getRootSpan, isStatusErrorMessageValid,
        makeOfflineTransport, makeSession, parseEnvelope, serializeEnvelope, startInactiveSpan, updateSession, uuid4,
      } from '@sentry/core';
      export { NodeType } from '@sentry/rrweb-snapshot';
      export { EventType, IncrementalSource, MouseInteractions } from '@sentry/rrweb-types';
    `,
    resolveDir: import.meta.dir,
  },
  platform: 'browser', bundle: true, format: 'esm', write: false, minify: true,
  plugins: [{
    name: 'private-sentry-registry',
    setup(builder) {
      builder.onResolve({ filter: /\/worldwide\.js$/ }, ({ importer }) => {
        if (expected.delete(importer)) return { path: 'registry', namespace: 'private' };
      });
      builder.onLoad({ filter: /^registry$/, namespace: 'private' }, () => ({
        contents: 'export const GLOBAL_OBJ = Object.create(null);',
      }));
    },
  }],
});
if (expected.size) throw new Error('Could not isolate the Sentry browser registry');
const sdk = bundle.outputFiles[0].contents;
if (process.argv[2] === '--stdout') await Bun.write(Bun.stdout, sdk);
else await writeFile(join(import.meta.dir, 'sdk.generated.mjs'), sdk);
