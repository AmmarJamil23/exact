// Cross-route `sharedElement` flights on mounted stacks on the JS target (LLP 1013.004 D1):
// pushing or popping a route on a mounted stack (`for e in stack(nav)`) pairs each name held
// once by the leaving route and once by the arriving route, with or without an authored
// `-exact-layout-transition` or route parts, alongside declared route parts, while cuts
// (`animation="none"`), sheets, zoom (`navigationSource`), duplicates, and reduced motion fly nothing.
import { expect, beforeAll, afterAll } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve, sep } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { webCompiler } from './module.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const engineTest = await engineTests(['chromium']);

const SOURCE = `routes nav
  home "/"
  detail "/detail"
  reveal "/reveal"
  cut "/cut"
  sheet "/sheet"
  zoom "/zoom"
  rootdup "/rootdup"
  plain "/plain"

keyframes enter
  from opacity=0
keyframes leave
  to opacity=0

style Reveal
  ::view-transition-new
    animation="enter 400ms linear both"
  ::view-transition-old
    animation="leave 400ms linear both"

style Cuts
  ::view-transition-new
    animation="none"
  ::view-transition-old
    animation="none"

component App
  state tick = 0
  state picked = "a"
  state extTab = "t1"
  action go(to: string)
    nav = push(nav, to)
  action pickAndGo
    picked = "b"
    nav = push(nav, path("detail"))
  action pickExtTabAndGo
    extTab = "t2"
    nav = push(nav, path("detail"))
  action back
    nav = back(nav)
  action bump
    tick = tick + 1

  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" position="relative" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` testId="route-home" position="absolute" inset=0 background-color="white" padding=16 gap=8
            box id="zoom-src" sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=80 height=60 background-color="#2266aa" testId="home-cover"
            text "Badge" sharedElement="plain" testId="home-plain"
            box sharedElement="dup" width=20 height=20 background-color="#aa2222" testId="home-dup-1"
            box sharedElement="dup" width=20 height=20 background-color="#aa2222" testId="home-dup-2"
            column role="listbox" aria-label="Items"
              button role="option" aria-selected=(picked == "b") press=pickAndGo testId="pick-and-go"
                text "Pick and Detail"
            row role="tablist" aria-label="In-route tabs"
              button role="tab" aria-controls="ext-panel" aria-selected=(extTab == "t2") press=pickExtTabAndGo testId="ext-tab-and-go"
                text "Inner Tab + Detail"
            box id="ext-panel" role="tabpanel"
            button press=go(path("detail")) testId="go-detail"
              text "Detail"
            button press=go(path("reveal")) testId="go-reveal"
              text "Reveal"
            button press=go(path("cut")) testId="go-cut"
              text "Cut"
            button press=go(path("sheet")) testId="go-sheet"
              text "Sheet"
            button press=go(path("zoom")) testId="go-zoom"
              text "Zoom"
            button press=go(path("rootdup")) testId="go-rootdup"
              text "RootDup"
            button press=go(path("plain")) testId="go-plain"
              text "Plain"
        else if e.name == "detail"
          column navigationKey=\`\${e.id}\` testId="route-detail" position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="back-detail"
              text "Back"
            button press=bump testId="bump-detail"
              text \`Tick \${tick}\`
            box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=240 height=160 background-color="#2266aa" testId="detail-cover"
            text "Badge" sharedElement="plain" testId="detail-plain"
            box sharedElement="dup" width=40 height=40 background-color="#aa2222" testId="detail-dup"
        else if e.name == "reveal"
          column navigationKey=\`\${e.id}\` class=Reveal testId="route-reveal" position="absolute" inset=0 background-color="#eef2f6" padding=16 gap=8
            button id="back" press=back testId="back-reveal"
              text "Back"
            box sharedElement="cover" -exact-layout-transition="400ms 0ms linear" width=240 height=160 background-color="#2266aa" testId="reveal-cover"
        else if e.name == "cut"
          column navigationKey=\`\${e.id}\` class=Cuts testId="route-cut" position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="back-cut"
              text "Back"
            box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=240 height=160 background-color="#2266aa" testId="cut-cover"
        else if e.name == "sheet"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" testId="route-sheet" background-color="white" padding=16 gap=8
            button id="back" press=back testId="back-sheet"
              text "Close"
            box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=200 height=120 background-color="#2266aa" testId="sheet-cover"
        else if e.name == "zoom"
          column navigationKey=\`\${e.id}\` navigationSource="zoom-src" testId="route-zoom" position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="back-zoom"
              text "Back"
            box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=240 height=160 background-color="#2266aa" testId="zoom-cover"
        else if e.name == "rootdup"
          column navigationKey=\`\${e.id}\` class=Reveal sharedElement="dup" testId="route-rootdup" position="absolute" inset=0 background-color="#eef2f6" padding=16 gap=8
            button id="back" press=back testId="back-rootdup"
              text "Back"
            text "Route root with duplicate sharedElement"
        else
          column navigationKey=\`\${e.id}\` testId="route-plain" position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="back-plain"
              text "Back"
            text "No shared elements here"
`;

// Minimal standalone app with ONLY bare `sharedElement` (no `-exact-layout-transition`,
// no `::view-transition-*`, no `startViewTransition()`), plus a cross-route portal mover.
const BARE_SOURCE = `routes nav
  home "/"
  detail "/detail"

component App
  action go
    nav = push(nav, path("detail"))
  action back
    nav = back(nav)

  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" position="relative" width="100%" height="100%"
      box portal=(top(nav).name == "home" ? "home-slot" : "detail-slot") sharedElement="live-player" width=120 height=80 background-color="#118855" testId="live-player"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` testId="bare-home" position="absolute" inset=0 background-color="white" padding=16 gap=8
            box sharedElement="cover" width=80 height=60 background-color="#2266aa" testId="bare-home-cover"
            box id="home-slot" width=120 height=80
            button press=go testId="bare-go"
              text "Go"
        else
          column navigationKey=\`\${e.id}\` testId="bare-detail" position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="bare-back"
              text "Back"
            box sharedElement="cover" width=240 height=160 background-color="#2266aa" testId="bare-detail-cover"
            box id="detail-slot" width=240 height=160
`;

