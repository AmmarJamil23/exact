//! Specialize only comparisons whose receiver belongs to this component (LLP 1258.003 D4).
use crate::CompileError;
use contract_syntax::{inline::reads_device, BinOp, Component, Expr, File, Node, Stmt, UnOp};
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

fn page_resource(r: &contract_syntax::ResourceDecl) -> bool {
    r.source == page::SOURCE && reads_device(r)
}

pub(super) fn select(file: &File, host: Option<&str>) -> Result<Option<File>> {
    let mut selected = None;
    for (index, component) in file.components.iter().enumerate() {
        if !component.resources.iter().any(page_resource) {
            continue;
        }
        let mut pass = Selection {
            host,
            changed: false,
            reads: BTreeSet::new(),
        };
        let mut c = component.clone();
        pass.component(&mut c)?;
        if pass.changed {
            selected.get_or_insert_with(|| file.clone()).components[index] = c;
        }
    }
    Ok(selected)
}

// Expansion hoists device facts even from children whose last use disappeared.
// Resolve uses only after imports have been merged into one component namespace.
pub(super) fn prune_children(file: &mut File) {
    let components: BTreeMap<_, _> = file.components.iter().map(|c| (&c.name, c)).collect();
    let mut live = BTreeSet::new();
    let mut pending = vec![&file.components[0]];
    while let Some(c) = pending.pop() {
        if live.insert(c.name.clone()) {
            for node in Node::walk(&c.view) {
                if let Node::Use { name, .. } = node {
                    if let Some(child) = components.get(name) {
                        pending.push(*child);
                    }
                }
            }
        }
    }
    file.components.retain(|c| live.contains(&c.name));
}

fn literal_or_fact(e: &Expr, fact: Fact) -> Fact {
    match e {
        Expr::Bool(b, _) => Fact::Test(*b),
        _ => fact,
    }
}

impl Selection<'_> {
    fn component(&mut self, c: &mut Component) -> Result<()> {
        let mut scope: Scope = c
            .resources
            .iter()
            .filter(|r| page_resource(r))
            .map(|r| (r.name.clone(), Fact::Page))
            .collect();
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
            c.resources
                .retain(|r| !page_resource(r) || self.reads.contains(&r.name));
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

    // A live read in the chosen arm must agree with its guard even before
    // hydration. Without a proven comparison the entire clone is discarded.
    fn platform(&self, expr: &mut Expr) -> Fact {
        if let Some(host) = self.host {
            *expr = Expr::Str(host.into(), expr.span());
        }
        Fact::Platform
    }

    fn expr(&mut self, e: &mut Expr, scope: &Scope) -> Result<Fact> {
        use Fact::*;
        let value = match e {
            Expr::Ident(n, _) => match scope.get(n).copied().unwrap_or(Unknown) {
                Test(value) => value,
                Platform => return Ok(self.platform(e)),
                fact => return Ok(fact),
            },
            Expr::Member(base, field, _) if field == "platform" => {
                return Ok(if self.expr(base, scope)? == Page {
                    self.platform(e)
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
                    // Do not discard an arbitrary evaluation on the left. A
                    // binding or a field of the synchronous page is total.
                    if value == and {
                        *e = *a.clone();
                        return Ok(literal_or_fact(e, left));
                    }
                    if !matches!(a.as_ref(), Expr::Bool(..) | Expr::Ident(..))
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
        out: &mut BTreeSet<(u32, u32)>,
    ) {
        for n in nodes {
            match n {
                Node::When { cond, .. } if depends(cond, inputs) => {
                    for child in n.child_lists().flat_map(Node::walk) {
                        let span = child.span();
                        out.insert((span.source_id, span.line));
                        if let Node::Element { attrs, .. } = child {
                            out.extend(attrs.iter().map(|a| (a.span.source_id, a.span.line)));
                        }
                    }
                }
                Node::Let {
                    name, value, body, ..
                } if depends(value, inputs) => {
                    let added = inputs.insert(name);
                    visit(body, inputs, out);
                    if added {
                        inputs.remove(name.as_str());
                    }
                }
                _ => {
                    for children in n.child_lists() {
                        visit(children, inputs, out);
                    }
                }
            }
        }
    }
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
        visit(&c.view, &mut inputs, &mut out);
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
