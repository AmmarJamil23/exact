use oxc_allocator::Allocator;
use oxc_ast::{
    ast::{
        AssignmentOperator::{self, Addition, Assign},
        AssignmentTarget, BinaryOperator, Expression, Statement, UnaryOperator,
        VariableDeclarationKind::{Const, Let},
    },
    AstKind,
};
use oxc_parser::{Parser, ParserReturn};
use oxc_semantic::{NodeId, ReferenceId, ScopeId, Semantic, SemanticBuilder, SymbolId};
use oxc_span::{GetSpan, SourceType, Span};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Locals {
    pub uses_intl: bool,
    pub native_intl: Option<super::Finding>,
    pub names: HashSet<(usize, usize)>,
    // Type brackets and proven lookups end at their own closing brackets.
    pub proven_brackets: HashSet<usize>,
    pub grouped_probes: HashSet<(usize, usize)>,
    pub erased: Vec<(usize, usize)>,
}

pub(crate) enum Scope {
    Module,
    Segment,
}

/// Conservative byte-level prefilter for `intl_usage`: every identifier or property
/// inspected by `intl_usage` contains one of these ASCII substrings unless escaped with `\`.
pub(crate) fn might_use_intl(src: &str) -> bool {
    src.contains("Intl")
        || src.contains("Locale")
        || src.contains("locale")
        || src.contains("format")
        || src.as_bytes().contains(&b'\\')
}

// Plain object literals also contain colons. They need no scope analysis
// until a caller asks about a binding or a computed key. When JS parsing
// fails on a module, reuse the same arena to analyze it as TypeScript once.
pub(crate) fn parses_as_js_or_analyze_ts(src: &str) -> Option<Locals> {
    let mut allocator = Allocator::default();
    let parsed = Parser::new(&allocator, src, SourceType::mjs()).parse();
    if parsed.diagnostics.is_empty() {
        return None;
    }
    drop(parsed);
    allocator.reset();
    let mut parsed = Parser::new(&allocator, src, SourceType::ts()).parse();
    Some(build_locals(src, Scope::Module, &mut parsed))
}