// Top-gated stack (`if e.id == top(nav).id`): sheet and zoom block in-commit handoffs,
// while explicit curved in-commit flights across a `Cuts` route (`apps/shared-elements` Flight pattern) still fly.
const GATED_SOURCE = `routes nav
  home "/"
  cut "/cut"
  sheet "/sheet"
  zoom "/zoom"

style Cuts
  ::view-transition-new
    animation="none"
  ::view-transition-old
    animation="none"

component App
  action go(to: string)
    nav = push(nav, to)
  action swap(to: string)
    nav = replace(nav, to)
  action back
    nav = back(nav)

  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" position="relative" width="100%" height="100%"
      if top(nav).name == "home"
        box sharedElement="chrome" -exact-layout-transition="300ms 0ms linear" width=40 height=24 background-color="#4466aa" testId="gated-chrome"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 background-color="white" padding=16 gap=8
            if e.id == top(nav).id
              box id="gated-src" sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=80 height=60 background-color="#2266aa" testId="gated-home-cover"
              button press=go(path("cut")) testId="gated-cut"
                text "Cut"
              button press=go(path("sheet")) testId="gated-sheet"
                text "Sheet"
              button press=go(path("zoom")) testId="gated-zoom"
                text "Zoom"
              button press=swap(path("sheet")) testId="gated-replace-sheet"
                text "Replace Sheet"
              button press=swap(path("zoom")) testId="gated-replace-zoom"
                text "Replace Zoom"
        else if e.name == "cut"
          column navigationKey=\`\${e.id}\` class=Cuts position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="gated-back-cut"
              text "Back"
            if e.id == top(nav).id
              box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=240 height=160 background-color="#2266aa" testId="gated-cut-cover"
        else if e.name == "sheet"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" background-color="white" padding=16 gap=8
            button id="back" press=back testId="gated-back-sheet"
              text "Close"
            box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=200 height=120 background-color="#2266aa"
            box sharedElement="chrome" -exact-layout-transition="300ms 0ms linear" width=80 height=40 background-color="#4466aa"
        else
          column navigationKey=\`\${e.id}\` navigationSource="gated-src" position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="gated-back-zoom"
              text "Back"
            box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=240 height=160 background-color="#2266aa"
`;

// Edge-case fixture (pre-mounted static routes + two tablists under `main`):
// - Back adding a duplicate `sharedElement` keeps the captured pre-pop destination even with a visibility transition
// - Second non-navigation tablist sibling under `main` does not suppress push in first tablist
// - Switching between navigation-owned tabs does not fly in-commit curved handoffs
// - Mounted destination switching `display:none -> flex` or `navigationPresentation: modal -> push` during push
// - `visibility:visible` child inside an ordinary `visibility:hidden` wrapper flies cleanly
// - CSS-class `visibility:hidden` duplicate on covered pop destination
const EDGE_SOURCE = `routes nav
  home "/"
  detail "/detail"
  dyn "/dyn"

component App
  state addDup = false
  state revealMounted = false
  state revealHomePop = false
  state secondTab = false
  state navTab = "a"
  state dynModal = true

  action goDetail
    nav = push(nav, path("detail"))
  action goDetailFade
    nav = push(nav, path("detail"))
    startViewTransition()
  action goDetailWithSecondTablist
    secondTab = true
    nav = push(nav, path("detail"))
  action goDetailRevealing
    revealMounted = true
    nav = push(nav, path("detail"))
  action goDynAsPush
    dynModal = false
    nav = push(nav, path("dyn"))
  action pickNavTabB
    navTab = "b"
  action pickNavTabA
    navTab = "a"
  action backAddingDup
    addDup = true
    revealHomePop = true
    nav = back(nav)
  action back
    nav = back(nav)

  view
    main navigationKey=(navTab == "b" ? "other" : top(nav).name) navigationBack="back" position="relative" width="100%" height="100%" display="flex" flex-direction="column"
      row role="tablist" aria-label="Primary"
        button role="tab" aria-controls="primary-panel" aria-selected=(navTab == "a") press=pickNavTabA testId="edge-tab-a"
          text "Primary"
        button role="tab" aria-controls="other-nav-panel" aria-selected=(navTab == "b") press=pickNavTabB testId="edge-tab-b"
          text "Other Tab"
      column id="primary-panel" role="tabpanel" position="relative" flex=1
        column navigationKey="home" testId="edge-home" position="absolute" inset=0 background-color="white" padding=8 gap=4
          if navTab == "a"
            box sharedElement="tabbox" -exact-layout-transition="500ms 0ms linear" width=60 height=20 flex-shrink=0 background-color="#aa2288" testId="edge-tabbox-a"
          box sharedElement="visdup" width=60 height=20 flex-shrink=0 background-color="#228866" testId="edge-home-vis"
          box sharedElement="visdup" visibility="hidden" width=60 height=20 flex-shrink=0 background-color="#228866" testId="edge-home-css-hidden"
          box sharedElement="opdup" width=60 height=20 flex-shrink=0 background-color="#228866" testId="edge-home-op-vis"
          box sharedElement="opdup" opacity=0 width=60 height=20 flex-shrink=0 background-color="#228866" testId="edge-home-op-zero"
          box sharedElement="emptydup" width=60 height=20 flex-shrink=0 background-color="#228866" testId="edge-home-empty-vis"
          box sharedElement="emptydup" width=0 height=0 flex-shrink=0 background-color="#228866" testId="edge-home-empty-zero"
          column visibility="hidden" flex-shrink=0
            box sharedElement="vischild" visibility="visible" width=60 height=20 flex-shrink=0 background-color="#2266aa" testId="edge-home-vischild"
          box sharedElement="cover" transition="visibility 600ms linear" width=60 height=20 flex-shrink=0 background-color="#6644aa" testId="edge-home-orig"
          if addDup
            box sharedElement="cover" width=60 height=20 flex-shrink=0 background-color="#aa6644" testId="edge-home-dup"
          box sharedElement="late" width=60 height=20 flex-shrink=0 background-color="#226688" testId="edge-home-late"
          box sharedElement="popreveal" display=(revealHomePop ? "flex" : "none") width=60 height=20 flex-shrink=0 background-color="#226688" testId="edge-home-popreveal"
          if top(nav).name == "home"
            box sharedElement="baregated" width=60 height=20 flex-shrink=0 background-color="#448866" testId="edge-home-baregated"
          row gap=4 flex-wrap="wrap"
            button press=goDetail testId="edge-go-detail"
              text "Detail"
            button press=goDetailFade testId="edge-go-fade"
              text "Detail Fade"
            button press=goDetailWithSecondTablist testId="edge-go-inner-tab"
              text "Detail + Second Tablist"
            button press=goDetailRevealing testId="edge-go-reveal-late"
              text "Detail + Reveal Late"
        column navigationKey="detail" testId="edge-detail" position="absolute" inset=0 background-color="white" padding=8 gap=4
          row gap=4
            button id="back" press=back testId="edge-back-detail"
              text "Back"
            button press=backAddingDup testId="edge-back-dup"
              text "Back + Dup"
            button press=goDynAsPush testId="edge-go-dyn-push"
              text "Dyn as Push"
          box sharedElement="visdup" width=180 height=32 flex-shrink=0 background-color="#228866" testId="edge-detail-vis"
          box sharedElement="opdup" width=180 height=32 flex-shrink=0 background-color="#228866" testId="edge-detail-op"
          box sharedElement="emptydup" width=180 height=32 flex-shrink=0 background-color="#228866" testId="edge-detail-empty"
          box sharedElement="vischild" width=180 height=32 flex-shrink=0 background-color="#2266aa" testId="edge-detail-vischild"
          box sharedElement="cover" width=180 height=32 flex-shrink=0 background-color="#6644aa" testId="edge-detail-cover"
          box sharedElement="late" display=(revealMounted ? "flex" : "none") width=180 height=32 flex-shrink=0 background-color="#226688" testId="edge-detail-late"
          box sharedElement="popreveal" width=180 height=32 flex-shrink=0 background-color="#226688" testId="edge-detail-popreveal"
          box sharedElement="baregated" width=180 height=32 flex-shrink=0 background-color="#448866" testId="edge-detail-baregated"
        column navigationKey="dyn" navigationPresentation=(dynModal ? "modal" : "push") testId="edge-dyn" position="absolute" inset=0 background-color="white" padding=16 gap=8
          button id="back" press=back testId="edge-back-dyn"
            text "Back"
          box sharedElement="cover" width=180 height=100 background-color="#6644aa" testId="edge-dyn-cover"
      column id="other-nav-panel" role="tabpanel" position="relative" flex=1
        column navigationKey="other" position="absolute" inset=0 background-color="white" padding=16 gap=8
          if navTab == "b"
            box sharedElement="tabbox" -exact-layout-transition="500ms 0ms linear" width=180 height=80 background-color="#aa2288" testId="edge-tabbox-b"
      row role="tablist" aria-label="Secondary"
        button role="tab" aria-controls="secondary-panel" aria-selected=secondTab
          text "Secondary"
      column id="secondary-panel" role="tabpanel"
        text "Secondary content"
`;

