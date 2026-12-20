//! Move a view and its private declarations into the route module when together
//! they reach `ARM_BYTES` (LLP 1191 D2.3). Each exported `regionArm` reads shared
//! bindings through `$a`. Stubs in the library call it once the module loads.
//!
//! A missing view rolls its turn back until the module arrives. A session with blur
//! handlers keeps separate retries for an arrived entry and a competing action.
//! An accepted navigation retires both. If the field's module fails to load, the
//! browser still owns the arrival, so the turn follows it without the field edit.
//! An ordinary action stays refused until a new attempt (LLP 1177.022 I1).
//! A document loads its own routes before activation.
use super::data_library::{read, splice, through};
use crate::plan::Plan;
use exact_plan::{bytecode::instructions, Opcode as O, RegionKind, RegionsId, Stdlib};
use std::collections::{BTreeMap, BTreeSet};

/// A route module's handle on the library.
const ARMS: &str = "$a";
/// How a route module that holds its view exports it.
pub(super) const ARM_EXPORT: &str = "export function regionArm($a){";
/// The least view code worth a fetch of its own.
pub(super) const ARM_BYTES: usize = 1_024;
const HEAD: &str = "function regionLibrary($c){";
/// The names the moved views add to the library and read from the runtime module.
const NAMES: [&str; 9] = [
    "regionTurn",
    "regionWait",
    "regionArm",
    "regionArms",
    "regionScope",
    "regionVisit",
    "regionEntry",
    "regionLoaded",
    "regionModule",
];

// In a && b the false path returns a. Split only at this exact join,
// leaving ||, negations and other uses of a comparison intact.
fn conjuncts<'a>(code: &[u8], test: &'a [(O, u64)]) -> Vec<&'a [(O, u64)]> {
    use O::{BindLocal, DropLocal, Jump, JumpIfFalse, LoadLocal};
    if !test.ends_with(&[(LoadLocal, 0), (DropLocal, 0)]) {
        return vec![test];
    }
    let pcs: Vec<_> = instructions(code).flatten().map(|i| i.pc as u64).collect();
    let cuts: BTreeMap<_, _> = test
        .windows(4)
        .enumerate()
        .filter_map(|(at, w)| match w {
            [(BindLocal, 0), (LoadLocal, 0), (JumpIfFalse, to), (DropLocal, 0)] => Some((*to, at)),
            _ => None,
        })
        .collect();
    let mut pending = vec![(0, test.len())];
    let mut terms = Vec::new();
    while let Some((lo, hi)) = pending.pop() {
        let ops = &test[lo..hi];
        if let [.., (Jump, end), (LoadLocal, 0), (DropLocal, 0)] = ops {
            if let Some(&cut) = cuts
                .get(&pcs[hi - 2])
                .filter(|&&i| i > lo && i + 7 < hi && *end == pcs[hi])
            {
                pending.push((cut + 4, hi - 3));
                pending.push((lo, cut));
                continue;
            }
        }
        terms.push(ops);
    }
    terms
}

pub(crate) fn route_test<'p>(plan: &'p Plan, region: usize) -> Option<&'p str> {
    let mut pending = vec![plan.regions[region].subject];
    let mut seen = BTreeSet::new();
    while let Some(body) = pending.pop() {
        let code = plan.code(body);
        for term in conjuncts(code, &super::ops(code)?) {
            if let [(O::LoadDerive, id)] = term {
                let d = &plan.derives[*id as usize];
                if d.owner.is_none() && seen.insert(*id) {
                    pending.push(d.body);
                }
            } else if let Some(name) = selected(plan, region, term) {
                return Some(name);
            }
        }
    }
    None
}

fn selected<'p>(plan: &'p Plan, region: usize, term: &[(O, u64)]) -> Option<&'p str> {
    let (mut entry, name) = super::name_comparison(term)?;
    let router = u64::from(plan.router?.0);
    let resolve = |mut id: u64| loop {
        let d = &plan.derives[id as usize];
        if d.owner.is_some() {
            return None;
        }
        let ops = super::ops(plan.code(d.body))?;
        match ops[..] {
            [(O::LoadDerive, next)] => id = next,
            _ => return Some(ops),
        }
    };
    let name = plan.strings.get(name)?;
    plan.routes.iter().find(|r| plan.str(r.name) == name)?;
    #[cfg(test)]
    if plan.facts.publication_work.any_route_test {
        return Some(name);
    }
    let projected;
    if let [(O::LoadDerive, d)] = entry {
        projected = resolve(*d)?;
        entry = &projected;
    }
    let read = |f: Stdlib| [(O::LoadSlot, router), (O::Call, f as u64)];
    let selects = match entry {
        [(O::LoadSlot, slot), (O::Call, f), (O::Field, 1)] => {
            *slot == router && *f == Stdlib::Top as u64
        }
        [(O::LoadDerive, d), (O::Field, 1)] => resolve(*d)? == read(Stdlib::Top),
        [(O::LoadItem, depth), (O::Field, 1)] => {
            #[cfg(test)]
            if plan.facts.publication_work.item_frame_zero && *depth != 0 {
                return None;
            }
            let mut id = RegionsId(region as u32);
            for _ in 0..=*depth {
                let arm = crate::projection::enclosing_region_arm(plan, plan.region(id))?;
                id = plan.arm(arm).region;
            }
            let each = plan.region(id);
            each.kind == RegionKind::Each
                && (super::ops(plan.code(each.subject))? == read(Stdlib::Stack)
                    || crate::route_scroll::entry_tabs(plan, id).is_some())
        }
        _ => false,
    };
    selects.then_some(name)
}

