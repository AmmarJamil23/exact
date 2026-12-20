//! A browser shell's words on an `iframe` (LLP 1020.002): what `contract
//! vocab` says of each, beside its row, prop or event.

pub(super) const NAVIGATION: &str = "On an `iframe`, `navigate=act` accepts `action act` or `action act(e: FrameNavigation)`. `url` is the committed page and `destination` is the requested URL. AppKit rejects this handler and cancels links itself. `preventDefault()` cannot intercept them. Use `load=` for readiness and a separate button with `openURL` for a known address. UIKit refuses the frame. Web previews refuse this handler.";

/// The note for an attribute or event of a browser shell's `iframe`.
pub(super) fn note(name: &str) -> Option<&'static str> {
    Some(match name {
        "partition" => "A partitioned browser tab takes HTTP, HTTPS or about:blank without `sandbox`, `message=` or `postMessage`. AppKit readers and web previews refuse `partition`. Keep `sandbox` on a local message. UIKit refuses the frame. For hosted pages on iOS, see Build a widget in modules/AUTHORING.md.",
        "zoom" => "CSS `zoom`, on an `iframe` only: the frame's own lengths grow by it and its guest's page is zoomed by it (`pageZoom` on Apple), as Chrome zooms a frame; a frame sized by its container keeps its size (LLP 1020.002 D6)",
        "apple.allowsBackForwardNavigationGestures" => "`WKWebView.allowsBackForwardNavigationGestures` on an `iframe`; unsaid, false, WebKit's default; inert on other platforms (LLP 1020.002 §9)",
        "apple.allowsMagnification" => "macOS `WKWebView.allowsMagnification` on an `iframe`; unsaid, false; inert elsewhere (LLP 1020.002 §9)",
        "apple.inactiveSchedulingPolicy" => "`WKPreferences.inactiveSchedulingPolicy` on an `iframe`: \"suspend\", \"throttle\" or \"none\"; unsaid, \"throttle\" for a partitioned frame (a hidden tab keeps running, throttled) and WebKit's default, \"suspend\", otherwise, which suspends the page about 4 minutes after its window is covered, or seconds after launch in a window never shown, so a page that keeps a socket open while hidden says \"throttle\". Whatever the policy, a hidden page's timers run about once a second: WebKit clamps them, and nothing public lifts that as `backgroundThrottling: false` does; inert elsewhere (LLP 1020.002 §9, \"Stage 1 as built\")",
        "currententrychange" | "navigatesuccess" | "navigateerror" | "newwindow" => "AppKit readers and web previews refuse this browser event. UIKit refuses the frame. For a known destination on macOS, call `openURL` from a separate button.",
        "download" => "on an `iframe`: a download its guest started (a response WebKit cannot show, `Content-Disposition: attachment`, `<a download>`), with a `FrameDownload` record as it goes: `progressing` once it starts, then `completed` (with `path`), `cancelled` (no place was chosen) or `interrupted`. Unsaid, the platform asks where to save (a save panel on macOS; the export picker on iOS once it finishes). macOS and iOS; on the web the browser downloads on its own and this never fires (LLP 1020.002 D5)",
        "FrameDownload" => "a download an `iframe`'s guest started: `url`, `suggestedFilename`, `state` (`DownloadItem` states: `progressing`, `completed`, `cancelled`, `interrupted`) and `path`, the saved file once `completed` (an `app:/` path under the agent's default, otherwise the place the person chose) (LLP 1020.002 D5)",
        "capture" => "on an `iframe`: the answer to `captureScreenshot`, with a `FrameCapture` record: `path` (the `app:/` path the command named, which ties the answer to its request), `width` and `height` (the PNG's pixels), or `error` (a DOMException name) and `message`. macOS and iOS; on the web it answers `NotSupportedError`, since a page cannot read a frame's pixels (LLP 1020.002 D7)",
        "userpromptopened" => "on an `iframe`: a dialog (`alert`, `confirm`, `prompt`) of a frame that `@exact/browser-automation` drives, with a `FrameUserPrompt` record; no sheet is shown, and data code answers it with `handleUserPrompt`. Once a person's input reaches the frame, the dialog is shown to them as the platform's sheet. macOS and iOS; on the web the browser shows its own (LLP 1020.002 D9)",
        "FrameUserPrompt" => "an agent-controlled `iframe`'s dialog, by WebDriver BiDi's `browsingContext.userPromptOpened`: `type` (`alert`, `confirm`, `prompt`), `message`, and `defaultValue` (a prompt's default text) (LLP 1020.002 D9)",
        "FrameCapture" => "the answer to an `iframe`'s `captureScreenshot`: `path` (the `app:/` path it named), `width` and `height` (the PNG's pixels: the clip's size in view points times the screen's scale), `error` (\"\" when the file was written; otherwise a DOMException name: `NotSupportedError` on the web, `IndexSizeError` for a clip outside the viewport, `InvalidStateError` for a frame with no box, `UnknownError` for a failed write) and `message` (LLP 1020.002 D7)",
        "DOMRect" => "Geometry's `DOMRect`, built as `DOMRect(x=…, y=…, width=…, height=…)`: a rectangle, as `getBoundingClientRect()` gives one; an `iframe` capture's `clip=`, in the guest's CSS pixels relative to its viewport (LLP 1020.002 D7)",
        "navigate" => NAVIGATION,
        _ => return None,
    })
}

/// A frame command's text after "host command".
pub(super) fn command(name: &str) -> Option<&'static str> {
    Some(match name {
        "navigate" => ". `navigate(id, url)` needs a partitioned browser tab. It cannot direct an AppKit reader or a web preview. UIKit refuses the frame.",
        "traverseHistory" => "; `traverseHistory(\"frame-id\", delta)` moves that partitioned `iframe` through its history, -1 back and 1 forward, as `history.go(delta)`; with no entry there it fires `navigateerror` with `InvalidStateError` (WebDriver BiDi's `browsingContext.traverseHistory`, LLP 1020.002 D3)",
        "reload" => "; bare `reload()` boots the app again (the development host's Reload); `reload(\"frame-id\")` reloads that partitioned `iframe`'s page, `reload(\"frame-id\", ignoreCache=true)` revalidates it end to end (LLP 1020.002 D3)",
        "stopLoading" => "; `stopLoading(\"frame-id\")` stops that partitioned `iframe`'s navigation in flight, which ends in `navigateerror` with `AbortError` (`WKWebView.stopLoading()`, LLP 1020.002 D3)",
        "captureScreenshot" => "; `captureScreenshot(\"frame-id\", \"app:/tmp/shot.png\")` writes a PNG of that `iframe`'s guest as it shows now, and `clip=DOMRect(x=…, y=…, width=…, height=…)` a part of it, in the guest's CSS pixels relative to its viewport (a `getBoundingClientRect()`), as a pinch or pan leaves it; the frame answers with `capture=` (WebDriver BiDi's `browsingContext.captureScreenshot`; macOS and iOS, any `iframe`, a PDF one too; `NotSupportedError` on the web; LLP 1020.002 D7)",
        "openDevTools" => "; `openDevTools(\"frame-id\")` opens the platform's inspector for that `iframe`'s guest in a window of its own, or brings it to the front when it is open (`<webview>.openDevTools()`); on macOS that is Safari's Web Inspector, through WebKit's private `_inspector`, and the frame becomes inspectable from Safari › Develop too; iOS makes the frame inspectable from a Mac's Safari › Develop and opens nothing; the web, which has no API for it, refuses it in the log, as does a host with no web view (LLP 1020.002 D11)",
        _ => return None,
    })
}
