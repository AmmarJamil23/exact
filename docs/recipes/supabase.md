# Recipe: a Supabase backend (Auth, tables, Storage, Functions)

Copy both `supabase.ts` blocks from `bun exact.mjs docs supabase session` and
the next section. Install the published clients with
`bun add @supabase/postgrest-js @supabase/storage-js @supabase/functions-js`.

```ts
import { session, signInAnonymously, supabase, PROJECT, SESSION } from './supabase.ts';
export const grants = `net.fetch ${PROJECT}\nsecret.keep ${SESSION}`;
const ok = <T,>({ data, error }: { data: T; error: unknown }): T => { if (error) throw error; return data; };
const sources: Sources = {
  currentSession: async ([now], store) => {
    const s = await session(store, now);
    return { userId: s?.user.id ?? '', anonymous: s?.user.is_anonymous ?? true, expiresAt: s?.expires_at ?? 0 };
  },
  signInAnonymously: async ([now], store) => { await signInAnonymously(store, now); return { ok: true, error: '' }; },
  notes: async ([user], store) => ok(await (await supabase(store, undefined, user)).db.from('notes').select('id,text').order('id')) ?? [],
  save: async ([text, user, now], store) => {
    const { db } = await supabase(store, now, user);
    const { error } = await db.from('notes').insert({ text });
    return { ok: !error, error: error?.message ?? '' };
  },
};
```

```text
  resource time = exactTime() as shape Time
  state now = 0
  resource session = currentSession() with time.epochAtZero + now as shape Session else empty(userId="", anonymous=true, expiresAt=0)
  resource loadedNotes = notes(session.userId) with session.expiresAt when session.userId != "" as shape Note[] else empty()
  derive notes = current(loadedNotes) ? loadedNotes : []
  mutation started as shape Reply refreshes session
  mutation saved as shape Reply queue refreshes loadedNotes
  task renew mount
    every(60000, tick)
  task anonymous when session.userId == "" and not pending(session)
    after(1, start)
  action start
    if not pending(started)
      send started = signInAnonymously(time.epochAtZero + performanceNow())
  action tick
    now = performanceNow()
  action save(text: string)
    send saved = save(text, session.userId, time.epochAtZero + performanceNow())
```

Render `notes` with test IDs like `note-1`. `current` keeps rows on failure
only for the same user.

```contract-test
test "switching users hides old notes"
  answer source currentSession with {"userId":"a","anonymous":true,"expiresAt":3600}
  answer source notes with [{"id":"1","text":"Private"}]
  expect tree has "note-1"
  fail source notes
  answer source currentSession with {"userId":"b","anonymous":true,"expiresAt":3600}
  clock data
  expect tree missing "note-1"
```

Sign in by mutation to avoid restarting a read. `with` repeats
the read when the minute tick or a write rotates the token.
Pass the user ID to bind queued saves. For setup, Apple, sign-out and files,
see `docs supabase accounts` and the next section.

`supabase-js`, `auth-js` and Realtime do not run here: `docs supabase limits`.
Tested against a loopback stand-in on the web and Hermes, not a live project.
