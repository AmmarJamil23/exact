//! A traversal's `go`: a Back or Forward returns to the visit its history
//! entry holds, not to the nearest visit at the entry's location.
//!
//! @ref LLP 1038 §3 (a traversal's `go`), D7.
//!
//! A host that keeps session history stamps each entry with the visit it
//! shows, that visit's tab and location, and the visits beneath it there.
//! With one location twice in history, only that stamp tells the two apart.

use crate::router::mint;
use crate::{canonical, fragment_of, top, Destination, Router, Table};

/// A Back or Forward as a host that keeps session history delivers it: the
/// visit it leaves and the stamp of the entry it goes to (LLP 1038 D7).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Traversal {
    /// The host's number for this delivery, which its answer names.
    pub delivery: u64,
    /// The visit shown when the traversal was delivered.
    pub source: u64,
    /// The visit the destination entry holds; none for an entry this
    /// document did not write, which a `go` reaches by its location alone.
    pub visit: Option<u64>,
    /// The tab the entry was written in; empty when the host does not know.
    pub tab: String,
    /// The entry's location, its fragment included.
    pub location: String,
    /// The visits beneath that one in its tab when the entry was written,
    /// root first, each with its whole location where the host knows it.
    pub beneath: Vec<(u64, Option<String>)>,
}

/// What a traversal's `go` did: the delivery it answered, the visit it left
/// on top, and each visit it made again beside the id that visit stands for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Traversed {
    /// [`Traversal::delivery`].
    pub delivery: u64,
    /// The selected top's id.
    pub top: u64,
    /// `(stamped id, fresh id)` for each visit made again, root first.
    pub rebound: Vec<(u64, u64)>,
}

impl Traversal {
    /// Whether `go(r, location)` answers this traversal: `r` still shows the
    /// visit it left, and `location` is the entry's, with no fragment or the
    /// entry's own.
    pub fn answers(&self, r: &Router, location: &str) -> bool {
        let fragment = fragment_of(location);
        top(r).is_some_and(|top| top.id == self.source)
            && canonical(location) == canonical(&self.location)
            && (fragment.is_empty() || fragment == fragment_of(&self.location))
    }
}

/// `go(r, location)` in answer to `t`: the entry's visit selected, its stack
/// ending at it, with the entry's fragment, an empty one included; or, when
/// `r` no longer holds it, made again in the entry's tab above the longest
/// prefix of the visits beneath it that the tab still holds, the rest of
/// them made again first. `None` when the `go` does not answer `t`
/// ([`Traversal::answers`]), when `t` names no visit, or when what the visit
/// needs is unknown (its tab, a location beneath it): an ordinary `go` then.
pub fn traverse(
    table: &Table,
    r: &Router,
    t: &Traversal,
    location: &str,
) -> Option<(Router, Traversed)> {
    let visit = t.visit.filter(|_| t.answers(r, location))?;
    let place = |tab: &str, url: &str| -> Option<Destination> {
        let (index, params) = table.match_index(url)?;
        Some(Destination {
            name: table.routes[index].name.clone(),
            url: url.to_owned(),
            tab: tab.to_owned(),
            params,
        })
    };
    let mut out = r.clone();
    let found = (out.tabs.iter().enumerate())
        .find_map(|(i, tab)| Some((i, tab.stack.iter().position(|e| e.id == visit)?)));
    if let Some((i, at)) = found {
        let url = canonical(&t.location);
        let stack = &mut out.tabs[i].stack;
        stack.truncate(at + 1);
        let entry = &mut stack[at];
        // The entry's location is what the address shows; a visit replaced
        // since its entry was written takes it back
        if entry.url != url {
            let d = place(&entry.tab, &url)?;
            (entry.name, entry.url, entry.params) = (d.name, d.url, d.params);
        }
        entry.fragment = fragment_of(&t.location);
        out.tab = out.tabs[i].name.clone();
        let traversed = Traversed {
            delivery: t.delivery,
            top: visit,
            rebound: Vec::new(),
        };
        return Some((out, traversed));
    }
    let i = (out.tabs.iter()).position(|tab| tab.name == t.tab && !tab.stack.is_empty())?;
    let mut held = 0;
    for (entry, (id, location)) in out.tabs[i].stack.iter_mut().zip(&t.beneath) {
        if entry.id != *id {
            break;
        }
        // A jump can skip a fragment change on a visit still held.
        if let Some(location) = location {
            if location.split('#').next() == Some(entry.url.as_str()) {
                entry.fragment = fragment_of(location);
            }
        }
        held += 1;
    }
    out.tabs[i].stack.truncate(held);
    let mut rebound = Vec::new();
    let made = t.beneath[held..]
        .iter()
        .map(|(id, location)| (*id, location.as_deref()))
        .chain([(visit, Some(t.location.as_str()))]);
    for (id, location) in made {
        let location = location?;
        let mut entry = mint(&mut out.next, place(&t.tab, &canonical(location))?).ok()?;
        entry.fragment = fragment_of(location);
        rebound.push((id, entry.id));
        out.tabs[i].stack.push(entry);
    }
    out.tab = t.tab.clone();
    let top = rebound.last().map_or(visit, |(_, id)| *id);
    let traversed = Traversed {
        delivery: t.delivery,
        top,
        rebound,
    };
    Some((out, traversed))
}
