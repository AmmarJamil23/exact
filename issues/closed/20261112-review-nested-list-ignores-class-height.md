# A nested virtualized list ignores the height supplied by its class

**Status:** Closed

Nested lists read class bounds and the layout axis with the same inline precedence as other lists.

**Systems:** contract/lower/src/collection.rs, contract/cli
**Severity:** P2
**Author:** Codex, from the 2026-11-12 project review
**Date:** 2026-11-12

Moving a nested virtualized list's literal height into a named style makes the
compiler reject the list as unbounded. The class supplies the same positive
literal height that compiles when written directly on the element. A class's
`max-height` has the same problem.

At `87343e7b9`, `check_nested` in `contract/lower/src/collection.rs` checks
the child's original attributes for `height` or `max-height` before element
lowering merges the class's rows.

## Reproduction

Save this as `app.contract`:

```contract
component App
  view
    list virtualized=true height=300
      for outer in [1, 2] key=outer
        column height=150
          list virtualized=true class=Bounded
            for inner in [10, 20] key=inner
              text inner.toString() height=40
style Bounded
  height = 120
```

Run the existing compiler from the checkout:

```sh
target/debug/contract build /absolute/path/to/app.contract --json
```

It exits 1 with `lower-collection-unbounded` on line 6, column 11:

```text
a virtualized list in a virtualized list's row needs a literal `height` or `max-height`: the row's height is its content's, so `flex` bounds nothing there
```

Replace `class=Bounded` with `height=120`. The same command exits 0 and prints
`[]`. A class with `max-height = 120` hit the same refusal in the original
review.

Resolve the nested element's class before checking its axis and literal bounds,
with the same precedence used for ordinary element lowering. Add a nested-list
case to the class-bound tests in `contract/cli/tests/it/collection_bounds.rs`;
the existing nested-list tests use inline bounds.
