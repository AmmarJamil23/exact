# @exact/quick-actions and Shelf's intents: drives and qualification

Simulator drives use XCTest; the other drives below are by hand (LLP
1133.023 §11 and §14). Each step says what to see.
Record the date, the OS version and what happened beside each step when
you run it.

The Apple host's lines are in the system's log under subsystem
`dev.exact`, category `tools` (`log stream --predicate 'subsystem ==
"dev.exact"'` on the Mac, Console.app for a phone): each call's arrival,
whether a session was booted for it, and its outcome.

The app is Shelf (`apps/shelf`): the manifest's Add Book (`/add`), its
`index` task's Continue *title*, and the tools Log Pages and Add to Shelf.

## iOS simulator qualification

2026-11-12, Shelf source `9de42ee4`, Xcode 27.2 (27B52), iOS 27.0 (24A434),
iPhone 18 Pro, `lane-sim-1` (`0430DA24-F984-466E-B567-46EEC01FD156`).
Shelf built with both faced tools and their metadata and installed successfully:

```
bun host/apple/build.mjs --ios shelf-apple --sim "$EXACT_LANE_SIM"
bun packages/quick-actions/test/apple-ui.mjs 0430DA24-F984-466E-B567-46EEC01FD156 target/shelf-ios-reach-2026-11-12/round-2-run-2
```

The combined run passed all four tests, with 0 failures in 57.947 s.
Screenshots and accessibility hierarchies were inspected under
`target/shelf-ios-reach-2026-11-12/round-2-run-2/`:

| Drive | Result | Evidence within that directory |
| --- | --- | --- |
| 1: cold Add Book | Pass, 12.767 s; the menu opens New Book | `quick-cold-2.*`, `quick-cold-3.*` |
| 2: warm Add Book | Pass, 16.168 s; launched on Library before backgrounding | `quick-warm-2.*`, `quick-warm-3.*` |
| 3: Spotlight opens the book | Pass, 14.564 s; selects Shelf's Piranesi, Susanna Clarke and opens Piranesi | `spotlight-1.*`, `spotlight-2.*` |
| 4: Shortcuts lists Log Pages | Pass, 14.447 s; Log Pages is in the action picker | `shortcuts-3.*` |

`xcodebuild.log` records each pass and the suite total; the result bundle is
`results-1794485255787.xcresult`. The install log is
`../round-2-build.log`. CoreSimulator answered throughout, and installation
with the intents module succeeded.

Spotlight's field belongs to `com.apple.Spotlight`. The drive selects the
exact title-and-author cell and scrolls it above the floating search field
before tapping; the book screenshot and hierarchy show Piranesi and Susanna
Clarke. Shortcuts' search uses XCTest's private `idleAnimationWaitEnabled`
switch to avoid Xcode 27.2's missing animation-completion notification. It
still requires the search field and Log Pages to appear, and restores the
switch after the search. Test 4 qualifies metadata discovery; executing
Log Pages, Siri and authentication on a phone remain the steps below.

## iPhone

Build and install: `bun host/apple/build.mjs --ios --device --run
shelf-apple`.

1. **The Home Screen's menu, cold.** Swipe Shelf away in the app
   switcher. Long press its icon: Add Book is in the menu with a plus,
   and Continue *Piranesi* (the book last opened) below it once Shelf has
   run once. Tap Add Book: Shelf opens on the add sheet.
2. **Warm.** With Shelf in the background on its library, long press and
   tap Add Book: the add sheet comes up over the library.
3. **Spotlight.** Swipe down on the Home Screen and type a seed book's
   title (*Piranesi*): the book is a result under Shelf. Tap it: Shelf
   opens on that book. Add *Dune* in Shelf, leave, search "dune": it is
   there; remove it in Shelf, search again: it is gone.
