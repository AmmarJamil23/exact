# Recipe: foldables

On native Duo hosts, `exactViewport()` reports `devicePosture="folded"` and
`horizontalViewportSegments=2` (book) or `verticalViewportSegments=2` (laptop).
Web pages need browser support for these signals; a feature flag alone does not
establish availability. `env(viewport-segment-<left|top|width|height> <x> <y>)`
places a box in segment `x, y`.

Use one viewport resource for the posture and both segment counts. Keep
the outer column at the window origin. Inset the controls inside the
chosen pane with `env(safe-area-inset-bottom)`. Inside a route or sheet,
use `var(--exact-safe-area-inset-bottom)` for the remaining local inset.

```contract
type Display = { devicePosture: string, horizontalViewportSegments: number, verticalViewportSegments: number }
component Reply:
  resource v = exactViewport() as shape Display
  derive book = v.horizontalViewportSegments == 2
  derive laptop = v.verticalViewportSegments == 2
  view:
    column:
      text `${v.devicePosture} ${v.horizontalViewportSegments}x${v.verticalViewportSegments}` testId="status"
      column testId="pane" position="absolute" left=(book ? "env(viewport-segment-left 1 0)" : "0px") top=(laptop ? "env(viewport-segment-top 0 1)" : "0px") right=0 bottom=0:
        text "Reply" padding-bottom="env(safe-area-inset-bottom)"
```

Save the example as `app.contract` and the test below as `app.test.contract`.
Run `exact test` in the directory. The hostless fixture uses the window
size you supply. Use `resize` to move between the cover and inner displays.
Angles between 0 and 180 split the long axis into equal panes around a
40 point gap. Both endpoints have a continuous display. Rotation turns
the safe edges with the window. This tests layout against supplied geometry.
Check actual hinge readings and keyboard clearance in the simulator.

```contract-test
test "fold":
  size 466x678
  prefer safe-area "0 84 34 0"
  fold 0
  expect text "status" == "continuous 1x1"
  expect layout "pane" width == 466
  resize 952x670
  fold 130
  expect text "status" == "folded 2x1"
  expect layout "pane" left == 496
  rotate portrait
  expect text "status" == "folded 1x2"
  expect layout "pane" top == 496
  reload
  expect layout "pane" height == 456
  fold 180
  expect text "status" == "continuous 1x1"
  expect layout "pane" height == 952
```

On a fold ([HIG](https://developer.apple.com/design/human-interface-guidelines/designing-for-iphone-duo#Dynamic-layouts),
[Apple's talk](https://developer.apple.com/videos/play/tech-talks/111463/)):

- Scrolling content can span the hinge; keep controls off it.
- A pane that does not scroll keeps its width: centred (full width on narrow
  screens), or on the trailing segment of a book fold.
- **A list and its detail** is a split view (`pattern list-detail`; iOS pushes until
  LLP 1127). **Peer panes** use [native containers](../contract-for-agents.md#arranged-panes)
  on iOS 27.1 and responsive CSS elsewhere (Duo Lab's Panes tab).
- A route on the trailing segment keeps its title with
  `navigationBar=(book ? "none" : "auto")`: its first-child `header` paints in
  that pane, with its own Back if pushed; otherwise UIKit makes the bar.
- Put the first pane on the leading segment: segment 1 in RTL; indices count from the left.
- Segment coordinates are relative to the viewport. Keep the pane container
  at that origin and chrome inside a pane. End a bottom pane at `bottom: 0` to fit above the page's bars.
  Book panes in a column flex container use absolute positioning, automatic
  left/right insets and `align-self: flex-start` / `flex-end` for reading order.
  Duo Lab uses the smaller segment width to clear unequal hinges. Inset controls
  from safe edges too.
- In a laptop fold, put authored controls on the bottom segment. Cap a bottom
  sheet's `max-height` at the room below its header and
  `calc(100% - env(viewport-segment-top 0 1))`, from the viewport origin.
  An iOS keyboard can leave that segment below the viewport and zero tall;
  Duo Lab's note sheet then lifts the cap.
- End panes under the keyboard at `100%` or `bottom: 0`; hosts report different segment heights.
- Keep the same pane instances to retain field text; UIKit may end editing on a panel switch.
- UIKit's alerts and sheets on a fold: [Folds on iOS](../contract-for-agents.md#folds-on-ios).