// Edge-case fixture (static fallback + insertion-only `for e in stack(nav)` + nested `flightHidden` mid-flight Back).
const EDGE_STACK_SOURCE = `routes nav
  home "/"
  reveal "/reveal"
  item "/item/:id"

keyframes enter
  from opacity=0
  to opacity=1

keyframes leave
  from opacity=1
  to opacity=0

style SlowReveal
  ::view-transition-new
    animation="enter 1400ms linear both"
  ::view-transition-old
    animation="leave 300ms linear both"

component App
  state hideOuter = false
  state dimItem = false
  action goReveal
    nav = push(nav, path("reveal"))
  action hideHomeOuter
    hideOuter = true
  action goItem1
    nav = push(nav, "/item/1")
  action dimItem1
    dimItem = true
  action goItem2
    nav = push(nav, "/item/2")
  action back
    nav = back(nav)

  view
    main navigationKey=top(nav).name navigationBack="back" position="relative" width="100%" height="100%" display="flex" flex-direction="column"
      column navigationKey="home" testId="edge-home" position="absolute" inset=0 background-color="white" padding=16 gap=8
        column sharedElement="outer" visibility=(hideOuter ? "hidden" : "visible") transition="all 4s linear" -exact-layout-transition="1400ms 0ms linear" width=120 height=90 background-color="#2266aa" testId="edge-home-outer"
          column padding=4
            box sharedElement="inner" visibility="visible" -exact-layout-transition="1400ms 0ms linear" width=40 height=30 background-color="#aa4422" testId="edge-home-inner"
        box sharedElement="visdup" width=60 height=40 background-color="#228866" testId="edge-home-vis"
        button press=goReveal testId="edge-go-reveal"
          text "Reveal"
        button press=goItem1 testId="edge-go-item-1"
          text "Item 1"
      for e in stack(nav) key=e.id
        if e.name == "reveal"
          column navigationKey=e.name class=SlowReveal testId="edge-reveal" position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="edge-back-reveal"
              text "Back"
            button press=hideHomeOuter testId="edge-hide-outer"
              text "Hide Outer"
            column sharedElement="outer" -exact-layout-transition="1400ms 0ms linear" width=240 height=160 background-color="#2266aa" testId="edge-reveal-outer"
              column padding=8
                box sharedElement="inner" -exact-layout-transition="1400ms 0ms linear" width=80 height=60 background-color="#aa4422" testId="edge-reveal-inner"
        else if e.url == "/item/1"
          column navigationKey="item" testId="edge-item-static" position="absolute" inset=0 background-color="white" padding=16 gap=8 opacity=(dimItem ? 0.4 : 1) transition="all 10s linear"
            button id="back" press=back testId="edge-back-item-1"
              text "Back"
            button press=dimItem1 testId="edge-dim-item-1"
              text "Dim"
            button press=goItem2 testId="edge-go-item-2"
              text "Item 2"
            box sharedElement="visdup" width=120 height=80 background-color="#228866" testId="edge-item-1-vis"
        else if e.url == "/item/2"
          column navigationKey=e.name testId="edge-item-2" position="absolute" inset=0 background-color="white" padding=16 gap=8
            button id="back" press=back testId="edge-back-item-2"
              text "Back"
            box sharedElement="visdup" width=200 height=120 background-color="#228866" testId="edge-item-2-vis"
`;

// Pre-mounted `<list>` stack (`data-exact-list-item` wrappers).
const LIST_SOURCE = `component App
  state listOpen = false
  action goList
    listOpen = true
  action backList
    listOpen = false

  view
    list appearance="none" navigationKey=(listOpen ? "detail" : "home") navigationBack="list-back" position="relative" width="100%" height="100%"
      column navigationKey="home" testId="list-home" position="absolute" inset=0 background-color="white" padding=16 gap=8
        box sharedElement="lcover" -exact-layout-transition="300ms 0ms linear" width=80 height=60 background-color="#2266aa" testId="list-home-cover"
        button press=goList testId="list-go"
          text "List Go"
      column navigationKey="detail" testId="list-detail" position="absolute" inset=0 background-color="white" padding=16 gap=8
        button id="list-back" press=backList testId="list-back"
          text "List Back"
        box sharedElement="lcover" -exact-layout-transition="300ms 0ms linear" width=200 height=120 background-color="#2266aa" testId="list-detail-cover"
`;

// Fixed root `navigationKey="top"` with reactive sibling keys.
const REACTIVE_KEY_SOURCE = `component App
  state rkOpen = false
  action goRk
    rkOpen = true
  action backRk
    rkOpen = false

  view
    main navigationKey="top" navigationBack="rk-back" position="relative" width="100%" height="100%"
      column navigationKey=(rkOpen ? "home" : "top") testId="rk-home" position="absolute" inset=0 background-color="white" padding=16 gap=8
        box sharedElement="rcover" -exact-layout-transition="300ms 0ms linear" width=80 height=60 background-color="#228855" testId="rk-home-cover"
        button press=goRk testId="rk-go"
          text "RK Go"
      column navigationKey=(rkOpen ? "top" : "detail") testId="rk-detail" position="absolute" inset=0 background-color="white" padding=16 gap=8
        button id="rk-back" press=backRk testId="rk-back"
          text "RK Back"
        box sharedElement="rcover" -exact-layout-transition="300ms 0ms linear" width=200 height=120 background-color="#228855" testId="rk-detail-cover"
`;

