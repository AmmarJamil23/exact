//! LLP 1215.004 D3. Exercise the grouped drop boundary on both shipping targets.
use super::{finding, run, Verdict};
use contract_lower::vocab;
use contract_syntax::grammar_table::KNOWN_UNITS;
use contract_syntax::lex_raw::{scan_raw, RawKind};
use contract_syntax::Span;
use std::collections::{BTreeMap, BTreeSet, HashSet};

const APP: &str = r#"component App:
  state rows = ["A", "B"]
  action drop(key: string, before: string?):
    rows = [key]
  view:
"#;

fn check(cases: Vec<(String, bool)>) {
    std::thread::scope(|scope| {
        for batch in cases.chunks(cases.len().div_ceil(8)) {
            scope.spawn(move || {
                let mut errors = 0;
                for (src, expected) in batch {
                    for cmd in ["exact check ios", "exact check web"] {
                        let out = run(
                            cmd,
                            &[
                                ("app.contract", src.as_bytes()),
                                (
                                    "app.json",
                                    br#"{"app":{"name":"Rows","id":"dev.exact.rows"}}"#,
                                ),
                            ],
                        )
                        .0;
                        let ok = if *expected {
                            out.verdict == Verdict::Pass
                        } else {
                            out.verdict == Verdict::Findings
                                && finding(&out, "[lower-reorder-collection]")
                                    .and_then(|f| f.range.as_ref())
                                    .is_some_and(|r| Some(r.start) == src.find("reorderdrop"))
                        };
                        if !ok {
                            errors += 1;
                            eprintln!(
                                "{cmd}, expected {expected}, got {:?} {:?}\n{src}",
                                out.verdict, out.findings
                            );
                        }
                    }
                }
                assert_eq!(errors, 0);
            });
        }
    });
}

fn ids() -> impl Iterator<Item = (String, String)> {
    KNOWN_UNITS
        .iter()
        .map(|u| (format!("44{u}"), format!("44.0{u}")))
        .chain([("44%".into(), "44%".into()), ("#abc".into(), "#abc".into())])
}

fn literal_edits(token: &str) -> Vec<String> {
    let mut edits = vec![format!("({token})")];
    if token.parse::<f64>().is_ok() {
        let negative = format!("-{token}");
        edits.push(format!("-({negative})"));
        edits.push(negative);
    } else if let Some(text) = token.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        edits.push(format!("`{text}`"));
        edits.extend(ids().filter(|(id, _)| id == text).map(|(_, value)| value));
    }
    edits
}

#[test]
fn grouped_reorder_lexical_boundary() {
    let mut cases = BTreeSet::new();
    let tags: BTreeSet<_> = vocab::tags().into_iter().map(|(name, _)| name).collect();
    for (case, (id, _)) in ids().enumerate() {
        let view = format!(
            r#"    list id="{id}" height=460 listStyle="grouped" reorderdrop=drop:
      section:
        for x in rows key=x:
          row height=60:
            box reorderFor="{id}" width=44 height=44 touch-action="none":
              image "symbol:reorder" width=18 height=18
            text x
"#
        );
        cases.insert((format!("{APP}{view}"), true));
        for tok in scan_raw(&view) {
            let start = tok.start as usize;
            let end = tok.end as usize;
            if matches!(tok.kind, RawKind::Number | RawKind::Str) {
                for replacement in literal_edits(tok.text(&view)) {
                    if case == 0 || tok.text(&view).trim_matches('"') == id {
                        let mut mutant = view.clone();
                        mutant.replace_range(start..end, &replacement);
                        cases.insert((format!("{APP}{mutant}"), false));
                    }
                }
            }
            if case == 0
                && tags.contains(tok.text(&view))
                && view[..start].rsplit('\n').next().unwrap().trim().is_empty()
            {
                for a in vocab::COMPILE_ATTRS {
                    let Some(example) = a
                        .accepts
                        .split('`')
                        .nth(1)
                        .filter(|s| s.starts_with(a.name) && s.contains('='))
                    else {
                        continue;
                    };
                    let mut mutant = view.clone();
                    mutant.insert_str(end, &format!(" {example}"));
                    let app = if a.name == contract_syntax::anatomy::PART {
                        let part = example.split('"').nth(1).unwrap();
                        APP.replace("  view:", &format!("  parts:\n    {part}: paint\n  view:"))
                    } else {
                        APP.to_owned()
                    };
                    cases.insert((app + &mutant, false));
                }
            }
        }
    }
    let short = render(
        &[
            (0, List),
            (1, Section),
            (2, Each),
            (3, Row),
            (4, Grip),
            (4, Text),
        ],
        0,
        None,
    );
    let continued = short
        .replace(" height=460", "\n      height=460")
        .replace("drop:", "drop");
    cases.insert((continued.clone(), true));
    cases.insert((continued.replace("460", "(460)"), false));
    let typed = short.replace("state rows =", "state rows: string[4] =");
    cases.insert((typed.clone(), true));
    let finite = format!(
        "enum Item = *\"A\" | \"B\"\n{}",
        typed
            .replace("string[4]", "Item[]")
            .replace("rows = [key]", "rows = []")
    );
    cases.insert((finite, false));
    eprintln!("{} lexical programs", cases.len());
    check(cases.into_iter().collect());
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Column,
    List,
    Section,
    Header,
    Fixed,
    Text,
    Each,
    Row,
    Grip,
    Icon,
}
use Role::*;
type Shape = Vec<(usize, Role)>;

