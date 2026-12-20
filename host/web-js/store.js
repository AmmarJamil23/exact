// The durable store's persistence (LLP 1018; rt.js `Store`): its keys loaded from `localStorage` at mount, a commit's
// writes kept once it stands, another tab's taken, and `exclusive` leases. Linked by a plan with a data module, the only
// code that reads or writes the store (host/web-js/build.mjs).
import { Store, secretPrefix, say } from './rt.js';
const MEM = 'exact.key:mem:';
Object.assign(Store, {
  exclusive(k, work) {
    return import('./storage-environment.js').then(m => m.exclusiveSecret(this, secretPrefix(), k, work));
  },
  persist() {
    const p = secretPrefix(), jobs = [];
    for (const [k, v] of this.writes.splice(0)) this.pending.set(k, { v });
    for (const [k, entry] of this.pending) {
      const leased = this.leased?.has(k), live = () => this.pending.get(k) === entry,
        failed = e => {
          if (!live() || entry.warned) return;
          // A lease checks pending to tell a failed save from a completed one.
          if (!leased && !Object.hasOwn(entry, 'before')) this.pending.delete(k);
          entry.warned = true;
          say(`store ${k} failed: ${e}`);
        },
        write = () => {
          try {
            const before = localStorage.getItem(p + k);
            if (Object.hasOwn(entry, 'before') && entry.before !== before) {
              this.pending.delete(k);
              return this.peer(k, before);
            }
            entry.before = before;
            entry.v == null || entry.v.startsWith(MEM) ? localStorage.removeItem(p + k) : localStorage.setItem(p + k, entry.v);
            this.pending.delete(k);
          } catch (e) {
            failed(e);
          }
        };
      if (!leased && Object.hasOwn(entry, 'before')) {
        entry.retry ??= import('./storage-environment.js')
          .then(m => m.retrySecretWrite(p + k, live, write))
          .catch(failed)
          .finally(() => { delete entry.retry; });
        jobs.push(entry.retry);
      } else write();
    }
    return Promise.all(jobs);
  },
  load() {
    if (globalThis.__exactRender) return;
    const p = secretPrefix();
    try {
      for (let i = 0; i < localStorage.length; i++) {
        const k = localStorage.key(i);
        if (k.startsWith(p)) {
          const v = localStorage.getItem(k);
          if (!v?.startsWith(MEM)) this.map.set(k.slice(p.length), v);
        }
      }
    } catch {}
    // A queued event can predate this tab's sign-out or token rotation (LLP 1030.004 D2).
    globalThis.addEventListener?.('storage', e => {
      if (e.storageArea !== globalThis.localStorage) return;
      const update = k => {
        try { if (localStorage.getItem(p + k) !== e.newValue) return; } catch { return; }
        this.peer(k, e.newValue);
      };
      if (e.key == null) for (const k of [...this.map.keys()]) update(k);
      else if (e.key.startsWith(p)) update(e.key.slice(p.length));
    });
  },
});