// Router-only app (no `[navigationBack]` root): browser-animated Back must drain an older pending in-page flight first.
const ROUTER_ONLY_SOURCE = `routes nav
  home "/"
  detail "/detail"

component App
  state moved = false
  action goDetail
    nav = push(nav, path("detail"))
  action triggerFlight
    moved = true
    scrollIntoView("older-target")

  view
    column width="100%" height="100%" padding=16 gap=8
      button press=goDetail testId="ro-go-detail"
        text "Go Detail"
      button press=triggerFlight testId="ro-flight"
        text "Flight"
      if !moved
        box sharedElement="pill" -exact-layout-transition="300ms 0ms linear" width=60 height=30 background-color="#2266aa" testId="ro-pill-a"
      else
        box sharedElement="pill" -exact-layout-transition="300ms 0ms linear" width=180 height=60 background-color="#2266aa" testId="ro-pill-b"
      box id="older-target" testId="older-target" width=20 height=20
      text top(nav).name testId="ro-route-name"
`;

// Static-keyed pre-mounted routes (`navigationKey=top(nav).name` with static "home"/"detail" keys).
const STATIC_SOURCE = `routes nav
  home "/"
  detail "/detail"

component App
  action go
    nav = push(nav, path("detail"))
  action back
    nav = back(nav)

  view
    main navigationKey=top(nav).name navigationBack="back" position="relative" width="100%" height="100%" display="flex" flex-direction="column"
      column navigationKey="home" testId="static-home" position="absolute" inset=0 background-color="white" padding=16 gap=8
        box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=80 height=60 background-color="#2266aa" testId="static-home-cover"
        button press=go testId="static-go"
          text "Go"
      column navigationKey="detail" testId="static-detail" position="absolute" inset=0 background-color="white" padding=16 gap=8
        button id="back" press=back testId="static-back"
          text "Back"
        box sharedElement="cover" -exact-layout-transition="300ms 0ms linear" width=240 height=160 background-color="#2266aa" testId="static-detail-cover"
`;

function serveDist(dist) {
  const base = resolve(dist);
  return Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(req) {
      const pathname = new URL(req.url).pathname;
      const rel = pathname === '/' || !pathname.includes('.') ? 'index.html' : pathname.slice(1);
      const target = resolve(base, rel);
      if (target !== base && !target.startsWith(base + sep)) return new Response('forbidden', { status: 403 });
      const file = Bun.file(target);
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    },
  });
}

async function buildFixture(name, source) {
  const root = resolve(import.meta.dir, '../..');
  const dir = mkdtempSync(resolve(root, `target/${name}-test-`));
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name, app: { id: `test.${name}`, name }, host: { web: {} } }));
  writeFileSync(resolve(dir, 'app.contract'), source);
  const dist = resolve(dir, 'dist');
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', name, '--out', dist, '--render', 'none'], {
    cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
  return { dir, server: serveDist(dist) };
}

let mainFx, bareFx, gatedFx, staticFx, edgeFx, edgeStackFx, listFx, rkFx, routerOnlyFx;
beforeAll(async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  [mainFx, bareFx, gatedFx, staticFx, edgeFx, edgeStackFx, listFx, rkFx, routerOnlyFx] = await Promise.all([
    buildFixture('route-shared', SOURCE),
    buildFixture('route-shared-bare', BARE_SOURCE),
    buildFixture('route-shared-gated', GATED_SOURCE),
    buildFixture('route-shared-static', STATIC_SOURCE),
    buildFixture('route-shared-edge', EDGE_SOURCE),
    buildFixture('route-shared-edge-stack', EDGE_STACK_SOURCE),
    buildFixture('route-shared-list', LIST_SOURCE),
    buildFixture('route-shared-rk', REACTIVE_KEY_SOURCE),
    buildFixture('route-shared-router-only', ROUTER_ONLY_SOURCE),
  ]);
}, 120_000);
afterAll(() => {
  for (const fx of [mainFx, bareFx, gatedFx, staticFx, edgeFx, edgeStackFx, listFx, rkFx, routerOnlyFx]) {
    fx?.server?.stop(true);
    if (fx?.dir) rmSync(fx.dir, { recursive: true, force: true });
  }
});

const HOOK = () => {
  window.__vt = [];
  window.__uaBack = false;
  addEventListener('popstate', e => {
    if (!window.__uaBack || e.hasUAVisualTransition) return;
    window.__uaBack = false;
    e.stopImmediatePropagation();
    dispatchEvent(new PopStateEvent('popstate', { state: e.state, hasUAVisualTransition: true }));
  }, true);
  const named = () => [...document.querySelectorAll('[data-shared-element]')]
    .filter(e => e.style.viewTransitionName)
    .map(e => e.dataset.testid)
    .sort();
  const start = Document.prototype.startViewTransition;
  Document.prototype.startViewTransition = function (update) {
    const entry = {
      before: named(),
      after: null,
      leaverHiddenDuring: false,
      outerHiddenDuring: false,
      outerCssAnimsDuring: [],
      beforeProbeAnims: null,
      beforeProbeOpacity: null,
      beforeProbeOpacityState: null,
      beforeProbeVis: null,
      skipped: false,
      ready: false,
      finished: false,
      groups: [],
      parts: [],
      groupZ: [],
    };
    const probeTarget = document.querySelector('[data-testid="edge-item-static"]');
    if (probeTarget) {
      entry.beforeProbeVis = getComputedStyle(probeTarget).visibility;
      entry.beforeProbeOpacity = Number(getComputedStyle(probeTarget).opacity);
      const probeAnims = document.getAnimations()
        .filter(a => a instanceof CSSTransition && a.effect?.target === probeTarget);
      entry.beforeProbeAnims = probeAnims.map(a => a.transitionProperty);
      entry.beforeProbeOpacityState = probeAnims.find(a => a.transitionProperty === 'opacity')?.playState ?? null;
    }
    window.__vt.push(entry);
    const t = start.call(this, () => {
      const r = update();
      entry.after = named();
      const homeCover = document.querySelector('[data-testid="home-cover"]');
      entry.leaverHiddenDuring = !!(homeCover?.hasAttribute('data-exact-flight-hidden')
        && getComputedStyle(homeCover).maskImage.includes('linear-gradient'));
      const homeOuter = document.querySelector('[data-testid="edge-home-outer"]');
      if (homeOuter) {
        entry.outerHiddenDuring = homeOuter.hasAttribute('data-exact-flight-hidden')
          && getComputedStyle(homeOuter).maskImage.includes('linear-gradient');
        entry.outerCssAnimsDuring = document.getAnimations()
          .filter(a => a instanceof CSSTransition && a.effect?.target === homeOuter)
          .map(a => a.transitionProperty);
      }
      return r;
    });
    const origSkip = t.skipTransition.bind(t);
    t.skipTransition = () => { entry.skipped = true; return origSkip(); };
    t.ready.then(() => {
      entry.ready = true;
      const anims = document.getAnimations().filter(a => String(a.effect?.pseudoElement ?? '').startsWith('::view-transition'));
      entry.groups = anims
        .filter(a => a.effect.pseudoElement.startsWith('::view-transition-group'))
        .map(a => ({ pseudo: a.effect.pseudoElement, duration: a.effect.getTiming().duration }));
      entry.parts = anims
        .filter(a => a.effect.pseudoElement.startsWith('::view-transition-new') || a.effect.pseudoElement.startsWith('::view-transition-old'))
        .filter(a => a.animationName === 'enter' || a.animationName === 'leave')
        .map(a => `${a.effect.pseudoElement.replace(/\(.*\)/, '')} ${a.animationName}`)
        .sort();
      const sheet = [...document.head.querySelectorAll('style')].map(s => s.textContent).join('');
      entry.groupZ = [...sheet.matchAll(/::view-transition-group\([^)]+\)\{z-index:(\d+)\}/g)].map(m => Number(m[1]));
    }, () => {});
    t.finished.then(() => { entry.finished = true; }, () => { entry.finished = true; });
    return t;
  };
};

