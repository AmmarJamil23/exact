# Forma bindings cannot be generated from a package-only app's Contract path

**Status:** Closed

Directory and entry paths now use the same package designs.

**Systems:** contract/cli/src/forma_gen_cli.rs
**Severity:** P3
**Author:** Codex, from the 2026-11-12 project review
**Date:** 2026-11-12

An app that gets its design from a package can generate bindings when passed as
a directory, but the advertised `app.contract` input fails with “has no design.”
The same app builds successfully. Tools that consistently pass the entry file
must special-case this app layout or add an otherwise unnecessary `app.forma`.

At `87343e7b9`, the fallback in `contract/cli/src/forma_gen_cli.rs` checks
for package designs only when `input.is_dir()`. The existing package-only
generation test in `contract/cli/tests/it/forma_serve_packages.rs` passes the
directory.

## Reproduction

Create this app directory without an `app.forma`.

```text
app.contract
node_modules/@acme/reading/package.json
node_modules/@acme/reading/index.contract
node_modules/@acme/reading/reading.forma
```

`app.contract`:

```contract
use ReadingCard from "@acme/reading"
component App
  view
    column
      ReadingCard()
```

`package.json`:

```json
{"name":"@acme/reading","version":"1.0.0","exports":{".":"./index.contract"}}
```

`index.contract`:

```contract
component ReadingCard
  view
    column background-color="reading.card"
      text "Card"
```

`reading.forma`:

```text
forma reading

theme
  reading.card = #112233
```

From the checkout, run the existing compiler:

```sh
target/debug/contract build /absolute/path/to/app/app.contract --json
target/debug/contract forma gen rust /absolute/path/to/app
target/debug/contract forma gen rust /absolute/path/to/app/app.contract
```

The build and directory generation exited 0. Directory generation wrote a
binding for `reading.card`. File-path generation exited 2 and reported that the
same app “has no design.”

Normalize an app entry path to its app directory before looking for package
designs, and cover both advertised input forms in the package-only test.
