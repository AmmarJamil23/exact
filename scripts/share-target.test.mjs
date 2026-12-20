// The share target's Android activity (LLP 1133.024 D5): the derived filters and the member the reader reads.
// The web's share location (D2), which the web agent's `share:` drive navigates to.
// Apple's presentation (D6): the compose sheet unless the app declares the confirmation.
// Safari's page details (D4): asked for when the app maps `url`.
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { androidShareActivity, appShareTarget, appleActivationRule, applePresentation, appleShareMembers, appleSharePage, shareTargetOn, shareTargetProblems, webShareLocation, webShareTarget } from './share-target.mjs';

const fieldnotes = {
  action: '/share', method: 'POST', enctype: 'multipart/form-data',
  params: { title: 'title', text: 'text', files: [{ name: 'files', accept: ['text/plain', '.md', 'image/*'] }] },
};

test('text and files: SEND takes text and every accepted type, SEND_MULTIPLE the files', () => {
  const xml = androidShareActivity(fieldnotes).join('\n');
  assert.match(xml, /android:name="dev\.exact\.app\.MainActivity" android:launchMode="singleTask" tools:replace="android:launchMode"/);
  const [send, multiple] = xml.split('</intent-filter>');
  assert.match(send, /action\.SEND"/);
  assert.deepEqual([...send.matchAll(/mimeType="([^"]+)"/g)].map((m) => m[1]), ['text/plain', 'text/markdown', 'image/*']);
  assert.match(multiple, /action\.SEND_MULTIPLE"/);
  assert.deepEqual([...multiple.matchAll(/mimeType="([^"]+)"/g)].map((m) => m[1]), ['text/plain', 'text/markdown', 'image/*']);
});

test('the meta-data carries action and params only, escaped for an attribute', () => {
  const value = androidShareActivity(fieldnotes).join('\n').match(/share_target" android:value="([^"]*)"/)[1];
  assert.deepEqual(JSON.parse(value.replaceAll('&quot;', '"').replaceAll('&lt;', '<').replaceAll('&amp;', '&')), { action: '/share', params: fieldnotes.params });
});

test('text only has no SEND_MULTIPLE; no target, no activity', () => {
  const xml = androidShareActivity({ action: '/s', params: { text: 't' } }).join('\n');
  assert.doesNotMatch(xml, /SEND_MULTIPLE/);
  assert.equal(androidShareActivity(undefined), null);
});

test("a share's fields replace the action's query and stay before its fragment, as the Web Share Target spec has it", () => {
  // https://w3c.github.io/web-share-target/, "Handling incoming shares": a GET share sets the action URL's query.
  const at = (action, share) => webShareLocation({ action, params: { title: 'title', text: 'text' } }, share);
  // Form-encoded, as the spec's serializer writes it: a space is `+`.
  assert.equal(at('/share', { text: "hello there! (it's ~5*)" }), '/share?text=hello+there%21+%28it%27s+%7E5*%29');
  assert.equal(at('/share?from=sheet', { text: 'hello' }), '/share?text=hello');
  assert.equal(at('/share#preview', { text: 'hello' }), '/share?text=hello#preview');
  assert.equal(at('/share?from=sheet#preview', { title: 'T', text: 'hello' }), '/share?title=T&text=hello#preview');
  // Nothing shared under a member: the action's path and fragment, its query still replaced.
  assert.equal(at('/share?from=sheet#preview', {}), '/share#preview');
  assert.equal(at('/share', {}), '/share');
  for (const action of ['/share', '/share?from=sheet', '/share#preview'])
    assert.equal(new URL(at(action, { text: 'hello' }), 'https://example.test').searchParams.get('text'), 'hello');
});

test('share_target.hosts scopes registration per host while keeping included native output identical', async () => {
  const { nativeManifestMetadata, validate, webAppManifest } = await import('./app.mjs');
  const { binaryInputChanges } = await import('./publisher.mjs');
  const { shareInfo } = await import('../host/apple/extensions.mjs');
  const schema = await Bun.file(new URL('./app.schema.json', import.meta.url)).json();
  const member = schema.properties.share_target;
  const nativeOnly = { ...fieldnotes, hosts: ['ios', 'macos', 'android'] };
  for (const hosts of [['ios', 'macos', 'android'], ['ios', 'android'], ['ios'], ['web']]) {
    assert.deepEqual(validate({ ...fieldnotes, hosts }, member, 'share_target', schema), [], JSON.stringify(hosts));
    assert.deepEqual(shareTargetProblems({ share_target: { ...fieldnotes, hosts } }), [], JSON.stringify(hosts));
  }
  for (const bad of [[], ['windows'], ['ios', 'windows'], ['tvos'], ['linux'], ['apple'], ['phone'], ['ios', 'ios'], 'ios', null, false])
    assert.ok(validate({ ...fieldnotes, hosts: bad }, member, 'share_target', schema).length, JSON.stringify(bad));
  assert.match(validate({ ...fieldnotes, hosts: ['windows'] }, member, 'share_target', schema).join('\n'), /"windows".*is not one of/);
  assert.deepEqual(validate({ ...fieldnotes, hosts: ['ios', 'ios'] }, member, 'share_target', schema), ['share_target.hosts[1]: duplicate item "ios"']);
  assert.ok(validate({ ...fieldnotes, web: false }, member, 'share_target', schema).length);
  assert.equal(shareTargetOn({ ...fieldnotes, hosts: 'web' }, 'web'), false);
  assert.equal(shareTargetOn({ ...fieldnotes, hosts: null }, 'web'), false);
  assert.throws(() => shareTargetOn(fieldnotes, 'apple'), /unknown host apple/);

  // Omitting web removes share_target from the web manifest and skips web rewrite notes.
  const notes = [];
  assert.equal(webShareTarget(nativeOnly, notes), null);
  assert.deepEqual(notes, []);
  const webManifest = webAppManifest({ share_target: nativeOnly, host: { web: { base: '/app/' } } }, 'Fixture', notes);
  assert.ok(!Object.hasOwn(webManifest, 'share_target'));
  assert.deepEqual(notes, []);

  // Omitting hosts keeps the default web manifest; explicit web produces the same manifest without leaking hosts.
  assert.deepEqual(webAppManifest({ share_target: fieldnotes }, 'Fixture').share_target, webShareTarget(fieldnotes));
  assert.deepEqual(webAppManifest({ share_target: { ...fieldnotes, hosts: ['web'] } }, 'Fixture').share_target, webShareTarget(fieldnotes));

  // Apple and Android derived output is byte-for-byte identical with and without hosts when the host is included.
  assert.deepEqual(appleActivationRule(nativeOnly), appleActivationRule(fieldnotes));
  assert.equal(applePresentation(nativeOnly), applePresentation(fieldnotes));
  assert.equal(appleSharePage(nativeOnly), appleSharePage(fieldnotes));
  assert.deepEqual(appleShareMembers(nativeOnly), appleShareMembers(fieldnotes));
  const owner = target => ({ id: 'dev.exact.fixture', manifest: { share_target: target } });
  assert.deepEqual(shareInfo(owner(nativeOnly), 'group.dev.exact.fixture', 'ios'), shareInfo(owner(fieldnotes), 'group.dev.exact.fixture', 'ios'));
  assert.deepEqual(shareInfo(owner(nativeOnly), 'group.dev.exact.fixture', 'macos'), shareInfo(owner(fieldnotes), 'group.dev.exact.fixture', 'macos'));
  assert.deepEqual(shareInfo(owner({ ...fieldnotes, hosts: ['web'] }), 'group.dev.exact.fixture', 'ios'), {});
  assert.deepEqual(shareInfo(owner({ ...fieldnotes, hosts: ['ios'] }), 'group.dev.exact.fixture', 'macos'), {});
  assert.deepEqual(androidShareActivity(nativeOnly), androidShareActivity(fieldnotes));
  assert.equal(androidShareActivity({ ...fieldnotes, hosts: ['ios', 'macos'] }), null);
  assert.equal(androidShareActivity({ ...fieldnotes, hosts: ['ios', 'macos'], claim: 'acknowledged' }), null);
  assert.throws(() => androidShareActivity({ ...fieldnotes, hosts: ['android'], claim: 'acknowledged' }), /not yet supported on Android/);

  // Android preserves base-commit receipt encoding (no share_target key) for absent, omitted, and included targets,
  // and records `share_target: false` only when `hosts` explicitly excludes Android.
  const androidManifest = share_target => ({ app: { id: 'dev.exact.fixture', name: 'Fixture' }, ...(share_target ? { share_target } : {}) });
  const androidCompat = { target: 'aarch64-linux-android', delivery: {}, inputs: { platform: 'android', store: { L: 'A' }, keys: {} } };
  const androidEvidence = manifest => ({
    version: 1,
    metadata: { ...nativeManifestMetadata(manifest, 'android'), delivery: androidCompat.delivery, store: androidCompat.inputs.store, keys: androidCompat.inputs.keys },
    files: [], directories: [], absent: [], links: [],
  });
  const mNone = androidManifest(null), mOmitted = androidManifest(fieldnotes), mIncluded = androidManifest({ ...fieldnotes, hosts: ['android', 'web'] }), mExcluded = androidManifest({ ...fieldnotes, hosts: ['web'] }), mIosOnly = androidManifest({ ...fieldnotes, hosts: ['ios'] });
  const baseCommitReceipt = {
    version: 1,
    metadata: { app: mOmitted.app, host: {}, icons: [], delivery: androidCompat.delivery, store: androidCompat.inputs.store, keys: androidCompat.inputs.keys },
    files: [], directories: [], absent: [], links: [],
  };
  assert.equal(nativeManifestMetadata(mNone, 'android').share_target, undefined);
  assert.equal(nativeManifestMetadata(mOmitted, 'android').share_target, undefined);
  assert.equal(nativeManifestMetadata(androidManifest({ ...fieldnotes, claim: 'acknowledged' }), 'android').share_target, undefined);
  assert.deepEqual(nativeManifestMetadata(mIncluded, 'android'), nativeManifestMetadata(mOmitted, 'android'));
  assert.equal(nativeManifestMetadata(mExcluded, 'android').share_target, false);
  assert.equal(nativeManifestMetadata(mIosOnly, 'android').share_target, false);
  // Base-commit Android receipt transitions: untouched omitted and explicit Android-included stay compatible;
  // narrowing to exclude Android flags a required APK rebuild.
  assert.deepEqual(binaryInputChanges(null, { dir: '.', manifest: mOmitted }, androidCompat, [], baseCommitReceipt), []);
  assert.deepEqual(binaryInputChanges(null, { dir: '.', manifest: mIncluded }, androidCompat, [], baseCommitReceipt), []);
  assert.deepEqual(binaryInputChanges(null, { dir: '.', manifest: androidManifest(nativeOnly) }, androidCompat, [], baseCommitReceipt), []);
  assert.deepEqual(binaryInputChanges(null, { dir: '.', manifest: mExcluded }, androidCompat, [], baseCommitReceipt), ['share_target']);
  assert.deepEqual(binaryInputChanges(null, { dir: '.', manifest: mExcluded }, androidCompat, [], androidEvidence(mIncluded)), ['share_target']);
  assert.deepEqual(binaryInputChanges(null, { dir: '.', manifest: mIncluded }, androidCompat, [], androidEvidence(mExcluded)), ['share_target']);
  assert.deepEqual(binaryInputChanges(null, { dir: '.', manifest: androidManifest({ ...fieldnotes, hosts: ['ios', 'macos'] }) }, androidCompat, [], androidEvidence(mExcluded)), []);

  // Simulated shares obey hosts on registrable hosts; painted hosts (linux/windows) allow any native host or omitted hosts.
  assert.throws(() => webShareLocation(nativeOnly, { text: 'hello' }), /app\.json.*share_target\.hosts.*web/);
  const dir = mkdtempSync(join(tmpdir(), 'share-target-hosts-linux-windows-'));
  const saved = Object.fromEntries(['CARGO_TARGET_DIR', 'EXACT_VARIANT', 'EXACT_VARIANT_APP', 'EXACT_APP_SPELLING', 'EXACT_CHECKOUT_SPELLING'].map(k => [k, process.env[k]]));
  try {
    process.env.CARGO_TARGET_DIR = join(dir, 'target');
    delete process.env.EXACT_VARIANT;
    delete process.env.EXACT_VARIANT_APP;
    writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "hi"\n');
    const write = share_target => writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'Fixture', app: { id: 'dev.exact.fixture', name: 'Fixture' }, share_target }));
    const manifestPrefix = `share: ${join(realpathSync(dir), 'app.json')} `;
    write({ action: '/share', hosts: ['ios', 'android'], params: { text: 'text' } });
    assert.throws(() => appShareTarget(dir, 'web'), /app\.json.*share_target\.hosts.*web/);
    assert.throws(() => appShareTarget(dir, 'mac'), /app\.json.*share_target\.hosts.*macos/);
    assert.throws(() => appShareTarget(dir, 'macos'), /app\.json.*share_target\.hosts.*macos/);
    assert.throws(() => appShareTarget(dir, 'host'), /app\.json.*share_target\.hosts.*macos/);
    assert.equal(appShareTarget(dir, 'linux').action, '/share');
    assert.equal(appShareTarget(dir, 'windows').action, '/share');
    assert.equal(appShareTarget(dir, 'ios').action, '/share');
    assert.equal(appShareTarget(dir, 'host-ios').action, '/share');
    assert.equal(appShareTarget(dir, 'android').action, '/share');
    write({ action: '/share', hosts: ['ios', 'macos', 'android', 'web'], params: { text: 'text' } });
    assert.equal(appShareTarget(dir, 'linux').action, '/share');
    assert.equal(appShareTarget(dir, 'windows').action, '/share');
    write({ action: '/share', hosts: ['web'], params: { text: 'text' } });
    for (const painted of ['linux', 'windows']) {
      assert.throws(() => appShareTarget(dir, painted), (err) => {
        assert.ok(err.message.startsWith(manifestPrefix), err.message);
        const detail = err.message.slice(manifestPrefix.length);
        return /share_target\.hosts/.test(detail) && !/linux|windows/i.test(detail);
      });
    }
    assert.equal(appShareTarget(dir, 'web').action, '/share');
    write({ action: '/share', params: { text: 'text' } });
    assert.equal(appShareTarget(dir, 'linux').action, '/share');
    assert.equal(appShareTarget(dir, 'windows').action, '/share');
    assert.equal(appShareTarget(dir, 'web').action, '/share');
  } finally {
    for (const [k, v] of Object.entries(saved)) if (v === undefined) delete process.env[k]; else process.env[k] = v;
    rmSync(dir, { recursive: true, force: true });
  }
});

test("Apple's extension shows the compose sheet unless the app declares the confirmation, which has no post button to name", async () => {
  const { validate } = await import('./app.mjs');
  const schema = await Bun.file(new URL('./app.schema.json', import.meta.url)).json();
  const member = schema.properties.share_target;
  const declared = apple => ({ ...fieldnotes, apple });
  assert.equal(applePresentation(fieldnotes), 'compose');
  assert.equal(applePresentation(declared({ postTitle: 'Save' })), 'compose');
  assert.equal(applePresentation(declared({ presentation: 'confirmation' })), 'confirmation');
  for (const presentation of ['compose', 'confirmation']) assert.deepEqual(validate(declared({ presentation }), member, 'share_target', schema), []);
  assert.ok(validate(declared({ presentation: 'save' }), member, 'share_target', schema).length);
  // The extension runs no app code (D4), so the member has no word for an app's own page script.
  for (const key of ['preprocessing', 'NSExtensionJavaScriptPreprocessingFile']) assert.ok(validate(declared({ [key]: 'share/page.js' }), member, 'share_target', schema).length, key);
  assert.deepEqual(shareTargetProblems({ share_target: declared({ presentation: 'compose', postTitle: 'Save' }) }), []);
  assert.deepEqual(shareTargetProblems({ share_target: declared({ presentation: 'confirmation' }) }), []);
  assert.match(shareTargetProblems({ share_target: declared({ presentation: 'confirmation', postTitle: 'Save' }) }).join('\n'), /apple\.postTitle.*no post button/);
  // `postTitle` is the button's word as the app writes it; the extension looks nothing up in the app's strings.
  const words = member.properties.apple;
  assert.match(words.properties.postTitle.description, /as written/);
  assert.doesNotMatch(`${words.description} ${words.properties.postTitle.description}`, /strings key/);
});

test('a handler (LLP 1133.024 D4, amended 2026-11-22) is an identifier, and the compose sheet is refused beside it', async () => {
  const { validate } = await import('./app.mjs');
  const schema = await Bun.file(new URL('./app.schema.json', import.meta.url)).json();
  const member = schema.properties.share_target;
  const handled = { ...fieldnotes, handle: 'submitShared' };
  // The Mac's extension, which runs no handler, keeps its default; the iOS one defaults to the confirmation (extensions.test.mjs).
  assert.equal(applePresentation(handled), 'compose');
  assert.deepEqual(validate({ ...handled, hosts: ['ios'] }, member, 'share_target', schema), []);
  assert.match(shareTargetProblems({ share_target: { ...handled, hosts: ['web'] } }).join(' '), /include ios/);
  for (const handle of ['submit-shared', '1submit', '']) assert.ok(validate({ ...fieldnotes, handle }, member, 'share_target', schema).length, handle);
  assert.deepEqual(shareTargetProblems({ share_target: { ...handled, apple: { presentation: 'confirmation' } } }), []);
  assert.match(shareTargetProblems({ share_target: { ...handled, apple: { presentation: 'compose' } } }).join('\n'), /handle.*remove "presentation": "compose"/);
});

test("Apple's extension asks Safari for the page when the app maps url, and only then", () => {
  const mapped = params => ({ action: '/share', params });
  assert.equal(appleSharePage(fieldnotes), false);
  assert.deepEqual(appleActivationRule(fieldnotes), { NSExtensionActivationSupportsText: true, NSExtensionActivationSupportsWebURLWithMaxCount: 1,
    NSExtensionActivationSupportsImageWithMaxCount: 1000, NSExtensionActivationSupportsFileWithMaxCount: 1000 });
  assert.equal(appleSharePage(mapped({ title: 'title', text: 'text' })), false);
  for (const params of [{ url: 'url' }, { title: 'title', url: 'link' }]) {
    assert.equal(appleSharePage(mapped(params)), true);
    assert.deepEqual(appleActivationRule(mapped(params)), { NSExtensionActivationSupportsWebURLWithMaxCount: 1, NSExtensionActivationSupportsWebPageWithMaxCount: 1 });
  }
});

test("an app's own activation rule stands: a dictionary gains the web page when the app maps url, and a predicate is baked as written", () => {
  const owned = (params, rule) => ({ action: '/share', params, apple: { NSExtensionActivationRule: rule } });
  const problems = target => shareTargetProblems({ share_target: target }).join('\n');
  // A dictionary gains the web page, the key Apple's guide requires of an extension that reads a webpage. A count
  // the app wrote stands, and the manifest's own object is not changed.
  const own = { NSExtensionActivationSupportsWebURLWithMaxCount: 1 };
  assert.deepEqual(appleActivationRule(owned({ url: 'url' }, own)), { NSExtensionActivationSupportsWebURLWithMaxCount: 1, NSExtensionActivationSupportsWebPageWithMaxCount: 1 });
  assert.deepEqual(own, { NSExtensionActivationSupportsWebURLWithMaxCount: 1 });
  assert.equal(appleActivationRule(owned({ url: 'url' }, { ...own, NSExtensionActivationSupportsWebPageWithMaxCount: 3 })).NSExtensionActivationSupportsWebPageWithMaxCount, 3);
  assert.equal(problems(owned({ url: 'url' }, own)), '');
  // With no `url` mapped the app's rule is the rule.
  assert.equal(appleActivationRule(owned({ text: 'text' }, own)), own);
  // A predicate is the app's text (D6: the authored rule beats the derived one). The bake neither adds to it nor
  // judges what it matches: one that takes the page's property list by a broader type, by its own type, or not at
  // all is baked as written, with `url` mapped or not.
  const predicate = type => `SUBQUERY(extensionItems, $item, SUBQUERY($item.attachments, $a, ANY $a.registeredTypeIdentifiers UTI-CONFORMS-TO "${type}").@count >= 1).@count >= 1`;
  for (const type of ['public.data', 'com.apple.property-list', 'public.url']) for (const params of [{ url: 'url' }, { text: 'text' }]) {
    assert.equal(appleActivationRule(owned(params, predicate(type))), predicate(type));
    assert.equal(problems(owned(params, predicate(type))), '', `${type} ${JSON.stringify(params)}`);
  }
});

test('share_target.claim: acknowledged validation, reserved _exact_share, web note, and Android refusal', async () => {
  const { validate } = await import('./app.mjs');
  const schema = await Bun.file(new URL('./app.schema.json', import.meta.url)).json();
  const member = schema.properties.share_target;
  for (const claim of ['delivered', 'acknowledged'])
    assert.deepEqual(validate({ ...fieldnotes, claim }, member, 'share_target', schema), []);
  assert.ok(validate({ ...fieldnotes, claim: 'manual' }, member, 'share_target', schema).length);

  // `claim: "acknowledged"` conflicts with headless `handle`.
  assert.deepEqual(shareTargetProblems({ share_target: { ...fieldnotes, claim: 'acknowledged' } }), []);
  assert.match(
    shareTargetProblems({ share_target: { ...fieldnotes, claim: 'acknowledged', handle: 'saveShare' } }).join('\n'),
    /claim.*handle/i,
  );
  // `_exact_share` is reserved in `params` (text fields or files members).
  for (const badParams of [
    { text: '_exact_share' },
    { title: '_exact_share' },
    { url: '_exact_share' },
    { files: [{ name: '_exact_share', accept: ['text/plain'] }] },
  ]) {
    assert.match(
      shareTargetProblems({ share_target: { action: '/share', method: 'POST', enctype: 'multipart/form-data', params: badParams } }).join('\n'),
      /_exact_share.*reserved/i,
    );
  }
  // Web strips `claim` and records a build note.
  const notes = [];
  const web = webShareTarget({ action: '/share', claim: 'acknowledged', params: { text: 'text' } }, notes);
  assert.equal(web.claim, undefined);
  assert.match(notes.join('\n'), /no durable share inbox/);
  // Android refuses `claim: "acknowledged"` loudly.
  assert.throws(() => androidShareActivity({ ...fieldnotes, claim: 'acknowledged' }), /not yet supported on Android/);
});

test('web-js exact-share-ack: returns 501 for valid UUID and 400 for invalid UUID without net grants', async () => {
  const { createRequestExecutor } = await import('../host/web-js/admission.js');
  const run = createRequestExecutor('dev.exact.test', { entries: [] });
  const okRes = await run({
    method: 'POST',
    url: 'exact-share-ack:',
    body: JSON.stringify({ id: '550e8400-e29b-41d4-a716-446655440000' }),
    raw: new TextEncoder().encode(JSON.stringify({ id: '550e8400-e29b-41d4-a716-446655440000' })),
    scope: null,
  });
  assert.equal(okRes.status, 501);
  assert.match(new TextDecoder().decode(okRes.body), /no durable share inbox/);

  const badRes = await run({
    method: 'POST',
    url: 'exact-share-ack:',
    body: JSON.stringify({ id: 'not-a-uuid' }),
    raw: new TextEncoder().encode(JSON.stringify({ id: 'not-a-uuid' })),
    scope: null,
  });
  assert.equal(badRes.status, 400);
  assert.match(new TextDecoder().decode(badRes.body), /canonical UUID/);
});