async function openPage(fx, { reducedMotion = 'no-preference' } = {}) {
  const browser = await suiteBrowser('chromium');
  const context = await browser.newContext({ viewport: { width: 390, height: 700 }, reducedMotion });
  const p = await context.newPage(), errors = [];
  p.on('pageerror', e => errors.push(e.message));
  await p.addInitScript(HOOK);
  await p.goto(fx.server.url.href);
  await p.waitForFunction(() => typeof globalThis.exact?.afterCommit === 'function');
  const reset = () => p.evaluate(() => { window.__vt.length = 0; });
  const log = () => p.evaluate(() => window.__vt.slice());
  const waitSettled = () => p.waitForFunction(() => window.__vt.every(e => e.finished) && !document.getAnimations().some(a => a.playState === 'running'));
  const waitDone = (count = 1) => p.waitForFunction(n => window.__vt.length >= n && window.__vt.every(e => e.finished), count);
  return { p, errors, reset, log, waitDone, waitSettled, close: () => context.close() };
}

engineTest.chromium('mounted-stack push and pop pair unique sharedElements with and without -exact-layout-transition and skip duplicates', async () => {
  const { p, errors, reset, log, waitDone, close } = await openPage(mainFx);
  try {
    await reset();
    await p.click('[data-testid="go-detail"]');
    await waitDone(1);
    const pushLog = await log();
    expect(pushLog.length).toBe(1);
    expect(pushLog[0].skipped).toBe(false);
    expect(pushLog[0].ready).toBe(true);
    expect(pushLog[0].before).toEqual(['home-cover', 'home-plain']);
    expect(pushLog[0].after).toEqual(['detail-cover', 'detail-plain']);
    expect(pushLog[0].groups.map(g => g.duration).sort((a, b) => a - b)).toEqual([300, 320]);

    // An unrelated state update on the mounted stack does not start a transition.
    await reset();
    await p.click('[data-testid="bump-detail"]');
    await p.waitForFunction(() => document.querySelector('[data-testid="bump-detail"]')?.textContent === 'Tick 1');
    expect((await log()).length).toBe(0);

    // Popping back flies both pairs back into the already-mounted home route.
    await reset();
    await p.click('[data-testid="back-detail"]');
    await waitDone(1);
    const popLog = await log();
    expect(popLog.length).toBe(1);
    expect(popLog[0].skipped).toBe(false);
    expect(popLog[0].ready).toBe(true);
    expect(popLog[0].before).toContain('detail-cover');
    expect(popLog[0].before).toContain('detail-plain');
    expect(popLog[0].after).toEqual(['home-cover', 'home-plain']);
    expect(popLog[0].groups.map(g => g.duration).sort((a, b) => a - b)).toEqual([300, 320]);

    // Selecting a listbox option (`aria-selected="true"`) alongside push must not suppress the flight.
    await reset();
    await p.click('[data-testid="pick-and-go"]');
    await waitDone(1);
    const optionLog = await log();
    expect(optionLog.length).toBe(1);
    expect(optionLog[0].skipped).toBe(false);
    expect(optionLog[0].after).toEqual(['detail-cover', 'detail-plain']);

    // Selecting a standalone `role="tab"` outside `[navigationKey]` alongside push must not suppress the flight,
    // and completing the flight clears the injected `:root{view-transition-name:none}` rule.
    await p.click('[data-testid="back-detail"]');
    await waitDone(2);
    await reset();
    await p.click('[data-testid="ext-tab-and-go"]');
    await waitDone(1);
    const extTabLog = await log();
    expect(extTabLog.length).toBe(1);
    expect(extTabLog[0].skipped).toBe(false);
    expect(extTabLog[0].after).toEqual(['detail-cover', 'detail-plain']);
    expect(await p.evaluate(() => [...document.head.querySelectorAll('style')].some(s => s.textContent.includes('view-transition-name:none')))).toBe(false);
    expect(errors).toEqual([]);
  } finally {
    await close();
  }
}, 60_000);

engineTest.chromium('standalone bare sharedElement app loads shared.js at boot and flies cover and portal across push and pop', async () => {
  const { p, errors, reset, log, waitDone, close } = await openPage(bareFx);
  try {
    await reset();
    await p.click('[data-testid="bare-go"]');
    await waitDone(1);
    const pushLog = await log();
    expect(pushLog.length).toBe(1);
    expect(pushLog[0].skipped).toBe(false);
    expect(pushLog[0].before).toEqual(['bare-home-cover', 'live-player']);
    expect(pushLog[0].after).toEqual(['bare-detail-cover', 'live-player']);
    expect(pushLog[0].groups.map(g => g.duration)).toEqual([320, 320]);

    await reset();
    await p.click('[data-testid="bare-back"]');
    await waitDone(1);
    const popLog = await log();
    expect(popLog.length).toBe(1);
    expect(popLog[0].skipped).toBe(false);
    expect(popLog[0].before).toEqual(['bare-detail-cover', 'live-player']);
    expect(popLog[0].after).toEqual(['bare-home-cover', 'live-player']);
    expect(errors).toEqual([]);
  } finally {
    await close();
  }
}, 60_000);