// Transcribe D3 as a finite product. Each line stands for all of its spellings.
// Substitution cannot change indentation. Only a change of role can change the
// set of legal neighbours, so check those transitions in every enclosing shape.
fn shapes(rows: usize) -> HashSet<Shape> {
    let mut fixed = vec![vec![]];
    let mut level = fixed.clone();
    for _ in 0..2 {
        let mut next = vec![];
        for prefix in &level {
            for header in [false, true] {
                let mut section = prefix.clone();
                section.push((1, Section));
                if header {
                    section.extend([(2, Header), (3, Text)]);
                }
                for _ in 1..=rows {
                    section.extend([(2, Fixed), (3, Text)]);
                    next.push(section.clone());
                }
            }
        }
        fixed.extend(next.iter().cloned());
        level = next;
    }
    let mut shapes = HashSet::new();
    for before in &fixed {
        for after in &fixed {
            for header in [false, true] {
                for icon in [false, true] {
                    let mut list = vec![(0, List)];
                    list.extend(before);
                    list.push((1, Section));
                    if header {
                        list.extend([(2, Header), (3, Text)]);
                    }
                    list.extend([(2, Each), (3, Row), (4, Grip)]);
                    if icon {
                        list.push((5, Icon));
                    }
                    list.push((4, Text));
                    list.extend(after);
                    shapes.insert(list.clone());
                    let mut column = vec![(0, Column)];
                    column.extend(list.iter().map(|(d, r)| (d + 1, *r)));
                    shapes.insert(column.clone());
                    let mut leading = column.clone();
                    leading.insert(1, (1, Text));
                    shapes.insert(leading);
                    column.push((1, Text));
                    shapes.insert(column);
                }
            }
        }
    }
    shapes
}

fn spellings(role: Role) -> Vec<String> {
    let single = |s: &str| vec![s.to_owned()];
    match role {
        Column => single("column:"),
        Section => single("section:"),
        Header => single("header:"),
        Fixed => single("row:"),
        Text => vec!["text \"ok\"".into(), "text \"ok\" testId=\"title\"".into()],
        Each => ["", ", i"]
            .map(|i| format!("for x{i} in rows key=x:"))
            .into(),
        List => ["grouped", "inset-grouped"]
            .map(|s| format!("list id=\"44px\" height=460 listStyle=\"{s}\" reorderdrop=drop:"))
            .into(),
        Row => single("row height=60:"),
        Grip => (0..8)
            .map(|bits| {
                let mut s =
                    "box reorderFor=\"44px\" width=44 height=44 touch-action=\"none\"".to_owned();
                for (bit, attr) in [" aria-label=x", " aria-disabled=false", " testId=\"grip\""]
                    .iter()
                    .enumerate()
                {
                    if bits & (1 << bit) != 0 {
                        s.push_str(attr)
                    }
                }
                s
            })
            .collect(),
        Icon => single("image \"symbol:reorder\" width=18 height=18"),
    }
}

