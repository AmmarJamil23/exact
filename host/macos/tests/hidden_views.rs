//! Source contract for hiding `display: none` nodes and closed dialogs on the AppKit host.

/// The text from `start` up to the next `end`.
fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let at = source
        .find(start)
        .unwrap_or_else(|| panic!("missing {start}"));
    let rest = &source[at..];
    &rest[..rest[start.len()..]
        .find(end)
        .map_or(rest.len(), |n| n + start.len())]
}

#[test]
fn display_none_and_closed_dialogs_hide_every_view_kind_and_its_shadow() {
    let links = include_str!("../src/links.rs");
    assert!(links.contains("let macDisplayNoneMask: UInt32 = {}"));
    assert!(links.contains("exact_scene::state::DISPLAYNONE"));

    let session = include_str!("../swift/SessionView.swift");
    assert!(session.contains("var displayNoneHidden: Set<UInt32> = []"));

    // Hiding runs for every view kind, before the box-only branch.
    let applier = include_str!("../swift/Applier.swift");
    let shared = applier
        .find("(authoredState & macDisplayNoneMask) != 0")
        .expect("display: none hides by the authored state bit");
    let box_only = applier
        .find("box.applyClip(snapshot.row(id, .cliprect))")
        .expect("box branch");
    assert!(shared < box_only);
    let hiding = section(applier, "let displayNone =", "    // AppKit can draw");
    assert!(hiding.contains("isClosedAppDialog(self, id, snapshot)"));
    let display = section(
        hiding,
        "else if displayNone || routeRoots.hides(id, in: snapshot) {",
        "    } else",
    );
    assert!(section(display, "if !view.isHidden {", "}").contains("displayNoneHidden.insert(id)"));
    // Only a view this rule hid is shown again, so other owners of `isHidden` keep theirs.
    assert!(hiding.contains("} else if displayNoneHidden.remove(id) != nil {"));
    assert!(
        section(applier, "private func retireView", "  }").contains("displayNoneHidden.remove(id)")
    );

    // A hidden view mounts no outer shadow carrier, so none is left at the origin.
    let shadow = include_str!("../swift/BoxShadow.swift");
    assert!(shadow
        .contains("if !view.isHidden, let targetLayer, let parentView, !outerSpecs.isEmpty {"));
}
