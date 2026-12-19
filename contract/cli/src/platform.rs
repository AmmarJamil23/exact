//! Specialize only comparisons whose receiver belongs to this component (LLP 1258.003 D4).
use crate::CompileError;
use contract_syntax::{
    ast_routes::RoutesDecl,
    inline::{discard_unrendered_fills, reads_device},
    BinOp, Component, Expr, File, Node, Stmt, TypeExpr, UnOp,
};
use exact_plan::page;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq)]
enum Fact {
    Page,
    Platform,
    Test(bool),
    Unknown,
}

type Scope = BTreeMap<String, Fact>;

struct Selection<'a> {
    host: Option<&'a str>,
    changed: bool,
    reads: BTreeSet<String>,
}

type Result<T> = std::result::Result<T, CompileError>;

pub(super) fn check_literals(file: &File) -> Result<()> {
    fold(file, None, &mut Vec::new()).map(drop)
}

/// The selected tree and the components whose host requirements apply.
/// The original stays intact when no comparison has a proven result.
pub(super) fn select(
    file: &File,
    host: &str,
    roots: &[String],
) -> Result<(Option<File>, BTreeSet<String>)> {
    let mut incompatible = Vec::new();
    let mut selected = fold(file, Some(host), &mut incompatible)?;
    if let Some(input) = &mut selected {
        discard_unrendered_fills(input);
    }
    let live = reachable(selected.as_ref().unwrap_or(file), roots);
    for (component, span) in incompatible {
        if live.contains(component) {
            return Err(crate::sources::name_error(
                "resources.host-fact-fields",
                format!("The platform enum excludes {host:?}. Include {host:?} or declare platform as string."),
                span,
            ));
        }
    }
    if let Some(input) = &mut selected {
        input.components.retain(|c| live.contains(&c.name));
    }
    Ok((selected, live))
}

// A resolved module or declared data source owns its name even if it is
// spelled like a reserved source. Only the built-in has a fixed answer.
fn fold<'a>(
    file: &'a File,
    host: Option<&str>,
    incompatible: &mut Vec<(&'a str, contract_syntax::Span)>,
) -> Result<Option<File>> {
    if file.modules.iter().any(|m| m.name == page::SOURCE)
        || file.sources.iter().any(|s| s.name == page::SOURCE)
    {
        return Ok(None);
    }
    let mut selected = None;
    for (index, component) in file.components.iter().enumerate() {
        let mut scope = Scope::new();
        for r in &component.resources {
            if r.source != page::SOURCE || !reads_device(r) {
                continue;
            }
            if let Some(host) = host {
                let TypeExpr::Named(name, _) = &r.shape else {
                    continue;
                };
                let Some(shape) = file.shapes.iter().find(|s| s.name == *name) else {
                    continue;
                };
                match shape
                    .fields
                    .iter()
                    .find(|f| f.name == "platform")
                    .map(|f| &f.ty)
                {
                    Some(TypeExpr::Named(t, _)) if t == "string" => {}
                    Some(TypeExpr::Enum(values, _)) => {
                        if !values.iter().any(|v| v == host) {
                            incompatible.push((&component.name, r.span));
                            continue;
                        }
                    }
                    _ => continue,
                }
            }
            scope.insert(r.name.clone(), Fact::Page);
        }
        if scope.is_empty() {
            continue;
        }
        let mut pass = Selection {
            host,
            changed: false,
            reads: BTreeSet::new(),
        };
        let mut c = component.clone();
        let mut routes = file.routes.as_ref().filter(|_| index == 0).cloned();
        pass.component(&mut c, scope, routes.as_mut())?;
        if pass.changed {
            let out = selected.get_or_insert_with(|| file.clone());
            out.components[index] = c;
            if index == 0 {
                out.routes = routes;
            }
        }
    }
    Ok(selected)
}