fn render(shape: &[(usize, Role)], choices: usize, change: Option<(usize, &str)>) -> String {
    let mut src = APP.to_owned();
    let mut bits = choices;
    for (i, &(depth, role)) in shape.iter().enumerate() {
        src.push_str(&"  ".repeat(2 + depth));
        let forms = spellings(role);
        let mut line = forms[bits % forms.len()].replace("title", &format!("title{i}"));
        bits /= forms.len();
        if role == Grip && shape[i + 1].1 == Icon {
            line.push(':')
        }
        if let Some((_, edit)) = change.filter(|(at, _)| *at == i) {
            src.push_str(edit);
        } else {
            src.push_str(&line);
        }
        src.push('\n');
    }
    src
}

#[test]
fn grouped_reorder_bounded_views() {
    let mut all: Vec<_> = shapes(2).into_iter().collect();
    all.sort();
    assert_eq!(all.len(), 7056);
    let mut cases = BTreeSet::new();
    let mut product = 0;
    for (i, shape) in all.iter().enumerate() {
        // An optional field only affects its own line. Check every spelling
        // at every position in the sequence, then take their Cartesian product.
        let mut variants = 1;
        for &(_, role) in shape {
            let forms = spellings(role);
            for choice in 1..forms.len() {
                source_gate(&render(shape, variants * choice, None), true);
            }
            variants *= forms.len();
        }
        product += variants;
        cases.insert((render(shape, i, None), true));
    }
    assert_eq!(product, 271_063_296);
    let keyed = all
        .iter()
        .find(|s| {
            s.len() == 9 && s[0].1 == List && s[2].1 == Header && s[6].1 == Grip && s[7].1 == Icon
        })
        .unwrap();
    let variants = keyed.iter().map(|(_, r)| spellings(*r).len()).product();
    for choice in 0..variants {
        cases.insert((render(keyed, choice, None), true));
    }
    eprintln!("{product} bounded sentences, {} target pairs", cases.len());
    check(cases.into_iter().collect());
}

// The expression nonterminals belong to Contract. D3 sees their nonempty
// token ranges. Check literal terminals independently, without reading an AST.
fn classify(source: &str) -> Option<Role> {
    let raw = scan_raw(source);
    let mut tokens: Vec<_> = raw
        .iter()
        .filter(|t| !t.is_trivia())
        .map(|t| t.text(source))
        .collect();
    if tokens.last() == Some(&":") {
        tokens.pop();
    }
    if tokens.contains(&"/-") {
        return None;
    }
    let (tag, tail) = tokens.split_first()?;
    if *tag == "for" {
        let ident = |s: &str| matches!(scan_raw(s).as_slice(), [t] if t.kind == RawKind::Ident);
        let (name, expr) = match tail {
            [x, "in", e @ ..] => (x, e),
            [x, ",", i, "in", e @ ..] if ident(i) => (x, e),
            _ => return None,
        };
        return matches!(expr, [values @ .., "key", "=", key] if ident(name) && key == name && !values.is_empty() && !values.contains(&"=")).then_some(Each);
    }
    let mut args = tail;
    let mut fields = BTreeMap::new();
    while let Some(eq) = args.iter().rposition(|&t| t == "=") {
        let name = *args.get(eq.checked_sub(1)?)?;
        let value = &args[eq + 1..];
        if value.is_empty() || fields.insert(name, value).is_some() {
            return None;
        }
        args = &args[..eq - 1];
    }
    let has = |key| fields.contains_key(key);
    let value = |key| fields.get(key).copied().unwrap_or_default();
    let number = |key| match value(key) {
        [n] if matches!(scan_raw(n).as_slice(),[t] if t.kind == RawKind::Number) => {
            n.parse::<f64>().ok()
        }
        _ => None,
    };
    let square = |n| number("width") == Some(n) && number("height") == Some(n);
    let height = number("height").is_some_and(|n| n >= 44.);
    let id = ["\"44px\""];
    match (*tag, args, fields.len()) {
        ("column", [], 0) => Some(Column),
        ("section", [], 0) => Some(Section),
        ("header", [], 0) => Some(Header),
        ("row", [], 0) => Some(Fixed),
        ("row", [], 1) if height => Some(Row),
        ("text", [_, ..], n) if n == usize::from(has("testId")) => Some(Text),
        ("image", ["\"symbol:reorder\""], 2) if square(18.) => Some(Icon),
        ("list", [], 4)
            if height
                && value("id") == id
                && has("reorderdrop")
                && matches!(value("listStyle"), ["\"grouped\"" | "\"inset-grouped\""]) =>
        {
            Some(List)
        }
        ("box", [], n)
            if square(44.)
                && value("reorderFor") == id
                && value("touch-action") == ["\"none\""]
                && n == 4 + ["aria-label", "aria-disabled", "testId"]
                    .iter()
                    .filter(|name| has(**name))
                    .count() =>
        {
            Some(Grip)
        }
        _ => None,
    }
}

