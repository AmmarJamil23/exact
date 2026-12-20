//! @ref LLP 1092 D9 — a gated task's gate and key are read at commits, not
//! as the clock moves: one that reads `performanceNow()`, directly, through a derive
//! or through a `fn` body, is refused (`analyze-task-gate-clock`).

use super::AnalyzeError;
use contract_syntax::inline::calls::shown;
use contract_syntax::inline::routes::collect_expr_idents;
use contract_syntax::{Component, Expr, File, FnDecl, Span, Stmt, Task, TaskKind};
use std::collections::{BTreeMap, BTreeSet};

/// Task and sequence expressions that cannot observe a moving clock.
pub(super) fn check(c: &Component, file: &File) -> Vec<AnalyzeError> {
    let fns = &file.fns;
    let mut errors = reactive_cycles(c, file);
    for t in &c.tasks {
        let delay = (t.kind == TaskKind::After && (t.gate.is_some() || t.key.is_some()))
            .then_some(&t.timer.0);
        for (what, e) in [
            ("gate", t.gate.as_ref()),
            ("key", t.key.as_ref()),
            ("delay", delay),
        ] {
            let Some(e) = e else { continue };
            let Some((at, through)) = clock_path(e, c, fns) else {
                continue;
            };
            let name = task_label(file, t);
            let (id, message) = if what == "delay" {
                ("analyze-task-delay-clock", format!(
                    "{name}'s computed `after` delay reads `performanceNow()`{through}. Use a duration from state such as `after(backoffMs, …)`. The timer measures from the commit that arms it."
                ))
            } else {
                ("analyze-task-gate-clock", format!(
                    "{name}'s {what} reads `performanceNow()`{through}. A gate is read at commits, not as the clock moves, so an `after` gated on `performanceNow()` cannot be dropped before it fires, and an `every` stops up to an interval late. Gate on state (`toast != \"\"`) and let `after(5000, …)` measure the time"
                ))
            };
            errors.push(AnalyzeError {
                id,
                message,
                span: if t.name.contains('#') { at } else { e.span() },
                related: Vec::new(),
            });
        }
    }
    // Two uses can point to one faulty declaration or to different arguments.
    let mut seen = BTreeSet::new();
    errors.retain(|e| seen.insert((e.span, e.id, e.message.clone())));
    // @ref LLP 1125 D2 — a sequence's gate and key as a task's; its `play`
    // arguments are re-read after every commit, not as the clock moves, so
    // one that reads the clock would change at commits only.
    for q in &c.sequences {
        let options = q
            .options
            .iter()
            .map(|(name, e, _)| (name.as_str(), Some(e)));
        let gates = [("gate", q.gate.as_ref()), ("key", q.key.as_ref())];
        let play = [("tracks", Some(&q.tracks))].into_iter().chain(options);
        for (what, e) in gates.into_iter().chain(play) {
            let Some(e) = e else { continue };
            let Some((_, through)) = clock_path(e, c, fns) else {
                continue;
            };
            let gate = matches!(what, "gate" | "key");
            errors.push(AnalyzeError {
                id: if gate { "analyze-task-gate-clock" } else { "analyze-sequence-clock" },
                message: if gate {
                    format!("`sequence {}`'s {what} reads `performanceNow()`{through}. A gate is read at commits, not as the clock moves; gate on state (`playing`)", q.name)
                } else {
                    format!("`sequence {}`'s `{what}` reads `performanceNow()`{through}. `play`'s arguments are re-read at commits, not as the clock moves; the runner times each step from the beat, so say where in the pattern a step falls (`beat=`), not when", q.name)
                },
                span: e.span(),
                related: Vec::new(),
            });
        }
    }
    errors
}

fn clock_path(e: &Expr, c: &Component, fns: &[FnDecl]) -> Option<(Span, String)> {
    clock(e, c, fns, &mut BTreeSet::new(), &BTreeSet::new())
}

