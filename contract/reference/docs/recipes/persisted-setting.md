# Recipe: a remembered setting

End a root `state` with `persist` to keep a setting across launches. The runner reads it before the first frame and saves each change. This example remembers a tip and a temperature unit.

```contract
component App
  state tipPercent = 18 persist
  state units = "C" persist
  action tip(p: number)
    tipPercent = p
  action unit(u: string)
    units = u
  view
    column padding=16 gap=12
      text "Tip" role="heading" aria-level=2
      row role="radiogroup" aria-label="Tip"
        for p in [15, 18, 20, 25] key=p
          button role="radio" aria-checked=(tipPercent == p) press=tip(p) testId=`tip-${p}` flex=1
            text `${p}%`
      text "Temperature" role="heading" aria-level=2
      row role="radiogroup" aria-label="Temperature"
        button role="radio" aria-checked=(units == "C") press=unit("C") testId="unit-c" flex=1
          text "°C"
        button role="radio" aria-checked=(units == "F") press=unit("F") testId="unit-f" flex=1
          text "°F"
```

In `app.test.contract`, use `stored` to start with a choice the buttons no longer offer. A reload keeps the new choice. The next test starts fresh.

```contract-test
test "replace an old tip and keep both settings"
  stored tipPercent 17
  expect state tipPercent == 17
  tap "tip-20"
  tap "unit-f"
  reload
  expect state tipPercent == 20
  expect state units == "F"

test "a fresh install starts from the declared values"
  expect state tipPercent == 18
  expect state units == "C"
```

Run `exact test` without a host. The fixture must match the setting's type. Apps with an origin collection cannot use `stored`.
To try the buttons, run `exact open /`, `exact press tip-20` and `exact show`. For a host, start with `exact open web /` or `exact open ios /`.

### Sharing browser settings across publications

List the root settings that need stable keys in `app.json`. Two same-origin apps can share them by declaring the same namespace, version and slot names. Omit `namespace` to use the app's own ID.

```json
{
  "web_settings": {
    "namespace": "org.example.editor",
    "version": 1,
    "slots": {
      "maximum": { "from": [{ "key": "editor:renderScale", "path": ["max"] }] },
      "factor": { "from": [{ "key": "editor:renderScale", "path": ["factor"] }] }
    }
  }
}
```

Declare `state maximum = 1 persist` and `state factor = 1 persist` in the root component. An old JSON value `{"max":1,"factor":0.75}` initializes each setting independently. The slot's type checks each imported value. Omit the path to import a whole value, or use an empty slot declaration to start from its Contract initializer. The first valid import is kept separately from explicit choices, so a stale page or a later import cannot replace a user's choice for an unchanged slot. A version change starts new keys.

### How settings work

- **First frame.** If a value is missing or its type has changed, the app starts with the declared value. Check `logs` for a type mismatch.
- **Storage.** Renaming a state changes its key in browser `localStorage`, Apple `UserDefaults` or the Linux settings file.
- **Types.** Keep a number, string or bool, or an option or list of one. Use a source for records (`type-persist-type`). Pass the root setting to children as a prop (`type-persist-child`).
- **Size.** Hostless tests, Apple and Android allow 256 KiB per encoded setting. Browser writes allow 16 KiB of UTF-8 JSON for slots in `web_settings` and 65,536 UTF-16 code units of JSON for other slots.
- **A derive is never persisted.** Persist what it reads (`syntax-persist-derive`).
- **Single choice.** Use a `radiogroup` with `aria-checked` on the selected radio. It supports arrow keys on the web. Use a `tablist` to switch panels.