fn alphabet() -> BTreeSet<String> {
    use contract_syntax::grammar_table::{KEYWORDS, PART_PSEUDOS, STATE_PSEUDOS};
    let mut words: BTreeSet<_> = vocab::tags()
        .into_iter()
        .map(|(n, _)| n)
        .chain(vocab::html_tags().into_iter().map(|(n, _)| n))
        .chain(
            KEYWORDS
                .iter()
                .chain(PART_PSEUDOS)
                .chain(STATE_PSEUDOS)
                .copied(),
        )
        .map(String::from)
        .collect();
    for name in vocab::attrs()
        .into_iter()
        .map(|(n, _)| n)
        .chain(vocab::COMPILE_ATTRS.iter().map(|a| a.name))
        .chain(vocab::CONTEXTUAL.iter().map(|(n, _)| *n))
        .chain(vocab::renamed().into_iter().map(|(n, _)| n))
        .chain(contract_lower::tags::HEAD_FIELDS.iter().copied())
    {
        words.insert(name.into());
        words.insert(format!("{name}=\"surface\""));
    }
    for (id, raw) in ids() {
        words.insert(raw);
        words.insert(format!("\"{id}\""));
    }
    for token in [
        "0",
        "18",
        "44",
        "60",
        "460",
        "\"grouped\"",
        "\"inset-grouped\"",
        "\"none\"",
        "\"symbol:reorder\"",
        "\"\"",
        "\" \"",
    ] {
        words.insert(token.into());
        words.extend(literal_edits(token));
    }
    words.insert("/-".into());
    words
}

// Both targets use this gate before either reads the plan. When an edit
// removes the handler there is no diagnostic site and no D3 admission.
fn source_gate(src: &str, expected: bool) {
    let (tokens, raw, errors) = contract_syntax::Lexer::tokenize_with_raw(src, Span::point(1, 1));
    let site = |name: &str| {
        tokens.iter().find_map(|t| match &t.kind {
            contract_syntax::TokenKind::Ident(s) if s == name => Some(t.span),
            _ => None,
        })
    };
    let views = contract_syntax::section_views(&tokens, &raw);
    let (Some(list), Some(drop)) = (site("list"), site("reorderdrop")) else {
        assert!(!expected && views.is_empty(), "{src}");
        return;
    };
    let result = contract_lower::check_section_view(&views, list, drop);
    assert_eq!(
        result.is_ok() && errors.is_empty(),
        expected,
        "{src}\n{result:?}"
    );
    if let Err(e) = result {
        assert_eq!((e.id, e.span), ("lower-reorder-collection", drop));
    }
}

fn edits(line: &str, words: &BTreeSet<String>, mut check: impl FnMut(&str)) {
    let mut end = 0;
    for tok in scan_raw(line).into_iter().filter(|t| !t.is_trivia()) {
        let (prefix, rest) = line.split_at(tok.start as usize);
        end = tok.end as usize;
        let suffix = &line[end..];
        check(&format!("{prefix} {suffix}"));
        for word in words {
            check(&format!("{prefix} {word} {suffix}"));
            check(&format!("{prefix} {word} {rest}"));
        }
    }
    for word in words {
        check(&format!("{} {word}", &line[..end]));
    }
}

