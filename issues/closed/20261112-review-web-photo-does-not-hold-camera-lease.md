# Hiding the web viewfinder stops a photo already being captured

**Status:** Closed

Each photo keeps its source until storage finishes. Once the last app
viewfinder leaves, a tool or wake can neither take a new photo nor
reopen the camera.

**Systems:** packages/camera/web, packages/media-capture/web
**Author:** Codex
**Date:** 2026-11-12
**Severity:** P2

At `87343e7b9`, the web implementation of `takePhoto` in
`packages/camera/web/index.js` checks that the camera is live and awaits capture
without becoming a track consumer. If the app hides or removes the last
viewfinder, it releases its subscription. The media-capture owner in
`packages/media-capture/web/video.js` then stops the browser track.

LLP 1133.008 D3, "Lifetimes," requires a photo in flight to hold a lease until
it returns. The native camera adapters take a temporary subscription for this
purpose; the web adapter does not.

A Bun probe used the camera and media-capture web modules with a simulated video
source. It opened the track, attached a viewfinder through the camera module's
`propsOf`, `made`, `bound`, and `displayed` methods, and started a photo. The
simulated `ImageCapture` held the capture until after the visibility change and
rejected if its source had stopped.

| While capture waits | Simulated camera track | Photo result |
| --- | --- | --- |
| Viewfinder remains visible | live | File written |
| Viewfinder becomes hidden | ended | `InvalidStateError` |

Acquire a temporary consumer before starting capture and release it in a
`finally` after capture and file persistence settle. Test removal and hiding of
the last viewfinder during capture, concurrent photos, capture failure, and
write failure, checking both continued capture and eventual lease release.