engineTest.chromium('hybrid route part plays alongside cross-route sharedElement, hides leaver in held beneath route, and handles mid-flight Back', async () => {
  const { p, errors, reset, log, waitDone, close } = await openPage(mainFx);
  try {
    await reset();
    await p.click('[data-testid="go-reveal"]');
    await waitDone(1);
    const pushLog = await log();
    expect(pushLog.length).toBe(1);
    expect(pushLog[0].skipped).toBe(false);
    expect(pushLog[0].before).toContain('home-cover');
    expect(pushLog[0].after).toEqual(['reveal-cover']);
    expect(pushLog[0].leaverHiddenDuring).toBe(true);
    expect(pushLog[0].parts).toEqual(['::view-transition-new enter']);
    expect(pushLog[0].groups.some(g => g.duration === 400)).toBe(true);
    expect(pushLog[0].groupZ).toContain(1);
    expect(await p.evaluate(() => document.querySelector('[data-testid="home-cover"]').hasAttribute('data-exact-flight-hidden'))).toBe(false);

    await reset();
    await p.click('[data-testid="back-reveal"]');
    await waitDone(1);
    const popLog = await log();
    expect(popLog.length).toBe(1);
    expect(popLog[0].skipped).toBe(false);
    expect(popLog[0].before).toEqual(['reveal-cover']);
    expect(popLog[0].after).toEqual(['home-cover']);
    expect(popLog[0].parts).toEqual(['::view-transition-old leave']);
    expect(popLog[0].groups.some(g => g.duration === 300)).toBe(true);

    // Mid-flight Back while Reveal entrance is still running must fly back cleanly and restore home visibility.
    await reset();
    await p.click('[data-testid="go-reveal"]');
    await p.waitForFunction(() => window.__vt.length === 1 && window.__vt[0].ready);
    await p.evaluate(() => document.querySelector('[data-testid="back-reveal"]').click());
    await waitDone(2);
    const interruptLog = await log();
    expect(interruptLog[0].skipped).toBe(true);
    expect(interruptLog[1].skipped).toBe(false);
    expect(interruptLog[1].after).toEqual(['home-cover']);
    expect(interruptLog[1].groups.some(g => g.duration === 300)).toBe(true);
    expect(await p.evaluate(() => document.querySelector('[data-testid="home-cover"]').style.visibility)).toBe('');

    // Browser-animated traversal (`hasUAVisualTransition: true`) mid-flight cuts the active transition.
    await reset();
    await p.click('[data-testid="go-detail"]');
    await p.waitForFunction(() => window.__vt.length === 1 && window.__vt[0].ready);
    await p.evaluate(() => {
      window.__uaBack = true;
      history.back();
    });
    await p.waitForFunction(() => !document.querySelector('[data-testid="route-detail"]'));
    await waitDone(1);
    const uaLog = await log();
    expect(uaLog.length).toBe(1);
    expect(uaLog[0].skipped).toBe(true);

    // Popping a route root that carries an unpaired `sharedElement` (duplicate on home) still plays its declared exit.
    await reset();
    await p.click('[data-testid="go-rootdup"]');
    await waitDone(1);
    await reset();
    await p.click('[data-testid="back-rootdup"]');
    await waitDone(1);
    const rootDupPop = await log();
    expect(rootDupPop.length).toBe(1);
    expect(rootDupPop[0].skipped).toBe(false);
    expect(rootDupPop[0].parts).toEqual(['::view-transition-old leave']);
    expect(errors).toEqual([]);
  } finally {
    await close();
  }
}, 60_000);

engineTest.chromium('static-keyed pre-mounted routes fly shared elements on both push and pop', async () => {
  const { p, errors, reset, log, waitDone, close } = await openPage(staticFx);
  try {
    await reset();
    await p.click('[data-testid="static-go"]');
    await waitDone(1);
    const pushLog = await log();
    expect(pushLog.length).toBe(1);
    expect(pushLog[0].skipped).toBe(false);
    expect(pushLog[0].before).toEqual(['static-home-cover']);
    expect(pushLog[0].after).toEqual(['static-detail-cover']);

    await reset();
    await p.click('[data-testid="static-back"]');
    await waitDone(1);
    const popLog = await log();
    expect(popLog.length).toBe(1);
    expect(popLog[0].skipped).toBe(false);
    expect(popLog[0].before).toEqual(['static-detail-cover']);
    expect(popLog[0].after).toEqual(['static-home-cover']);
    expect(errors).toEqual([]);
  } finally {
    await close();
  }
}, 60_000);

engineTest.chromium('cuts, sheets, zoom routes, non-matching routes, top-gated exclusions, and reduced motion fly no cross-route shared elements', async () => {
  const { p, errors, reset, log, waitSettled, close } = await openPage(mainFx);
  try {
    for (const [go, back] of [['go-cut', 'back-cut'], ['go-sheet', 'back-sheet'], ['go-zoom', 'back-zoom'], ['go-plain', 'back-plain']]) {
      await reset();
      await p.click(`[data-testid="${go}"]`);
      await p.waitForSelector(`[data-testid="${back}"]`);
      await waitSettled();
      const pushActive = (await log()).filter(e => !e.skipped && e.groups.length > 0);
      expect(pushActive, go).toEqual([]);
      await reset();
      await p.click(`[data-testid="${back}"]`);
      await p.waitForFunction(sel => !document.querySelector(sel), `[data-testid="${back}"]`);
      await waitSettled();
      const popLog = await log();
      expect(popLog.filter(e => !e.skipped && e.groups.length > 0), back).toEqual([]);
      if (back === 'back-plain') expect(popLog.length).toBe(0);
    }
    expect(errors).toEqual([]);
  } finally {
    await close();
  }

  // When a top-gated `if e.id == top(nav).id` unmounts the source:
  // - `sheet` and `zoom` block in-commit curved handoffs,
  // - `Cuts` still allows explicit curved in-commit handoffs (`apps/shared-elements` Flight pattern) both ways.
  const gated = await openPage(gatedFx);
  try {
    for (const [go, back] of [['gated-sheet', 'gated-back-sheet'], ['gated-zoom', 'gated-back-zoom']]) {
      await gated.reset();
      await gated.p.click(`[data-testid="${go}"]`);
      await gated.p.waitForSelector(`[data-testid="${back}"]`);
      await gated.waitSettled();
      const active = (await gated.log()).filter(e => !e.skipped && e.groups.length > 0);
      expect(active, go).toEqual([]);
      await gated.reset();
      await gated.p.click(`[data-testid="${back}"]`);
      await gated.p.waitForFunction(sel => !document.querySelector(sel), `[data-testid="${back}"]`);
      await gated.waitSettled();
      const backActive = (await gated.log()).filter(e => !e.skipped && e.groups.length > 0);
      expect(backActive, back).toEqual([]);
    }
    await gated.reset();
    await gated.p.click('[data-testid="gated-cut"]');
    await gated.p.waitForSelector('[data-testid="gated-back-cut"]');
    await gated.waitDone(1);
    const [cutOpen] = await gated.log();
    expect(cutOpen.skipped).toBe(false);
    expect(cutOpen.before).toContain('gated-home-cover');
    expect(cutOpen.after).toEqual(['gated-cut-cover']);
    expect(cutOpen.groups.map(g => g.duration)).toEqual([300]);
    await gated.reset();
    await gated.p.click('[data-testid="gated-back-cut"]');
    await gated.p.waitForSelector('[data-testid="gated-home-cover"]');
    await gated.waitDone(1);
    const [cutBack] = await gated.log();
    expect(cutBack.skipped).toBe(false);
    expect(cutBack.before).toEqual(['gated-cut-cover']);
    expect(cutBack.after).toEqual(['gated-home-cover']);
    expect(cutBack.groups.map(g => g.duration)).toEqual([300]);
    expect(gated.errors).toEqual([]);
  } finally {
    await gated.close();
  }

  // Replacing into sheet or zoom (`replace(nav, to)`) also blocks in-commit curved handoffs.
  for (const [go, back] of [['gated-replace-sheet', 'gated-back-sheet'], ['gated-replace-zoom', 'gated-back-zoom']]) {
    const rep = await openPage(gatedFx);
    try {
      await rep.reset();
      await rep.p.click(`[data-testid="${go}"]`);
      await rep.p.waitForSelector(`[data-testid="${back}"]`);
      await rep.waitSettled();
      const active = (await rep.log()).filter(e => !e.skipped && e.groups.length > 0);
      expect(active, go).toEqual([]);
      expect(rep.errors).toEqual([]);
    } finally {
      await rep.close();
    }
  }
}, 60_000);