// Origin segments can be incomplete JavaScript. Require a complete parse
// before exempting any reference or member site in the segment.
pub(crate) fn analyze(src: &str, scope: Scope) -> Locals {
    let mut allocator = Allocator::default();
    let mut parsed = Parser::new(&allocator, src, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() && matches!(scope, Scope::Module) {
        drop(parsed);
        allocator.reset();
        parsed = Parser::new(&allocator, src, SourceType::ts()).parse();
    }
    build_locals(src, scope, &mut parsed)
}

fn build_locals(src: &str, scope: Scope, parsed: &mut ParserReturn<'_>) -> Locals {
    if !parsed.diagnostics.is_empty() {
        return Locals::default();
    }
    // An export can refer to a declaration outside this segment. Only
    // browser names need a binding proof within the segment itself.
    if matches!(scope, Scope::Segment) {
        for statement in &mut parsed.program.body {
            if let Statement::ExportNamedDeclaration(export) = statement {
                export
                    .specifiers
                    .retain(|spec| super::is_foreign_global(&spec.local.name()));
            }
        }
    }
    let built = SemanticBuilder::new()
        .with_build_nodes(true)
        .with_check_syntax_error(true)
        .build(&parsed.program);
    if !built.diagnostics.is_empty() {
        return Locals::default();
    }
    let mut locals = Locals::default();
    if matches!(scope, Scope::Module) && might_use_intl(src) {
        intl_usage(src, &built.semantic, &mut locals);
    }
    let typed = parsed.program.source_type.is_typescript();
    let nodes = built.semantic.nodes();
    let scoping = built.semantic.scoping();
    let mut keys = None;
    let bounds = |s: Span| (s.start as usize, s.end as usize);
    let checked_name = |name: &str| name == "crypto" || super::is_foreign_global(name);
    for node in nodes.iter() {
        let parent = || nodes.parent_kind(node.id());
        let span = match node.kind() {
            AstKind::MethodDefinition(m) if !m.computed => m.key.span(),
            AstKind::TSMethodSignature(m) if !m.computed => m.key.span(),
            AstKind::ObjectProperty(p)
                if !p.computed
                    && !p.key.is_specific_id("constructor")
                    && (p.method || p.kind.is_accessor()) =>
            {
                p.key.span()
            }
            AstKind::UnaryExpression(op) if op.operator.is_typeof() => {
                let span = op.argument.without_parentheses().span();
                if span != op.argument.span() {
                    locals.grouped_probes.insert(bounds(span));
                }
                continue;
            }
            AstKind::ComputedMemberExpression(member) if matches!(scope, Scope::Module) => {
                let (numbers, names) = keys.get_or_insert_with(|| key_references(&built.semantic));
                let key = &member.expression;
                if known_name(key, names) || numeric(key, &mut |r| numbers.contains(&r), 0) {
                    locals.proven_brackets.insert(member.span.end as usize);
                }
                continue;
            }
            // A type-only declaration cannot shadow a global at runtime.
            kind if typed => {
                let end = node.span().end as usize;
                let start = match kind {
                    AstKind::TSTypeAnnotation(a) => a.span.start as usize,
                    AstKind::TSNonNullExpression(_) => end - 1,
                    AstKind::TSArrayType(_) | AstKind::TSIndexedAccessType(_) => {
                        locals.proven_brackets.insert(end);
                        continue;
                    }
                    _ => continue,
                };
                locals.erased.push((start, end));
                continue;
            }
            AstKind::BindingIdentifier(id)
                if id.name == "constructor" && matches!(parent(), AstKind::FormalParameter(_)) =>
            {
                id.span
            }
            AstKind::ExportSpecifier(spec) if spec.exported.name() == "crypto" => {
                spec.exported.span()
            }
            AstKind::BindingIdentifier(id) if checked_name(&id.name) => id.span,
            AstKind::IdentifierReference(id)
                if (checked_name(&id.name)
                    || (id.name == "constructor"
                        && matches!(parent(), AstKind::CallExpression(c) if c.callee.span() == id.span)))
                    && id
                        .reference_id
                        .get()
                        .is_some_and(|r| scoping.has_binding(r)) =>
            {
                id.span
            }
            _ => continue,
        };
        locals.names.insert(bounds(span));
    }
    locals.erased.sort_unstable();
    locals
}

fn literal_name(expr: &Expression<'_>) -> bool {
    matches!(expr.get_inner_expression(), Expression::StringLiteral(s)
        if s.value.as_str().is_some_and(|n| !super::restricted_member(n) && !locale_method(n)))
}

fn known_name(expr: &Expression<'_>, names: &HashSet<ReferenceId>) -> bool {
    match expr.get_inner_expression() {
        // No interpolation can remove the final cooked text of an untagged template.
        Expression::TemplateLiteral(t) => t
            .quasis
            .last()
            .and_then(|q| q.value.cooked?.as_str())
            .is_some_and(|suffix| {
                !super::RESTRICTED
                    .iter()
                    .chain(LOCALE_CALLS)
                    .chain(LOCALE_METHODS)
                    .chain(&["__proto__", "prototype", "Intl"])
                    .any(|name| name.ends_with(suffix))
            }),
        Expression::UnaryExpression(op) => op.operator.is_typeof(),
        Expression::ConditionalExpression(c) => {
            literal_name(&c.consequent) && literal_name(&c.alternate)
        }
        Expression::Identifier(id) => id.reference_id.get().is_some_and(|r| names.contains(&r)),
        _ => false,
    }
}

const LOCALE_CALLS: &[&str] = &["toLocaleString", "toLocaleDateString", "toLocaleTimeString"];
const LOCALE_METHODS: &[&str] = &[
    "localeCompare",
    "toLocaleLowerCase",
    "toLocaleUpperCase",
    "formatToParts",
    "formatRangeToParts",
];

fn locale_method(name: &str) -> bool {
    LOCALE_CALLS.contains(&name) || LOCALE_METHODS.contains(&name)
}

/// The manifest records possible uses. Only a runtime dependency on the
/// missing provider prevents the native app carrier from running a bundle.
fn intl_usage(src: &str, semantic: &Semantic<'_>, locals: &mut Locals) {
    let nodes = semantic.nodes();
    let scopes = semantic.scoping();
    for node in nodes.iter() {
        let parent = || {
            nodes
                .ancestor_kinds(node.id())
                .find(|kind| !matches!(kind, AstKind::ParenthesizedExpression(_)))
        };
        let symbol = match node.kind() {
            AstKind::IdentifierReference(id) if id.name == "Intl" => {
                let Some(reference) = id.reference_id.get() else {
                    continue;
                };
                let reference = scopes.get_reference(reference);
                if !reference.is_value()
                    || reference
                        .symbol_id()
                        .is_some_and(|symbol| !scopes.symbol_flags(symbol).is_ambient())
                {
                    continue;
                }
                locals.uses_intl = true;
                let parent = parent();
                if matches!(parent, Some(AstKind::UnaryExpression(op)) if op.operator == UnaryOperator::Typeof)
                {
                    continue;
                }
                let member = parent.and_then(|kind| kind.as_member_expression_kind());
                match member.and_then(|m| m.static_property_name()?.as_str()) {
                    Some(name) => format!("Intl.{name}"),
                    None => "Intl".to_owned(),
                }
            }
            kind => {
                let Some(member) = kind.as_member_expression_kind() else {
                    continue;
                };
                let Some(name) = member.static_property_name().and_then(|name| name.as_str())
                else {
                    continue;
                };
                if !locale_method(name)
                    && !(name == "Intl" && member.object().is_specific_id("globalThis"))
                {
                    continue;
                }
                locals.uses_intl = true;
                if !LOCALE_CALLS.contains(&name)
                    || !matches!(parent(), Some(AstKind::CallExpression(call))
                    if call.callee.get_inner_expression().span() == node.span())
                {
                    continue;
                }
                name.to_owned()
            }
        };
        let start = node.span().start as usize;
        locals.native_intl = Some(super::Finding {
            symbol,
            line: 1 + src.as_bytes()[..start]
                .iter()
                .filter(|&&b| b == b'\n')
                .count(),
            byte_start: start,
            byte_end: node.span().end as usize,
            in_function: nodes
                .ancestor_kinds(node.id())
                .any(|kind| kind.is_function_like()),
            shorthand_key: false,
            disposition: super::Disposition::Refused,
            reason: super::INTL_UNAVAILABLE,
        });
        break;
    }
}

fn numeric(expr: &Expression, known: &mut dyn FnMut(ReferenceId) -> bool, depth: u8) -> bool {
    if depth > 16 {
        return false;
    }
    let mut operand = |expr| numeric(expr, known, depth + 1);
    match expr.get_inner_expression() {
        // Even postfix ++ and -- return the old value after ToNumeric.
        Expression::NumericLiteral(_)
        | Expression::BigIntLiteral(_)
        | Expression::UpdateExpression(_) => true,
        Expression::AssignmentExpression(a) if a.operator == Assign => operand(&a.right),
        Expression::AssignmentExpression(a) => {
            numeric_compound(a.operator)
                || matches!(&a.left, AssignmentTarget::AssignmentTargetIdentifier(id)
                    if id.reference_id.get().is_some_and(known))
        }
        Expression::SequenceExpression(seq) => seq.expressions.last().is_some_and(operand),
        Expression::Identifier(id) => id.reference_id.get().is_some_and(known),
        Expression::UnaryExpression(u) => u.operator.is_arithmetic() || u.operator.is_bitwise(),
        Expression::BinaryExpression(binary) => match binary.operator {
            BinaryOperator::Addition => operand(&binary.left) && operand(&binary.right),
            op => op.is_arithmetic() || op.is_bitwise(),
        },
        Expression::LogicalExpression(e) => operand(&e.left) && operand(&e.right),
        Expression::ConditionalExpression(c) => operand(&c.consequent) && operand(&c.alternate),
        _ => false,
    }
}

fn numeric_compound(op: AssignmentOperator) -> bool {
    op.is_bitwise() || (op.is_arithmetic() && op != Addition)
}

fn preserves_number(
    parent: AstKind<'_>,
    initialized: bool,
    known: &mut dyn FnMut(ReferenceId) -> bool,
) -> bool {
    match parent {
        AstKind::UpdateExpression(_) => true,
        AstKind::AssignmentExpression(a) if numeric_compound(a.operator) => true,
        AstKind::AssignmentExpression(a) => {
            matches!(&a.left, AssignmentTarget::AssignmentTargetIdentifier(id)
                if a.operator == Assign || initialized || id.reference_id.get().is_some_and(&mut *known))
                && numeric(&a.right, known, 0)
        }
        _ => false,
    }
}

// An unconditional initializer or conversion proves later reads in its block.
fn initialized_at(semantic: &Semantic<'_>, id: NodeId) -> Option<(ScopeId, u32)> {
    use AstKind::*;
    let nodes = semantic.nodes();
    let write = nodes.get_node(id);
    let end = write.span().end;
    for parent in nodes.ancestors(id).take(16) {
        match parent.kind() {
            BinaryExpression(_)
            | UnaryExpression(_)
            | ParenthesizedExpression(_)
            | SequenceExpression(_)
            | VariableDeclarator(_)
            | ArrayExpression(_)
            | SpreadElement(_)
            | ExpressionStatement(_)
            | ReturnStatement(_)
            | VariableDeclaration(_) => {}
            CallExpression(call) if !call.optional => {}
            ComputedMemberExpression(m) if !m.optional => {}
            StaticMemberExpression(m) if !m.optional => {}
            IfStatement(s) if end <= s.test.span().end => {}
            WhileStatement(s) if end <= s.test.span().end => {}
            ConditionalExpression(c) if end <= c.test.span().end => {}
            LogicalExpression(e) if end <= e.left.span().end => {}
            AssignmentExpression(a) if !a.operator.is_logical() || end <= a.left.span().end => {}
            ForStatement(stmt)
                if stmt.test.as_ref().is_some_and(|t| end <= t.span().end)
                    || stmt.init.as_ref().is_some_and(|i| end <= i.span().end) =>
            {
                let scope = match nodes.parent_kind(parent.id()) {
                    BlockStatement(_) | FunctionBody(_) => parent.scope_id(),
                    _ => stmt.scope_id.get()?,
                };
                return Some((scope, end));
            }
            FunctionBody(_) | BlockStatement(_) => return Some((write.scope_id(), end)),
            _ => return None,
        }
    }
    None
}

// Index the branch by the tested binding. A shadowing name has its own symbol.
fn numeric_guard(kind: AstKind<'_>, semantic: &Semantic<'_>) -> Option<(SymbolId, NodeId)> {
    use Expression::{StringLiteral, UnaryExpression};
    let (test, yes, no) = match kind {
        AstKind::IfStatement(s) => (
            &s.test,
            Some(s.consequent.node_id()),
            s.alternate.as_ref().map(Statement::node_id),
        ),
        AstKind::ConditionalExpression(c) => (
            &c.test,
            Some(c.consequent.get_inner_expression().node_id()),
            Some(c.alternate.get_inner_expression().node_id()),
        ),
        AstKind::LogicalExpression(e) => (
            &e.left,
            e.operator.is_and().then(|| e.right.node_id()),
            e.operator.is_or().then(|| e.right.node_id()),
        ),
        _ => return None,
    };
    let Expression::BinaryExpression(test) = test.get_inner_expression() else {
        return None;
    };
    let arm = match test.operator {
        BinaryOperator::Equality | BinaryOperator::StrictEquality => yes?,
        BinaryOperator::Inequality | BinaryOperator::StrictInequality => no?,
        _ => return None,
    };
    let left = test.left.get_inner_expression();
    let right = test.right.get_inner_expression();
    match (left, right) {
        (UnaryExpression(u), StringLiteral(s)) | (StringLiteral(s), UnaryExpression(u))
            if u.operator.is_typeof() && matches!(s.value.as_str(), Some("number" | "bigint")) =>
        {
            let id = u.argument.get_identifier_reference()?.reference_id.get()?;
            Some((semantic.scoping().get_reference(id).symbol_id()?, arm))
        }
        _ => None,
    }
}

fn key_references(semantic: &Semantic<'_>) -> (HashSet<ReferenceId>, HashSet<ReferenceId>) {
    use AstKind::{FormalParameter, VariableDeclaration, VariableDeclarator};
    let nodes = semantic.nodes();
    let scopes = semantic.scoping();
    let binding = |symbol| {
        let decl = semantic.symbol_declaration(symbol);
        let (kind, init) = match (decl.kind(), nodes.parent_kind(decl.id())) {
            (VariableDeclarator(d), VariableDeclaration(v)) if !v.declare => (
                v.kind,
                d.init.as_ref().filter(|_| d.id.is_binding_identifier()),
            ),
            // Strict module parameters have no alias through arguments.
            (FormalParameter(_), _) => (Let, None),
            _ => return None,
        };
        let scope = scopes.symbol_scope_id(symbol);
        if scopes.scope_flags(scope).is_ts_module_block()
            || !scopes.symbol_redeclarations(symbol).is_empty()
        {
            return None;
        }
        Some((decl, scope, kind, init))
    };
    // Check captured locals before following aliases, regardless of declaration order.
    let mut branches: HashMap<_, HashSet<_>> = HashMap::new();
    for node in nodes.iter() {
        if let Some((symbol, arm)) = numeric_guard(node.kind(), semantic) {
            branches.entry(symbol).or_default().insert(arm);
        }
    }
    let mut guarded = HashSet::new();
    for (symbol, arms) in branches {
        let Some((_, scope, kind, _)) = binding(symbol) else {
            continue;
        };
        if scope == scopes.root_scope_id() && kind != Const {
            continue;
        }
        // A direct read allows no intervening write. A nested one must be stable.
        let stable = !kind.is_var() && !scopes.symbol_is_mutated(symbol);
        for &id in scopes.get_resolved_reference_ids(symbol) {
            let node = scopes.get_reference(id).node_id();
            if arms.contains(&node)
                || stable && nodes.ancestor_ids(node).take(16).any(|n| arms.contains(&n))
            {
                guarded.insert(id);
            }
        }
    }
    let mut numbers = guarded.clone();
    let mut names = HashSet::new();
    let mut uses = HashMap::new();
    for symbol in scopes.symbol_ids() {
        let Some((decl, scope, kind, init)) = binding(symbol) else {
            continue;
        };
        let refs = scopes.get_resolved_reference_ids(symbol);
        let writes = || {
            scopes
                .get_resolved_references(symbol)
                .filter(|r| r.is_write())
        };
        if scope == scopes.root_scope_id() {
            // A bundler may emit var for a constant. An early read can only add the key "undefined".
            if init.is_some_and(literal_name) && writes().next().is_none() {
                names.extend(refs);
            }
            if kind != Const {
                continue;
            }
        }
        let mut record = |id| {
            uses.entry(id).or_insert_with(Vec::new).push(symbol);
            true
        };
        let initialized =
            init.is_some_and(|e| numeric(e, &mut |r| numbers.contains(&r) && record(r), 0));
        if writes()
            .any(|r| !preserves_number(nodes.parent_kind(r.node_id()), initialized, &mut record))
        {
            continue;
        }
        if initialized && matches!(kind, Let | Const) {
            numbers.extend(refs);
            continue;
        }
        let mut starts = HashMap::new();
        if initialized && kind.is_var() {
            starts.extend(initialized_at(semantic, decl.id()));
        } else if kind == Let && scopes.scope_flags(scope).is_function() {
            let conversions = writes().map(|r| nodes.parent_id(r.node_id()));
            for (block, start) in conversions.filter_map(|id| initialized_at(semantic, id)) {
                let first = starts.entry(block).or_insert(start);
                *first = (*first).min(start);
            }
        }
        if starts.is_empty() {
            continue;
        }
        for &id in refs {
            let r = scopes.get_reference(id);
            let pos = nodes.get_node(r.node_id()).span().start;
            let ancestors = || scopes.scope_ancestors(r.scope_id());
            // A captured function can run before the write.
            if ancestors().find(|&s| scopes.scope_flags(s).is_function()) == Some(scope)
                && ancestors().any(|s| starts.get(&s).is_some_and(|&start| start <= pos))
            {
                numbers.insert(id);
            }
        }
    }

    // In i = j = n, both i and j depend on the same read of n.
    let mut pending: Vec<_> = uses
        .extract_if(|r, _| !numbers.contains(r))
        .flat_map(|(_, targets)| targets)
        .collect();
    let mut removed = HashSet::new();
    while let Some(symbol) = pending.pop() {
        if removed.insert(symbol) {
            // A direct check proves its read even when the binding can change.
            for id in scopes.get_resolved_reference_ids(symbol) {
                if guarded.contains(id) {
                    continue;
                }
                numbers.remove(id);
                pending.extend(uses.remove(id).into_iter().flatten());
            }
        }
    }
    (numbers, names)
}