fn reachable(file: &File, other_roots: &[String]) -> BTreeSet<String> {
    let Some(root) = file.components.first() else {
        return BTreeSet::new();
    };
    let components: BTreeMap<_, _> = file.components.iter().map(|c| (&c.name, c)).collect();
    let mut live = BTreeSet::new();
    let mut pending = vec![root];
    pending.extend(
        other_roots
            .iter()
            .filter_map(|name| components.get(name).copied()),
    );
    if let Some(routes) = &file.routes {
        pending.extend(
            routes
                .rows
                .iter()
                .filter_map(|r| components.get(r.component.as_ref()?).copied()),
        );
        for attr in routes
            .fields
            .iter()
            .chain(routes.rows.iter().flat_map(|r| &r.fields))
        {
            if let Expr::Ident(name, _) = &attr.value {
                pending.extend(components.get(name).copied());
            }
        }
    }
    while let Some(c) = pending.pop() {
        if live.insert(c.name.clone()) {
            for node in Node::walk(&c.view) {
                if let Node::Use { name, .. } = node {
                    pending.extend(components.get(name).copied());
                }
            }
        }
    }
    live
}

fn literal_or_fact(e: &Expr, fact: Fact) -> Fact {
    match e {
        Expr::Bool(b, _) => Fact::Test(*b),
        _ => fact,
    }
}