engineTest.chromium('mounted-stack edge cases: pop duplicate preservation, CSS visibility:hidden, opacity:0/0x0, transition probe, display:none reveal, inner tablist, and nested flightHidden', async () => {
  const { p, errors, reset, log, waitDone, waitSettled, close } = await openPage(edgeFx);
  try {
    // 1. Opacity:0 and 0x0 duplicates do not suppress visible pairs, and revealing a `display:none -> flex` mounted holder flies it.
    await reset();
    await p.click('[data-testid="edge-go-reveal-late"]');
    await p.waitForSelector('[data-testid="edge-back-detail"]');
    await waitDone(1);
    const [latePush] = await log();
    expect(latePush.skipped).toBe(false);
    expect(latePush.after).toContain('edge-detail-late');
    expect(latePush.after).toContain('edge-detail-vis');
    expect(latePush.after).toContain('edge-detail-op');
    expect(latePush.after).toContain('edge-detail-empty');
    expect(latePush.after).toContain('edge-detail-vischild');
    expect(latePush.after).toContain('edge-detail-cover');
    expect(latePush.after).toContain('edge-detail-baregated');

    // 1b. Pre-mounted route changing `navigationPresentation` from `"modal"` to `"push"` in the opening action flies cleanly.
    await reset();
    await p.click('[data-testid="edge-go-dyn-push"]');
    await p.waitForSelector('[data-testid="edge-back-dyn"]');
    await waitDone(1);
    const [dynPush] = await log();
    expect(dynPush.skipped).toBe(false);
    expect(dynPush.before).toContain('edge-detail-cover');
    expect(dynPush.after).toEqual(['edge-dyn-cover']);
    await reset();
    await p.click('[data-testid="edge-back-dyn"]');
    await p.waitForSelector('[data-testid="edge-back-dup"]');
    await waitDone(1);

    // 2. Popping into a covered destination:
    //    - excludes CSS-class `visibility:hidden`, `opacity:0`, and `0x0` duplicates,
    //    - preserves captured pre-pop `edge-home-orig` (even with `transition="visibility 600ms linear"`) when Back adds `edge-home-dup`,
    //    - flies `visibility="visible"` inside a `visibility="hidden"` wrapper, top-gated bare `edge-home-baregated`, and `display:none -> flex` `edge-home-popreveal`.
    await reset();
    await p.click('[data-testid="edge-back-dup"]');
    await p.waitForSelector('[data-testid="edge-home-dup"]');
    await waitDone(1);
    const [dupPop] = await log();
    expect(dupPop.skipped).toBe(false);
    expect(dupPop.after).toContain('edge-home-vis');
    expect(dupPop.after).toContain('edge-home-op-vis');
    expect(dupPop.after).toContain('edge-home-empty-vis');
    expect(dupPop.after).toContain('edge-home-vischild');
    expect(dupPop.after).toContain('edge-home-orig');
    expect(dupPop.after).toContain('edge-home-popreveal');
    expect(dupPop.after).toContain('edge-home-baregated');
    expect(dupPop.after).not.toContain('edge-home-dup');
    expect(dupPop.after).not.toContain('edge-home-css-hidden');

    // 2c. Switching between navigation-owned tabs does NOT fly in-commit curved handoffs across tab panels.
    await reset();
    await p.click('[data-testid="edge-tab-b"]');
    await p.waitForSelector('[data-testid="edge-tabbox-b"]');
    await waitSettled();
    expect((await log()).filter(e => !e.skipped && e.groups.length > 0)).toEqual([]);
    await reset();
    await p.click('[data-testid="edge-tab-a"]');
    await p.waitForSelector('[data-testid="edge-tabbox-a"]');
    await waitSettled();
    expect((await log()).filter(e => !e.skipped && e.groups.length > 0)).toEqual([]);

    // 3. Selecting a tab in a second non-navigation tablist alongside a push still flies.
    await reset();
    await p.click('[data-testid="edge-go-inner-tab"]');
    await p.waitForSelector('[data-testid="edge-back-detail"]');
    await waitDone(1);
    const [innerTabPush] = await log();
    expect(innerTabPush.skipped).toBe(false);
    expect(innerTabPush.after).toContain('edge-detail-vis');
    await reset();
    await p.click('[data-testid="edge-back-detail"]');
    await p.waitForSelector('[data-testid="edge-go-fade"]');
    await waitDone(1);

    // 4. A running route-changing crossFade (`startViewTransition()`) is cancelled by a browser-animated Back (`hasUAVisualTransition`).
    await reset();
    await p.click('[data-testid="edge-go-fade"]');
    await p.waitForFunction(() => window.__vt.length === 1 && window.__vt[0].ready);
    await p.evaluate(() => { window.__uaBack = true; history.back(); });
    await p.waitForSelector('[data-testid="edge-go-fade"]');
    await waitSettled();
    const fadeLog = await log();
    expect(fadeLog.length).toBe(1);
    expect(fadeLog[0].skipped).toBe(true);
    expect(errors).toEqual([]);
  } finally {
    await close();
  }

  const st = await openPage(edgeStackFx);
  try {
    // 5. Mid-flight Back from a hybrid `SlowReveal` with a nested `sharedElement` inside a `flightHidden` container
    //    (with `transition="all 4s linear"` and `visibility="visible"` child) hides the source immediately via mask-image
    //    with zero CSS transitions, and flies BOTH `outer` and `inner` back to home.
    await st.reset();
    await st.p.click('[data-testid="edge-go-reveal"]');
    await st.p.waitForFunction(() => window.__vt.length === 1 && window.__vt[0].ready);
    await st.p.evaluate(() => { document.querySelector('[data-testid="edge-back-reveal"]').click(); });
    await st.p.waitForFunction(() => window.__vt.length === 2 && window.__vt[1].finished);
    const [revealPush, revealMidBack] = await st.log();
    expect(revealPush.after).toEqual(['edge-reveal-inner', 'edge-reveal-outer']);
    expect(revealPush.outerHiddenDuring).toBe(true);
    expect(revealPush.outerCssAnimsDuring).toEqual([]);
    expect(revealMidBack.skipped).toBe(false);
    expect(revealMidBack.before).toEqual(['edge-reveal-inner', 'edge-reveal-outer']);
    expect(revealMidBack.after).toEqual(['edge-home-inner', 'edge-home-outer']);

    // 6. Changing authored visibility to `hidden` on a flight-hidden source mid-flight stays `hidden` after cleanup.
    await st.reset();
    await st.p.click('[data-testid="edge-go-reveal"]');
    await st.p.waitForFunction(() => window.__vt.length === 1 && window.__vt[0].ready);
    await st.p.evaluate(() => { document.querySelector('[data-testid="edge-hide-outer"]').click(); });
    await st.waitDone(1);
    await st.reset();
    await st.p.click('[data-testid="edge-back-reveal"]');
    await st.p.waitForSelector('[data-testid="edge-go-item-1"]');
    await st.waitSettled();
    const outerAfterHide = await st.p.evaluate(() => getComputedStyle(document.querySelector('[data-testid="edge-home-outer"]')).visibility);
    expect(outerAfterHide).toBe('hidden');

    // 7. Pushing from an unvisited static-keyed route (`navigationKey="item"`) with a running `opacity` transition
    //    to a newly inserted visited sibling (`navigationKey=e.name`, insertion-only `each`) flies cleanly,
    //    and Back preserves the running `opacity` transition without canceling it or starting visibility transitions.
    await st.reset();
    await st.p.click('[data-testid="edge-go-item-1"]');
    await st.p.waitForSelector('[data-testid="edge-dim-item-1"]');
    await st.waitDone(1);
    await st.p.click('[data-testid="edge-dim-item-1"]');
    await st.p.waitForFunction(() => document.getAnimations().some(
      a => a instanceof CSSTransition && a.effect?.target?.dataset?.testid === 'edge-item-static' && a.transitionProperty === 'opacity' && a.playState === 'running',
    ));
    await st.reset();
    await st.p.click('[data-testid="edge-go-item-2"]');
    await st.p.waitForSelector('[data-testid="edge-item-2-vis"]');
    await st.waitDone(1);
    const [hvPush] = await st.log();
    expect(hvPush.skipped).toBe(false);
    expect(hvPush.before).toEqual(['edge-item-1-vis']);
    expect(hvPush.after).toEqual(['edge-item-2-vis']);

    await st.reset();
    await st.p.click('[data-testid="edge-back-item-2"]');
    await st.waitDone(1);
    const [probePop] = await st.log();
    expect(probePop.skipped).toBe(false);
    expect(probePop.after).toEqual(['edge-item-1-vis']);
    expect(probePop.beforeProbeOpacityState).toBe('running');
    expect(probePop.beforeProbeOpacity).toBeGreaterThan(0.5);
    expect(st.errors).toEqual([]);
  } finally {
    await st.close();
  }
}, 60_000);