/// The statements reachable from `from`, entering no statement `stop` refuses after the first.
fn reach(
    edges: &[BTreeSet<usize>],
    from: &[usize],
    stop: impl Fn(usize) -> bool,
) -> BTreeSet<usize> {
    let (mut seen, mut pending): (BTreeSet<usize>, Vec<usize>) = (BTreeSet::new(), from.to_vec());
    while let Some(at) = pending.pop() {
        if !seen.insert(at) {
            continue;
        }
        pending.extend(edges[at].iter().filter(|&&to| !stop(to)));
    }
    seen
}

/// Whether `source` parses as a module.
fn parses(source: &str) -> Result<(), String> {
    let allocator = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&allocator, source, oxc_span::SourceType::mjs()).parse();
    match parsed.diagnostics.first() {
        Some(error) => Err(format!("A data split module does not parse: {error:?}")),
        None => Ok(()),
    }
}

/// Moves each route's view into its module, given each routed module by route name and the
/// conditionals the view emitted that select a route, and returns the library that remains.
/// Nothing moves when the library declares no `turn` to refuse with, or binds a name the move
/// needs.
pub(super) fn split(
    library: &str,
    modules: &mut BTreeMap<&str, String>,
    selectors: &BTreeMap<(String, String), String>,
    guarded: bool,
) -> Result<Option<String>, String> {
    let body = library
        .strip_prefix(HEAD)
        .and_then(|rest| rest.strip_suffix('}'))
        .ok_or("The shared library does not open as one function")?;
    let a = read(&format!("export default function($c){{{body}}}"))?;
    let taken = |name: &str| a.symbols.contains(name) || a.globals.iter().any(|(g, _)| g == name);
    let turn = a
        .statements
        .iter()
        .position(|s| s.hoisted && s.names == ["turn"]);
    let Some(turn) = turn.filter(|_| {
        !a.bound["turn"].iter().any(|u| u.write)
            && a.statements.iter().any(|s| s.names == ["routeTop"])
            && !NAMES.iter().chain([&ARMS]).any(|n| taken(n))
    }) else {
        return Ok(None);
    };
    let declares: BTreeMap<_, _> = a.declarations().collect();
    let references = a.references();
    let edges: Vec<BTreeSet<_>> = references
        .iter()
        .map(|uses| {
            uses.iter()
                .filter_map(|(n, _)| declares.get(n).copied())
                .collect()
        })
        .collect();
    // A function belongs to a route only if that route selects every call.
    let mut sites = BTreeMap::<_, BTreeSet<_>>::new();
    for d in &a.dispatches {
        if let Some(route) = selectors.get(&(d.test.clone(), d.callee.clone())) {
            sites
                .entry((route.as_str(), d.callee.as_str()))
                .or_default()
                .insert(d.at);
        }
    }
    let mut roots: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for ((route, callee), calls) in sites {
        if let Some(&at) = declares.get(callee) {
            if modules.contains_key(route)
                && at != turn
                && a.statements[at].hoisted
                && a.bound[callee].iter().all(|u| calls.contains(&u.at))
            {
                roots.entry(route).or_default().push(at);
            }
        }
    }
    let arms: BTreeSet<usize> = roots.values().flatten().copied().collect();
    let entries: Vec<usize> = (0..a.statements.len())
        .filter(|&i| a.statements[i].names.is_empty())
        .collect();
    let base = reach(&edges, &entries, |i| arms.contains(&i));
    let reached: BTreeMap<&str, BTreeSet<usize>> = roots
        .iter()
        .map(|(route, at)| (*route, reach(&edges, at, |i| arms.contains(&i))))
        .collect();
    let (mut moved, mut stubs, mut context) = (BTreeSet::new(), BTreeMap::new(), BTreeMap::new());
    'routes: for (route, at) in &roots {
        let own: BTreeSet<usize> = reached[route]
            .iter()
            .copied()
            .filter(|i| !base.contains(i))
            .filter(|i| !reached.iter().any(|(r, set)| r != route && set.contains(i)))
            .filter(|&i| a.statements[i].hoisted || !a.statements[i].live)
            .collect();
        let bytes: usize = own
            .iter()
            .map(|&i| a.statements[i].end - a.statements[i].start)
            .sum();
        if bytes < ARM_BYTES {
            continue;
        }
        let mut reads = BTreeMap::new();
        let mut text = ARM_EXPORT.to_owned();
        for &i in &own {
            let s = &a.statements[i];
            let mut points = vec![];
            for &(name, u) in &references[i] {
                if declares.get(name).is_some_and(|d| own.contains(d)) {
                    continue;
                }
                if u.destructures {
                    continue 'routes;
                }
                *reads.entry(name.to_owned()).or_insert(false) |= u.write;
                points.extend(through(ARMS, name, u));
            }
            text.push_str(&splice(&a.source, s.start..s.end, &points, &[]));
            if !text.ends_with([';', '}']) {
                text.push(';');
            }
        }
        let names: Vec<&str> = at
            .iter()
            .map(|&i| a.statements[i].names[0].as_str())
            .collect();
        text.push_str(&format!("return{{{}}}}}", names.join(",")));
        let module = modules
            .get_mut::<str>(route)
            .expect("a route with an arm has a module");
        module.push_str(&text);
        parses(module)?;
        for (name, written) in reads {
            *context.entry(name).or_insert(false) |= written;
        }
        moved.extend(own);
        stubs.extend(at.iter().map(|&i| (i, *route)));
    }
    if stubs.is_empty() {
        return Ok(None);
    }
    let blur = declares.contains_key("routeBlur");
    let fields = a.context_fields(&declares, &context);
    let mut out = HEAD.to_owned();
    for (i, s) in a.statements.iter().enumerate() {
        if let Some(route) = stubs.get(&i) {
            out.push_str(&format!(
                "function {0}(...a){{return regionArm({1}).{0}(...a)}}",
                s.names[0],
                crate::resource::quote(route)
            ));
            continue;
        }
        if moved.contains(&i) {
            continue;
        }
        if i + 1 == a.statements.len() {
            if blur || guarded {
                // A guarded visit can outlive a session change even without a field.
                // Capture clears the old wait before the entry listener installs the new one.
                out.push_str(&crate::routes::select_template(
                    include_str!("blur-retry.js"),
                    "field-retry",
                    blur,
                ));
            } else {
                out.push_str(concat!(
                    "function turn(...a){const o=routeTop(),v=regionTurn(...a),p=v==='CommitRefused'&&turn.error?.regionPending;",
                    "if(routeTop()!==o)regionVisit++;",
                    "if(!p)return v;",
                    "const t=++regionVisit,u=location.href,tr=traversing;regionEntry=historyEntry().key;",
                    "p.then(()=>t===regionVisit&&u===location.href&&(tr?(traversing=tr,(()=>{try{turn(...a);}finally{traversing=false;}routeRestore();})()):turn(...a)),e=>console.error(e));",
                    "return 'Deferred'}",
                    "let regionScope,regionVisit=0,regionEntry;addEventListener('popstate',()=>{const k=historyEntry().key;if(!globalThis.navigation||k!==regionEntry){regionEntry=k;regionVisit++;}});",
                ));
            }
            out.push_str(concat!(
                "const regionArms=new Map();",
                "function regionArm(name){let f=regionArms.get(name);if(!f){const m=regionLoaded.get(name);",
                "if(!m)throw{regionPending:regionModule(name)};",
            ));
            out.push_str(&format!(
                "regionArms.set(name,f=m.regionArm(regionScope??={{{fields}}}));}}return f}}"
            ));
        }
        let text = a.text(s);
        if i == turn {
            let rest = text
                .strip_prefix("function turn(")
                .ok_or("The library's turn is not one function declaration")?;
            out.push_str("function regionTurn(");
            out.push_str(rest);
        } else {
            out.push_str(text);
        }
        if !out.ends_with([';', '}']) {
            out.push(';');
        }
    }
    out.push('}');
    parses(&out)?;
    Ok(Some(out))
}

/// The routes whose module holds their view, in a publication's runtime.
#[cfg(test)]
pub(super) fn armed(runtime: &str) -> BTreeSet<String> {
    let stub = "(...a){return regionArm(\"";
    runtime
        .match_indices(stub)
        .map(|(at, _)| {
            let rest = &runtime[at + stub.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect()
}