impl Selection<'_> {
    fn component(
        &mut self,
        c: &mut Component,
        mut scope: Scope,
        routes: Option<&mut RoutesDecl>,
    ) -> Result<()> {
        let mut bodies = c.derives.clone();
        // Derives may refer to a later declaration. Only add a binding once.
        loop {
            let before = scope.len();
            for (d, original) in bodies.iter_mut().zip(&c.derives) {
                if scope.contains_key(&d.name) {
                    continue;
                }
                d.expr.clone_from(&original.expr);
                let fact = self.expr(&mut d.expr, &scope)?;
                if fact != Fact::Unknown {
                    scope.insert(d.name.clone(), fact);
                }
            }
            if scope.len() == before {
                break;
            }
        }
        // Keep a forwarded value dynamic in the caller. Otherwise ordinary
        // constant lowering in the callee can bypass its admission checks.
        for (d, folded) in c.derives.iter_mut().zip(bodies) {
            if !scope.contains_key(&d.name) {
                *d = folded;
            }
        }
        if let Some(routes) = routes {
            for row in &mut routes.rows {
                if let Some(guard) = &mut row.guard {
                    self.root(&mut guard.condition, &scope)?;
                }
                for attr in &mut row.fields {
                    self.root(&mut attr.value, &scope)?;
                }
            }
        }
        self.nodes(&mut c.view, &scope)?;
        for b in &mut c.provides {
            self.argument(&mut b.expr, &scope)?;
        }
        for a in &mut c.actions {
            let mut inner = scope.clone();
            for p in &a.params {
                inner.remove(&p.name);
            }
            for req in &mut a.requires {
                self.root(&mut req.expr, &inner)?;
            }
            self.statements(&mut a.body, inner)?;
        }
        for t in &mut c.tasks {
            let opts = t.options.iter_mut().map(|o| &mut o.1);
            for e in t
                .gate
                .iter_mut()
                .chain(&mut t.key)
                .chain([&mut t.timer.0])
                .chain(opts)
            {
                self.root(e, &scope)?;
            }
        }
        for r in &mut c.resources {
            if let Some(e) = &mut r.gate {
                self.root(e, &scope)?;
            }
            let mut inner = scope.clone();
            if let Some(each) = &mut r.each {
                self.root(&mut each.list, &scope)?;
                inner.remove(&each.item);
            }
            if let Some(pages) = &r.pages {
                inner.remove(&pages.cursor);
            }
            for e in &mut r.args {
                self.root(e, &inner)?;
            }
            self.reads.extend(r.request_reads());
        }
        for m in &c.mutations {
            self.reads
                .extend(m.refreshes.iter().map(|(name, _)| name.clone()));
        }
        if self.changed
            && c.properties.is_empty()
            && c.sequences.is_empty()
            && c.requires.is_empty()
        {
            for b in c.states.iter().chain(&c.derives) {
                if !scope.contains_key(&b.name) {
                    self.record(&b.expr);
                }
            }
            // Retain aliases that escape the comparison, including status reads.
            loop {
                let before = self.reads.len();
                for d in &c.derives {
                    if self.reads.contains(&d.name) {
                        self.record(&d.expr);
                    }
                }
                if self.reads.len() == before {
                    break;
                }
            }
            c.derives
                .retain(|d| !scope.contains_key(&d.name) || self.reads.contains(&d.name));
            c.resources.retain(|r| {
                scope.get(&r.name) != Some(&Fact::Page) || self.reads.contains(&r.name)
            });
        }
        Ok(())
    }

    fn argument(&mut self, expr: &mut Expr, scope: &Scope) -> Result<()> {
        if self.host.is_none() {
            self.expr(expr, scope)?;
        }
        self.record(expr);
        Ok(())
    }

    fn record(&mut self, expr: &Expr) {
        self.reads.extend(expr.walk().filter_map(|e| match e {
            Expr::Ident(n, _) => Some(n.clone()),
            _ => None,
        }));
    }

    fn root(&mut self, expr: &mut Expr, scope: &Scope) -> Result<Fact> {
        let fact = self.expr(expr, scope)?;
        self.record(expr);
        Ok(fact)
    }

    fn expr(&mut self, e: &mut Expr, scope: &Scope) -> Result<Fact> {
        use Fact::*;
        let value = match e {
            Expr::Ident(n, _) => match scope.get(n).copied().unwrap_or(Unknown) {
                Test(value) => value,
                fact => return Ok(fact),
            },
            Expr::Member(base, field, _) if field == "platform" => {
                return Ok(if self.expr(base, scope)? == Page {
                    Platform
                } else {
                    Unknown
                });
            }
            Expr::Binary(op @ (BinOp::Eq | BinOp::Ne), a, b, _) => {
                let literal = match (self.expr(a, scope)?, self.expr(b, scope)?) {
                    (Platform, Platform) => return Ok(Unknown),
                    (Platform, _) => b,
                    (_, Platform) => a,
                    _ => return Ok(Unknown),
                };
                let Expr::Str(word, span) = literal.as_ref() else {
                    return Ok(Unknown);
                };
                if !page::PLATFORMS.contains(&word.as_str()) {
                    return Err(contract_types::TypeError::new(
                        "type-page-platform",
                        format!(
                            "Unknown page platform {word:?}. Compare with one of {}.",
                            page::PLATFORMS.join(", ")
                        ),
                        *span,
                    )
                    .into());
                }
                let Some(host) = self.host else {
                    return Ok(Unknown);
                };
                self.changed = true;
                (word == host) == (*op == BinOp::Eq)
            }
            Expr::Unary(UnOp::Not, operand, _) => {
                let Test(value) = self.expr(operand, scope)? else {
                    return Ok(Unknown);
                };
                !value
            }
            Expr::Binary(op @ (BinOp::And | BinOp::Or), a, b, _) => {
                let left = self.expr(a, scope)?;
                let right = self.expr(b, scope)?;
                let and = *op == BinOp::And;
                if let Test(value) = left {
                    if value == and {
                        *e = *b.clone();
                        return Ok(literal_or_fact(e, right));
                    }
                    value
                } else if let Test(value) = right {
                    // A local read may evaluate a trapping view binding.
                    if value == and {
                        *e = *a.clone();
                        return Ok(literal_or_fact(e, left));
                    }
                    if !matches!(a.as_ref(), Expr::Bool(..))
                        && !matches!(a.as_ref(), Expr::Member(base, ..) if matches!(base.as_ref(), Expr::Ident(n, _) if scope.get(n) == Some(&Page)))
                    {
                        return Ok(Unknown);
                    }
                    value
                } else {
                    return Ok(Unknown);
                }
            }
            Expr::Ternary(cond, yes, no, _) => {
                let test = self.expr(cond, scope)?;
                let a = self.expr(yes, scope)?;
                let b = self.expr(no, scope)?;
                let Test(value) = test else {
                    return Ok(Unknown);
                };
                *e = if value { *yes.clone() } else { *no.clone() };
                return Ok(literal_or_fact(e, if value { a } else { b }));
            }
            _ => {
                for (child, binds) in e.scoped_operands_mut() {
                    if binds.is_empty() {
                        self.expr(child, scope)?;
                    } else {
                        let mut inner = scope.clone();
                        for n in binds.iter() {
                            inner.remove(n);
                        }
                        self.expr(child, &inner)?;
                    }
                }
                return Ok(Unknown);
            }
        };
        *e = Expr::Bool(value, e.span());
        Ok(Test(value))
    }

    fn nodes(&mut self, nodes: &mut Vec<Node>, scope: &Scope) -> Result<()> {
        for mut node in std::mem::take(nodes) {
            match &mut node {
                Node::When {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    if let Fact::Test(value) = self.expr(cond, scope)? {
                        let selected = if value { then } else { otherwise };
                        self.nodes(selected, scope)?;
                        nodes.append(selected);
                        continue;
                    }
                    self.record(cond);
                    self.nodes(then, scope)?;
                    self.nodes(otherwise, scope)?;
                }
                Node::Let {
                    name, value, body, ..
                } => {
                    let mut inner = scope.clone();
                    let mut folded = value.clone();
                    let fact = self.expr(&mut folded, scope)?;
                    inner.insert(name.clone(), fact);
                    self.nodes(body, &inner)?;
                    if fact == Fact::Unknown {
                        *value = folded;
                    } else if !Node::walk(body)
                        .flat_map(Node::exprs)
                        .flat_map(Expr::walk)
                        .any(|part| matches!(part, Expr::Ident(n, _) if n == name))
                    {
                        nodes.append(body);
                        continue;
                    }
                    self.record(value);
                }
                Node::Each {
                    var,
                    index,
                    list,
                    key,
                    body,
                    ..
                } => {
                    self.root(list, scope)?;
                    let mut inner = scope.clone();
                    inner.remove(var);
                    if let Some(n) = index {
                        inner.remove(n);
                    }
                    self.root(key, &inner)?;
                    self.nodes(body, &inner)?;
                }
                Node::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.root(subject, scope)?;
                    let mut inner = scope.clone();
                    inner.remove(&some.0);
                    self.nodes(&mut some.1, &inner)?;
                    self.nodes(none, scope)?;
                }
                Node::MatchArms {
                    subject,
                    outcome,
                    arms,
                    ..
                } => {
                    self.root(subject, scope)?;
                    if let Some(gate) = outcome.as_mut().and_then(|o| o.gate.as_mut()) {
                        self.root(gate, scope)?;
                    }
                    for arm in arms {
                        let mut inner = scope.clone();
                        for n in arm.pattern.bindings() {
                            inner.remove(n);
                        }
                        self.nodes(&mut arm.body, &inner)?;
                    }
                }
                Node::Element {
                    positional,
                    attrs,
                    children,
                    ..
                } => {
                    for e in positional {
                        self.root(e, scope)?;
                    }
                    self.attrs(attrs, children, scope)?;
                }
                Node::Section {
                    attrs, when, body, ..
                } => {
                    if let Some(e) = when {
                        self.root(e, scope)?;
                    }
                    self.attrs(attrs, body, scope)?;
                }
                Node::Use { args, children, .. } => {
                    for a in args {
                        self.argument(&mut a.value, scope)?;
                    }
                    self.nodes(children, scope)?;
                }
                Node::WithStyle { attrs, body, .. } => self.attrs(attrs, body, scope)?,
                Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
            }
            nodes.push(node);
        }
        Ok(())
    }

    fn attrs(
        &mut self,
        attrs: &mut [contract_syntax::Attr],
        body: &mut Vec<Node>,
        scope: &Scope,
    ) -> Result<()> {
        for attr in attrs {
            self.root(&mut attr.value, scope)?;
        }
        self.nodes(body, scope)
    }

    fn statements(&mut self, body: &mut [Stmt], mut scope: Scope) -> Result<()> {
        for stmt in body {
            match stmt {
                Stmt::Let { name, expr, .. } => {
                    let fact = self.root(expr, &scope)?;
                    scope.insert(name.clone(), fact);
                }
                Stmt::Assign { expr, .. } => {
                    self.root(expr, &scope)?;
                }
                Stmt::Command { args, .. } | Stmt::Send { args, .. } | Stmt::Call { args, .. } => {
                    for arg in args {
                        self.root(arg, &scope)?;
                    }
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    self.root(cond, &scope)?;
                    self.statements(then, scope.clone())?;
                    self.statements(otherwise, scope.clone())?;
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.root(subject, &scope)?;
                    let mut inner = scope.clone();
                    inner.remove(&some.0);
                    self.statements(&mut some.1, inner)?;
                    self.statements(none, scope.clone())?;
                }
                Stmt::MatchArms {
                    subject,
                    arms,
                    outcome,
                    ..
                } => {
                    self.root(subject, &scope)?;
                    if let Some(gate) = outcome.as_mut().and_then(|o| o.gate.as_mut()) {
                        self.root(gate, &scope)?;
                    }
                    for arm in arms {
                        let mut inner = scope.clone();
                        for n in arm.pattern.bindings() {
                            inner.remove(n);
                        }
                        self.statements(&mut arm.body, inner)?;
                    }
                }
                Stmt::Refresh { target, .. }
                | Stmt::More { target, .. }
                | Stmt::Retry { target, .. } => {
                    self.reads.insert(target.clone());
                }
            }
        }
        Ok(())
    }
}