engineTest.chromium('pre-mounted list stack, reactive sibling keys on fixed root, and router-only UA traversal FIFO', async () => {
  // 1. Pre-mounted `<list>` stack (`data-exact-list-item` wrappers) flies push and pop.
  const ls = await openPage(listFx);
  try {
    await ls.reset();
    await ls.p.click('[data-testid="list-go"]');
    await ls.waitDone(1);
    const [listPush] = await ls.log();
    expect(listPush.skipped).toBe(false);
    expect(listPush.before).toEqual(['list-home-cover']);
    expect(listPush.after).toEqual(['list-detail-cover']);

    await ls.reset();
    await ls.p.click('[data-testid="list-back"]');
    await ls.waitDone(1);
    const [listPop] = await ls.log();
    expect(listPop.skipped).toBe(false);
    expect(listPop.before).toEqual(['list-detail-cover']);
    expect(listPop.after).toEqual(['list-home-cover']);
    expect(ls.errors).toEqual([]);
  } finally {
    await ls.close();
  }

  // 2. Fixed root `navigationKey="top"` with reactive sibling keys flies push and pop.
  const rk = await openPage(rkFx);
  try {
    await rk.reset();
    await rk.p.click('[data-testid="rk-go"]');
    await rk.waitDone(1);
    const [rkPush] = await rk.log();
    expect(rkPush.skipped).toBe(false);
    expect(rkPush.before).toEqual(['rk-home-cover']);
    expect(rkPush.after).toEqual(['rk-detail-cover']);

    await rk.reset();
    await rk.p.click('[data-testid="rk-back"]');
    await rk.waitDone(1);
    const [rkPop] = await rk.log();
    expect(rkPop.skipped).toBe(false);
    expect(rkPop.before).toEqual(['rk-detail-cover']);
    expect(rkPop.after).toEqual(['rk-home-cover']);
    expect(rk.errors).toEqual([]);
  } finally {
    await rk.close();
  }

  // 3. Router-only app (no `[navigationBack]`) drains a held in-page flight before a synchronous UA Back.
  const ro = await openPage(routerOnlyFx);
  try {
    await ro.p.click('[data-testid="ro-go-detail"]');
    await ro.p.waitForFunction(() => document.querySelector('[data-testid="ro-route-name"]')?.textContent === 'detail');
    const order = await ro.p.evaluate(async () => {
      const log = [];
      const origScroll = Element.prototype.scrollIntoView;
      Element.prototype.scrollIntoView = function (...args) {
        if (this.dataset?.testid === 'older-target') log.push('older-scroll');
        return origScroll.apply(this, args);
      };
      const home = Promise.withResolvers();
      const obs = new MutationObserver(() => {
        if (document.querySelector('[data-testid="ro-route-name"]')?.textContent !== 'home') return;
        log.push('ua-back-home');
        home.resolve();
      });
      obs.observe(document.querySelector('[data-testid="ro-route-name"]'), { childList: true, characterData: true, subtree: true });
      const origStart = Document.prototype.startViewTransition;
      const gate = Promise.withResolvers();
      let flight;
      Document.prototype.startViewTransition = function (update) {
        flight = origStart.call(this, async () => { await gate.promise; return update(); });
        return flight;
      };
      try {
        document.querySelector('[data-testid="ro-flight"]').click();
        window.__uaBack = true;
        history.back();
        // Navigation must publish home while the browser still holds the older callback.
        await home.promise;
        gate.resolve();
        await flight.updateCallbackDone;
      } finally {
        gate.resolve();
        obs.disconnect();
        Element.prototype.scrollIntoView = origScroll;
        Document.prototype.startViewTransition = origStart;
      }
      return log;
    });
    expect(order).toEqual(['older-scroll', 'ua-back-home']);
    expect(ro.errors).toEqual([]);
  } finally {
    await ro.close();
  }
}, 60_000);

engineTest.chromium('reduced motion starts zero view transitions on mounted-stack sharedElement push and pop', async () => {
  const { p, errors, reset, log, waitSettled, close } = await openPage(mainFx, { reducedMotion: 'reduce' });
  try {
    await reset();
    await p.click('[data-testid="go-detail"]');
    await p.waitForSelector('[data-testid="back-detail"]');
    await waitSettled();
    await p.click('[data-testid="back-detail"]');
    await p.waitForFunction(() => !document.querySelector('[data-testid="back-detail"]'));
    await waitSettled();
    expect((await log()).length).toBe(0);
    expect(errors).toEqual([]);
  } finally {
    await close();
  }
}, 60_000);
