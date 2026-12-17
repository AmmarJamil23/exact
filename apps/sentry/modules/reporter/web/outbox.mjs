import { makeOfflineTransport, parseEnvelope, serializeEnvelope } from './sdk.generated.mjs';

// each update is one transaction so two tabs cannot claim the same envelope.
function update(database, name, change) {
  return new Promise((resolve, reject) => {
    const open = database.open(name, 1);
    open.onupgradeneeded = () => open.result.createObjectStore('outbox');
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      if (!db.objectStoreNames.contains('outbox')) {
        db.close();
        return resolve();
      }
      const transaction = db.transaction('outbox', 'readwrite');
      db.close();
      const store = transaction.objectStore('outbox');
      const read = store.get('events');
      let result;
      transaction.oncomplete = () => resolve(result);
      transaction.onabort = () => reject(transaction.error);
      read.onsuccess = () => {
        const rows = Array.isArray(read.result) ? read.result : [];
        const pending = rows.filter(item => item?.expires > Date.now());
        result = change(pending);
        if (pending.length) store.put(pending, 'events');
        else if (read.result) store.delete('events');
      };
    };
  }).catch(() => undefined);
}

export function outbox(database, dsn, signal, limit = 30) {
  const name = 'sentry:' + dsn;
  const deadlines = new WeakMap();
  async function save(envelope, first) {
    const bytes = serializeEnvelope(envelope);
    const size = typeof bytes === 'string' ? new TextEncoder().encode(bytes).length : bytes.length;
    if (size > 256 * 1024) return;
    const expires = deadlines.get(envelope) ?? Date.now() + 24 * 60 * 60 * 1000;
    return update(database, name, pending => {
      if (first) {
        // a retry was older than any entries queued while its request was in flight.
        if (pending.length < limit) pending.unshift({ bytes, expires });
      } else {
        pending.push({ bytes, expires });
        if (pending.length > limit) pending.splice(0, pending.length - limit);
      }
    });
  }
  return {
    push: envelope => save(envelope, false),
    unshift: envelope => save(envelope, true),
    async shift() {
      if (signal.aborted) return;
      return update(database, name, pending => {
        while (pending.length && !signal.aborted) {
          const item = pending.shift();
          try {
            const envelope = parseEnvelope(item.bytes);
            deadlines.set(envelope, item.expires);
            return envelope;
          } catch {
            // discard a corrupt entry without blocking later events.
          }
        }
      });
    },
  };
}

export function offlineTransport(transport, deployment, signal, platform = globalThis) {
  const { dsn, maxCacheItems, webOfflineCache } = deployment;
  if (webOfflineCache === false) return transport;
  return options => {
    let database;
    try { database = platform.indexedDB; } catch {}
    if (!database) return transport(options);
    const online = transport(options);
    const retry = makeOfflineTransport(() => online)({
      ...options, createStore: () => outbox(database, dsn, signal, maxCacheItems ?? 30), flushAtStartup: true,
    });
    platform.addEventListener('online', () => retry.flush(), { signal });
    return {
      flush: retry.flush,
      send(envelope) {
        // the sdk's offline transport persists every replay before sending it, even when online.
        const recording = envelope[1].some(([item]) => item.type === 'replay_recording');
        return (recording ? online : retry).send(envelope);
      },
    };
  };
}
