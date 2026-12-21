# Recipe: a component that needs a timer

Each use of a child component can run its own [timer](timers.md). Inside
an `if` or view `match` arm, the timer runs only while the arm shows and
the task's own `when` holds. The child's state initializes at launch and
keeps its value while hidden.

The timer runs at the root. Its schedule, action and the child's state
initializers cannot use a value bound by the arm or state that belongs
to the arm (`syntax-child-request-state`). Pass those values and actions
from outside the arm.

Here, holding the button charges the capsule. Releasing it stops the timer.

```contract
component App
  view
    column padding=16 gap=12
      Capsule()

component Capsule
  state charge = 0
  state holding = false
  task charging when holding
    every(16, step)
  action step
    charge = min(100, charge + 2)
  action hold(on: bool)
    holding = on
  view
    column gap=8
      button pointerdown=hold(true) pointerup=hold(false) testId="capsule"
        text (charge < 100 ? `Hold to charge (${charge}%)` : "Charged") testId="status"
      progress value=charge max=100
```

```contract-test
test "a hold charges the capsule, and letting go stops it"
  tap "capsule" drag 0 0 hold 400
  expect text "status" == "Hold to charge (50%)"
  clock +500
  expect text "status" == "Hold to charge (50%)"
  tap "capsule" drag 0 0 hold 1000
  expect text "status" == "Charged"
```

If any use sits in a `for` row, an optional `match` arm, a tab panel or a
route screen, the compiler refuses the child task
(`syntax-child-request-place`). Keep the task and its state in the root.
This example shows how to gate a root timer and pass state and actions
as props.

```contract
component App
  state charge = 0
  state holding = false
  state open = true
  task charging when open && holding
    every(16, step)
  action step
    charge = min(100, charge + 2)
  action hold(on: bool)
    holding = on
  view
    column padding=16 gap=12
      if open:
        Gauge(charge=charge, down=hold(true), up=hold(false))

component Gauge
  props
    charge: number
    down: action
    up: action
  view
    button pointerdown=down pointerup=up testId="gauge"
      text (charge < 100 ? "Hold to charge" : "Charged")
```