#[test]
fn grouped_reorder_single_edits() {
    // Changing a header to a row can produce a third fixed row.
    let language = shapes(3);
    let shapes = shapes(2);
    let alphabet = alphabet();
    let mut contexts = BTreeMap::new();
    for shape in &shapes {
        for (i, &(_, role)) in shape.iter().enumerate() {
            for mut form in spellings(role) {
                if role == Grip && shape[i + 1].1 == Icon {
                    form.push(':')
                }
                let ctx = contexts.entry((role, form)).or_insert((shape, i));
                if (shape.len(), shape) < (ctx.0.len(), ctx.0) {
                    *ctx = (shape, i);
                }
            }
        }
    }
    let jobs: Vec<_> = contexts.into_iter().collect();
    let results = std::thread::scope(|scope| {
        let mut threads = Vec::new();
        for chunk in jobs.chunks(jobs.len().div_ceil(8)) {
            let (language, alphabet) = (&language, &alphabet);
            threads.push(scope.spawn(move || {
                let mut changes = BTreeMap::new();
                let mut count = 0usize;
                for ((role, form), (shape, i)) in chunk {
                    assert_eq!(classify(form), Some(*role));
                    let src = render(shape, 0, Some((*i, "@")));
                    let (prefix, suffix) = src.split_once('@').unwrap();
                    edits(form, alphabet, |line| {
                        count += 1;
                        let changed = classify(line);
                        let ok = match changed {
                            None => false,
                            Some(new) if new == *role => true,
                            Some(new) => {
                                changes
                                    .entry((*role, new))
                                    .or_insert_with(|| line.to_owned());
                                let mut other = (*shape).clone();
                                other[*i].1 = new;
                                language.contains(&other)
                            }
                        };
                        source_gate(&format!("{prefix}{}{suffix}", line.trim()), ok);
                    });
                }
                (count, changes)
            }));
        }
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    let edits = results.iter().map(|x| x.0).sum::<usize>();
    let changes: BTreeMap<_, _> = results.into_iter().flat_map(|x| x.1).collect();
    let mut moves = 0;
    for shape in &shapes {
        for (i, &(_, from)) in shape.iter().enumerate() {
            for (&(old, new), line) in &changes {
                if old == from {
                    let mut other = shape.clone();
                    other[i].1 = new;
                    source_gate(
                        &render(shape, 0, Some((i, line.trim()))),
                        language.contains(&other),
                    );
                    moves += 1;
                }
            }
        }
    }
    eprintln!(
        "{} edits per substitution, {edits} lexical edits, {moves} role changes",
        alphabet.len()
    );
}

#[test]
fn grouped_reorder_attribute_insertions() {
    let mut cases = BTreeSet::new();
    let shape = [
        (0, List),
        (1, Section),
        (2, Header),
        (3, Text),
        (2, Fixed),
        (3, Text),
        (1, Section),
        (2, Each),
        (3, Row),
        (4, Grip),
        (5, Icon),
        (4, Text),
    ];
    // At the two targets exercise every style and ordinary property once
    // per inner production. Event payloads, canvas actions and app hatches
    // need their own declarations and are covered by the token edits above.
    let mut seen = HashSet::new();
    for (i, &(_, role)) in shape.iter().enumerate() {
        if matches!(role, Each | List) || !seen.insert(role) {
            continue;
        }
        let form = spellings(role).remove(0);
        let fields = form.trim_end_matches(':');
        for (name, target) in vocab::attrs() {
            if matches!(target, contract_lower::tags::AttrTarget::Handler(_))
                || matches!(name, "action" | "hatch")
                || fields.contains(&format!(" {name}="))
            {
                continue;
            }
            let value = if name == "aria-disabled" {
                "false"
            } else {
                r#""surface""#
            };
            let suffix = if matches!(role, Icon | Text) { "" } else { ":" };
            let edit = format!("{fields} {name}={value}{suffix}");
            let ok = classify(&edit) == Some(role);
            cases.insert((render(&shape, 0, Some((i, &edit))), ok));
        }
    }
    eprintln!("{} attribute insertions", cases.len());
    check(cases.into_iter().collect());
}