4. **Shortcuts.** In the Shortcuts app, add an action, search "Log
   Pages": Shelf's Log Pages is listed. Make a shortcut of it, pick a
   book (the picker lists Shelf's books, searched by title or author) and
   a page, and run it with Shelf swiped away: it reports done, and opening
   Shelf shows that page on the book. Run it again with Shelf open on the
   book: the page changes in place.
5. **Siri.** Say "Log pages in Shelf": Siri asks for the book and the
   page, then reports done; Shelf shows the page.
6. **Locked.** Lock the phone and run the shortcut from Siri: it asks to
   unlock first (the face's default, `requiresAuthentication`).

## Mac

Build: `bun host/apple/build.mjs --run shelf-apple`.

7. **The Dock menu.** Right-click Shelf's Dock icon: Add Book and Continue
   *title* are above the system's items. Choose Add Book: Shelf comes to
   the front on the add sheet.
8. **Spotlight.** Cmd-Space, type a seed book's title: the book is a
   result under Shelf; Return opens it.
9. **Shortcuts, Shelf quit.** Quit Shelf. In Shortcuts make a one-action
   shortcut of Log Pages and run it: record what opens (a window, nothing,
   the app in the Dock) beside what a hand-built Mac app's intent opens
   (§15 question 5), and that Shelf shows the page when opened.

## Android phone

Build: `bun scripts/agent-android.mjs build shelf --apk`, then `adb
install -r` the APK it names.

10. **The launcher's menu.** Long press Shelf's icon: Add Book and, after
    Shelf has run once, Continue *title*. Add Book has a plus icon;
    Continue keeps the launcher's circle because it declares no symbol.
    Tap Add Book, cold and with Shelf in the background: Shelf shows the
    add sheet each time.
11. **A pinned shortcut.** Drag Continue *title* from the menu to the
    Home Screen: it keeps the launcher's circle. Tap it: Shelf opens on
    the book.
12. **A URL from outside.** `adb shell am start -a
    android.intent.action.VIEW -d /add -n <package>/dev.exact.app.MainActivity`,
    cold and warm: Shelf lands on the add sheet. `-d /nowhere`: Shelf
    opens on its start, and logcat says `open /nowhere: no route matches
    it` when it was running.

On Android 16 QPR2 or later, open Shelf once to index its books.
`adb shell cmd app_function list-app-functions` should list only
`logPages` and `addToShelf` for Shelf. Call `logPages` with
`{"id":"Piranesi","page":50}` after a force stop, then with
`{"id":"seed-2","page":51}` while Shelf runs in the background.
Reopen the book after each call to check its page. A query matching
several books must return an invalid argument with matching titles.

Android resolves `apple.symbol` through the shared symbol table, using its
Material shape where one exists. A missing symbol or one with no portable
counterpart leaves the icon to the launcher, for static, dynamic and pinned
shortcuts alike.

## Windows (the NucBox, signed-in console session)

Build Shelf with `bun host/windows/build.mjs shelf`.

13. **The jump list.** Run Shelf once, then right-click its taskbar
    button: Tasks lists Add Book, then Continue *title* once a book is in
    progress. Close Shelf, choose Add Book from the jump list: Shelf opens
    on the add sheet. Choose Continue *title*: Shelf opens on the book.
    `cargo test -p exact-windows jump_list` reads committed tasks back
    from the shell's `CustomDestinations` files.

    2026-12-14, Windows 11 Pro 26300, Shelf built with `bun
    host/windows/build.mjs shelf`, not driven by the agent: after launch
    Shelf's `.customDestinations-ms` held Add Book (`"/add"`) and Continue
    Piranesi (`"/book/seed-2"`), and `%LOCALAPPDATA%\exact\com.exact.shelf\jump-list.json`
    kept the app's item. `Shelf.exe "/add"` opened on New Book and
    `Shelf.exe "/book/seed-2"` on Piranesi (read through UI Automation). The
    taskbar's right-click menu itself was not looked at.
14. **A second launch.** With Shelf open, choose Add Book again: today a
    second window opens; the hand-off to the running one is LLP
    1133.025's.

## Linux desktop

Build: `bun scripts/build-linux.mjs shelf`; it writes
`com.exact.shelf.desktop` beside the binary.

15. **The desktop entry.** Copy it to `~/.local/share/applications/`.
    Right-click Shelf in the dock or the app grid (GNOME, KDE): Add Book
    is an action; choose it: Shelf opens on the add sheet.

## Chrome

16. **The installed app's menu.** Install Shelf from Chrome (the address
    bar's install button) on a desktop or Android: right-click (or long
    press) its icon: Add Book opens the add sheet in the app's window.
17. **WebMCP.** In a Chrome with `document.modelContext` (its testing
    flag), open Shelf: an agent in the browser lists Log Pages and Add to
    Shelf, and Log Pages run from it shows the page.