/// Where `e` reads the clock, if it does: `performanceNow()` itself, or the first
/// derive or `fn` whose value does.
fn clock<'a>(
    e: &'a Expr,
    c: &'a Component,
    fns: &'a [FnDecl],
    seen: &mut BTreeSet<(&'static str, &'a str)>,
    bound: &BTreeSet<&'a str>,
) -> Option<(Span, String)> {
    match e {
        Expr::Call(name, args, _)
            if name == "performanceNow"
                && args.is_empty()
                && !fns.iter().any(|f| f.name == "performanceNow") =>
        {
            Some((e.span(), String::new()))
        }
        Expr::Call(name, args, _) => {
            if let Some(f) = fns.iter().find(|f| &f.name == name) {
                if seen.insert(("fn", &f.name)) {
                    let locals = f.params.iter().map(|p| p.name.as_str()).collect();
                    if clock(&f.body, c, fns, seen, &locals).is_some() {
                        return Some((e.span(), format!(" through `fn {}`", shown(name))));
                    }
                }
            }
            args.iter().find_map(|a| clock(a, c, fns, seen, bound))
        }
        Expr::Ident(name, _) if !bound.contains(name.as_str()) => {
            if seen.insert(("derive", name)) {
                if let Some(d) = c.derives.iter().find(|d| d.name == *name) {
                    // A derive's inputs belong to its declaration, not the caller's locals.
                    return clock(&d.expr, c, fns, seen, &BTreeSet::new())
                        .map(|_| (d.span, format!(" through `{}`", shown(name))));
                }
            }
            None
        }
        _ => e.scoped_operands().find_map(|(x, binds)| {
            if binds.is_empty() {
                return clock(x, c, fns, seen, bound);
            }
            let mut locals = bound.clone();
            locals.extend(binds.iter());
            clock(x, c, fns, seen, &locals)
        }),
    }
}

fn task_label(file: &File, task: &Task) -> String {
    let name = shown(&task.name);
    for c in file.components.iter().skip(1) {
        if c.tasks.iter().any(|t| t.span == task.span) {
            return format!("In `{}`, `task {name}`", c.declared_name());
        }
    }
    format!("`task {name}`")
}