/// Locations under a condition supplied by a caller. Keep this information
/// before inlining replaces props and injections with their arguments.
pub(super) fn forwarded(file: &File) -> BTreeSet<(u32, u32)> {
    fn depends(expr: &Expr, names: &BTreeSet<&str>) -> bool {
        expr.walk()
            .any(|part| matches!(part, Expr::Ident(n, _) if names.contains(n.as_str())))
    }
    fn visit<'a>(
        nodes: &'a [Node],
        inputs: &mut BTreeSet<&'a str>,
        guarded: bool,
        calls: &mut BTreeSet<&'a str>,
        out: &mut BTreeSet<(u32, u32)>,
    ) {
        for n in nodes {
            if guarded {
                let span = n.span();
                out.insert((span.source_id, span.line));
                match n {
                    Node::Element { attrs, .. } => {
                        out.extend(attrs.iter().map(|a| (a.span.source_id, a.span.line)))
                    }
                    Node::Use { name, .. } => {
                        calls.insert(name);
                    }
                    _ => {}
                }
            }
            let guarded = guarded || matches!(n, Node::When { cond, .. } if depends(cond, inputs));
            let binding = match n {
                Node::Let { name, value, .. } if depends(value, inputs) && inputs.insert(name) => {
                    Some(name)
                }
                _ => None,
            };
            for children in n.child_lists() {
                visit(children, inputs, guarded, calls, out);
            }
            if let Some(name) = binding {
                inputs.remove(name.as_str());
            }
        }
    }
    let mut calls = BTreeSet::new();
    let mut out = BTreeSet::new();
    for c in &file.components {
        let mut inputs: BTreeSet<_> = c
            .props
            .iter()
            .chain(&c.injects)
            .map(|p| p.name.as_str())
            .collect();
        if inputs.is_empty() {
            continue;
        }
        loop {
            let before = inputs.len();
            for d in &c.derives {
                if depends(&d.expr, &inputs) {
                    inputs.insert(&d.name);
                }
            }
            if inputs.len() == before {
                break;
            }
        }
        visit(&c.view, &mut inputs, false, &mut calls, &mut out);
    }
    let mut seen = BTreeSet::new();
    while let Some(name) = calls.pop_first() {
        if seen.insert(name) {
            if let Some(c) = file.components.iter().find(|c| c.name == name) {
                visit(&c.view, &mut BTreeSet::new(), true, &mut calls, &mut out);
            }
        }
    }
    out
}

impl crate::SourceMap {
    /// Explain why a host must support both arms at this authored location.
    pub fn platform_hint(&self, file: &str, line: usize) -> Option<&'static str> {
        let (_, sources) = self.parts();
        let forwarded = sources.forwarded.iter().any(|&(id, at)| {
            at as usize == line
                && sources
                    .paths()
                    .get(id as usize)
                    .is_some_and(|p| p.ends_with(file))
        });
        forwarded.then_some(" The condition depends on a prop or injection and was not proven false for this host. Compare page.platform locally using this component's own exactPage() resource.")
    }
}
