/// LLP 1016.000 D10: a module needs the newest runtime whose option it names,
/// so one that uses nothing newer goes to a binary whose prelude is older.
#[test]
fn a_bundle_needs_the_runtime_of_the_newest_option_it_names() {
    let needs = |bundle: &[u8]| super::typescript_runtime_of(bundle, "");
    assert_eq!(needs(b"export const answer = () => 'idle';"), 0);
    assert_eq!(needs(b"fetch(u)"), 0);
    assert_eq!(needs(b"new FormData()"), 19);
    assert_eq!(needs(b"crypto.subtle.sign('HMAC', k, b)"), 19);
    assert_eq!(
        needs(b"crypto.subtle.encrypt({name: 'AES-GCM', iv}, k, b)"),
        19
    );
    assert_eq!(
        needs(b"crypto.subtle.deriveBits({name: 'PBKDF2'}, k, 256)"),
        19
    );
    assert_eq!(
        needs(b"crypto.subtle.deriveBits({name: 'HKDF'}, k, 256)"),
        19
    );
    assert_eq!(
        needs(b"crypto.subtle.verify('RSASSA-PKCS1-v1_5', k, s, b)"),
        19
    );
    assert_eq!(
        needs(b"crypto.subtle.generateKey('Ed25519', true, ['sign', 'verify'])"),
        19
    );
    assert_eq!(needs(b"export const turnBudgetsJson = '{}';"), 16);
    assert_eq!(needs(b"fetch(u, {exactPrefetch: true})"), 13);
    assert_eq!(
        needs(b"fetch(u, {exactPrefetch: true, exactPreload: 'feed'})"),
        13
    );
    assert_eq!(needs(b"fetch(u, {exactPreload: 'feed'})"), 13);
    assert_eq!(
        needs(b"fetch(u, {exactPreload: 'feed', cache: 'default'})"),
        13
    );
    assert_eq!(needs(b"fetch(u, {redirect: 'manual'})"), 2);
    assert_eq!(needs(b"fetch(u, {cache: 'no-store'})"), 11);
    assert_eq!(
        needs(b"fetch(u, {cache: 'default', exactIdleTimeout: n})"),
        15
    );
    assert_eq!(needs(b"fetch(u, {exactBodyFrom: p})"), 1);
    assert_eq!(needs(b"fetch(u, {exactBodyTo: p, exactBodyFrom: q})"), 4);
    assert_eq!(needs(b"fetch(u, {signal: AbortSignal.timeout(5e3)})"), 5);
    assert_eq!(
        needs(b"fetch(u, {method:\"POST\",exactUploadProgress:!0,exactStream:m})"),
        5
    );
    // LLP 1133.007 D6a's operations.
    assert_eq!(
        needs(b"const l = await storage.fs.flock(p, {timeout: 0})"),
        6
    );
    assert_eq!(needs(b"(await fs.lstat(p)).isSymbolicLink"), 6);
    assert_eq!(needs(b"return new Response(body, {status: 201})"), 8);
    assert_eq!(needs(b"return new globalThis.Response(body)"), 8);
    assert_eq!(needs(b"return Response.redirect(u, 303)"), 8);
    assert_eq!(needs(b"const copy = (await fetch(u)).clone()"), 7);
    assert_eq!(needs(b"const copy = r.clone.call(r)"), 7);
    assert_eq!(needs(b"const {clone: copy} = r; return copy.call(r)"), 7);
    assert_eq!(needs(b"return (await fetch(u)).statusText"), 7);
    assert_eq!(needs(b"if (r.bodyUsed) return"), 7);
    assert_eq!(needs(b"const c = structuredClone(v)"), 0);
    assert_eq!(needs(b"return Response.json({a: 1})"), 8);
    // LLP 1016.000 D11's idle timeout.
    assert_eq!(
        needs(b"fetch(u, {exactStream: m, exactIdleTimeout: 6e4})"),
        15
    );
    // LLP 1016.000 D12's stream open response head.
    assert_eq!(
        needs(b"fetch(u, {exactStream: m, exactStreamOpen: true})"),
        20
    );
    // LLP 1133.024 D3's durable share acknowledgement.
    assert_eq!(needs(b"await acknowledgeShare(id)"), 21);
    // LLP 1133.000 §2 (#2380): per-process identity.
    assert_eq!(needs(b"exactProcess().id"), 22);
    // #2759: encoding streams and disposal well-known symbols.
    assert_eq!(needs(b"stream.pipeThrough(new TextDecoderStream())"), 23);
    assert_eq!(needs(b"new TextEncoderStream()"), 23);
    assert_eq!(needs(b"Symbol.dispose"), 23);
    assert_eq!(needs(b"Symbol.asyncDispose"), 23);
    // LLP 1195.000 D5 (#2721): Headers.prototype.getSetCookie().
    assert_eq!(needs(b"response.headers.getSetCookie()"), 24);
    assert_eq!(needs(b"socket.notifyWhenLow(4096)"), 25);
    assert_eq!(needs(b"await storage.fs.readRange(p, 0, 1024)"), 26);
    assert_eq!(needs(b"fetch(u, {keepalive: true})"), 27);
    assert_eq!(needs(b"fetch(u, {exactBodyFrom, exactBodyRange})"), 29);
    assert_eq!(
        needs(b"new Request(u, {credentials: 'omit'}).credentials"),
        28
    );
    assert_eq!(
        needs(b"fetch(u, {exactStream: m, exactProtocols: names})"),
        12
    );
    // LLP 1153.002: the bundle's launch module asks for the settings a launch may give.
    assert_eq!(
        needs(b"var exact = (function(exports) {\n__exact_launch_settings([\"API_BASE_URL\"]);"),
        14
    );
    // A transaction's options are data: what decides 10 is the grant.
    let transaction = b"await db.transaction(m.commands, m.options)";
    assert_eq!(needs(transaction), 0);
    let with = |grants: &str| super::typescript_runtime_of(transaction, grants);
    assert_eq!(with("browser.automation"), 18);
    assert_eq!(with("sqlite.open app:/data/a.db"), 10);
    assert_eq!(with("fs.read app:/data\n  sqlite.open app:/data"), 10);
    assert_eq!(with("# sqlite.open app:/data/a.db\nfs.read app:/data"), 0);
    assert_eq!(with("fs.write app:/data/sqlite.open"), 0);
}