/// Both change tasks and page requests depend on the free inputs of every
/// derive and resource they read. A write back into that set retriggers them.
fn reactive_cycles(c: &Component, file: &File) -> Vec<AnalyzeError> {
    let fns = &file.fns;
    let tasks: Vec<_> = c
        .tasks
        .iter()
        .filter(|t| t.kind == TaskKind::Change)
        .collect();
    if tasks.is_empty() && !c.resources.iter().any(|r| r.pages.is_some()) {
        return Vec::new();
    }
    let mut dependencies = BTreeMap::new();
    for d in &c.derives {
        let mut free = BTreeSet::new();
        collect_expr_idents(&d.expr, &mut BTreeSet::new(), &mut free);
        dependencies.insert(d.name.as_str(), free);
    }
    for r in &c.resources {
        dependencies.insert(r.name.as_str(), r.request_reads());
    }
    let inputs = |roots: &BTreeSet<String>| {
        let mut pending: Vec<_> = roots.iter().cloned().collect();
        let mut read = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if read.contains(&name) {
                continue;
            }
            if let Some(more) = dependencies.get(name.as_str()) {
                pending.extend(more.iter().cloned());
            }
            read.insert(name);
        }
        read
    };
    let mut errors = Vec::new();
    for r in &c.resources {
        let Some(pages) = &r.pages else { continue };
        if inputs(&dependencies[r.name.as_str()]).contains(&r.name) {
            errors.push(AnalyzeError {
                id: "analyze-resource-pages-cycle",
                message: format!("`{}` reads its own result or status. Base the request and gate on independent inputs and use the reply parameter in `next`.", shown(&r.name)),
                span: pages.span,
                related: Vec::new(),
            });
        }
        let mut seen = BTreeSet::new();
        let request = BTreeSet::from([pages.cursor.as_str()]);
        let mut next = BTreeSet::from([pages.page.as_str()]);
        next.extend(pages.prev.as_deref());
        if r.args
            .iter()
            .any(|e| clock(e, c, fns, &mut seen, &request).is_some())
            || r.gate
                .as_ref()
                .is_some_and(|e| clock(e, c, fns, &mut seen, &BTreeSet::new()).is_some())
            || clock(&pages.next, c, fns, &mut seen, &next).is_some()
        {
            errors.push(AnalyzeError {
                id: "analyze-resource-pages-clock",
                message: format!("the query for `{}` reads `performanceNow()`. Sample the clock into state in an action so the query stays stable between pages.", shown(&r.name)),
                span: pages.span,
                related: Vec::new(),
            });
        }
    }
    let reads: Vec<_> = tasks
        .iter()
        .map(|t| {
            let mut free = BTreeSet::new();
            for e in t.gate.iter().chain(t.key.iter()) {
                collect_expr_idents(e, &mut BTreeSet::new(), &mut free);
            }
            inputs(&free)
        })
        .collect();
    // `sends` holds the mutations a body sends. Only a send runs a mutation's refreshes and
    // `then`; assigning its result slot writes the slot and nothing more.
    fn effects<'a>(body: &'a [Stmt], out: &mut BTreeSet<&'a str>, sends: &mut BTreeSet<&'a str>) {
        for s in body {
            match s {
                Stmt::Send { target, .. } => {
                    out.insert(target);
                    sends.insert(target);
                }
                Stmt::Assign { target, .. }
                | Stmt::Refresh { target, .. }
                | Stmt::More { target, .. }
                | Stmt::Retry { target, .. } => {
                    out.insert(target);
                }
                Stmt::If {
                    then, otherwise, ..
                } => {
                    effects(then, out, sends);
                    effects(otherwise, out, sends);
                }
                Stmt::Match { some, none, .. } => {
                    effects(&some.1, out, sends);
                    effects(none, out, sends);
                }
                Stmt::MatchArms { arms, .. } => {
                    for arm in arms {
                        effects(&arm.body, out, sends);
                    }
                }
                Stmt::Call { body, .. } => effects(body, out, sends),
                Stmt::Let { .. } | Stmt::Command { .. } => {}
            }
        }
    }
    let writes: Vec<_> = tasks
        .iter()
        .map(|t| {
            let mut out = BTreeSet::new();
            let mut sends = BTreeSet::new();
            if let Some(a) = c.actions.iter().find(|a| a.name == t.timer.1) {
                effects(&a.body, &mut out, &mut sends);
            }
            let mut seen = BTreeSet::new();
            loop {
                let before = seen.len();
                for m in &c.mutations {
                    if !sends.contains(m.name.as_str()) || !seen.insert(m.name.as_str()) {
                        continue;
                    }
                    out.extend(m.refreshes.iter().map(|(n, _)| n.as_str()));
                    for (name, _) in m.continuations() {
                        if let Some(a) = c.actions.iter().find(|a| &a.name == name) {
                            effects(&a.body, &mut out, &mut sends);
                        }
                    }
                }
                if seen.len() == before {
                    break;
                }
            }
            out
        })
        .collect();
    let edges: Vec<Vec<usize>> = writes
        .iter()
        .map(|written| {
            reads
                .iter()
                .enumerate()
                .filter_map(|(i, read)| {
                    written.iter().any(|name| read.contains(*name)).then_some(i)
                })
                .collect()
        })
        .collect();
    for (start, task) in tasks.iter().enumerate() {
        let mut pending = edges[start].clone();
        let mut visited = BTreeSet::new();
        while let Some(i) = pending.pop() {
            if i == start {
                errors.push(AnalyzeError { id: "analyze-change-cycle",
                    message: format!("{} can change its own gate or key through its action or another change task. Use a derive for pure values; a change action must not write or refresh an input of its trigger", task_label(file, task)),
                    span: task.span, related: Vec::new() });
                break;
            }
            if visited.insert(i) {
                pending.extend(&edges[i]);
            }
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_timer_reports_each_fault_once_at_its_source() {
        let file = contract_syntax::parse(
            "component App:
  view:
    column:
      Clock(ms=performanceNow())
      Clock(ms=performanceNow())
component Clock(ms: number):
  state n = 0
  task refresh when performanceNow() > 0 key=n:
    after(ms + 10, tick)
  task loopBack key=n:
    change(tick)
  action tick:
    n = n + 1
  view:
    text(n.toString())
",
        )
        .unwrap();
        let checked = contract_types::check(&file, |_| false).unwrap();
        let errors = crate::check_all(&checked).unwrap_err();
        let expected = [
            (10, "loopBack"),
            (8, "refresh"),
            (4, "refresh"),
            (5, "refresh"),
        ];
        assert_eq!(errors.len(), expected.len(), "{errors:?}");
        for (e, (line, task)) in errors.iter().zip(expected) {
            assert_eq!(e.span.line, line);
            assert!(
                e.message.starts_with(&format!("In `Clock`, `task {task}`")),
                "{e:?}"
            );
        }
    }

    fn check_feed(next: &str, extra: &str) -> Vec<AnalyzeError> {
        let src = format!(
            "component App:
  state step = 1
  resource feed = fetch(cursor)
    pages cursor: number
    next (page, prev) => {next}
    limit 4
    as shape number
  {extra}
  view:
    text \"ok\"
"
        );
        let file = contract_syntax::parse(&src).unwrap();
        let checked = contract_types::check(&file, |_| false).unwrap();
        check(&checked.expanded.root, &file)
    }

    #[test]
    fn page_requests_cannot_change_their_own_identity() {
        let capture = "some(page + step)";
        let action = "action advance\n    more feed";
        assert!(check_feed(capture, action).is_empty());
        for (next, extra, id) in [
            ("some(feed.length)", action, "analyze-resource-pages-cycle"),
            ("some(size)", "derive size = feed.length", "analyze-resource-pages-cycle"),
            ("some(tick)", "derive tick = performanceNow()", "analyze-resource-pages-clock"),
            (capture, "task load key=hasMore(feed):\n    change(increase)\n  action increase\n    step = step + 1", "analyze-change-cycle"),
        ] {
            let errors = check_feed(next, extra);
            assert_eq!(errors.iter().map(|e| e.id).collect::<Vec<_>>(), [id], "{next}");
        }
    }
}
