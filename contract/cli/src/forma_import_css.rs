//! @ref LLP 1153 D6.2 — `contract forma import css <stylesheet> [--app <dir>]`:
//! a stylesheet's custom properties as tokens of the app's design, written
//! in its `theme` block between `// forma:import <file>` and
//! `// forma:end`. A later import of the same file rewrites that block and
//! nothing else, so an edited stylesheet is imported again rather than
//! translated by hand; the author's tokens outside the markers stay as
//! written. With no design, `app.forma` is written.
//!
//! What it translates: each `--name: value` on `:root` is the token `name`,
//! of the kind the evaluator infers; a redeclaration under
//! `@media (prefers-color-scheme: dark)` makes the two a `light-dark()`, which
//! is what that query means, and a colour without one is marked
//! `scheme=fixed`, one colour in both schemes as CSS has it; `--a: var(--b)`
//! is a reference to the token `b`. Each scheme's value is the declaration that wins it, as CSS's cascade
//! picks one. Everything else is refused by name: a scope the page switches
//! (`.dark`, `[data-theme="dark"]`), which is an app axis the author declares;
//! a value composed around a `var()`; a value the evaluator, or the compiler
//! after it, refuses; a token already declared outside the markers. Every
//! declaration and the resulting design are checked before touching disk: if
//! any declaration is refused, or the design is refused outside the markers (a
//! token of the author's naming one the stylesheet no longer declares), nothing
//! is written—leaving an existing design file unchanged and creating none if
//! absent—and the import exits 1 after naming every refusal. When any
//! declaration is refused by scope, one fixed sentence after the refusals names
//! the scoped-theme importers.

use exact_forma::import::css_read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: contract forma import css <stylesheet> [--app <app dir>]";

const END: &str = "// forma:end";

/// One token the stylesheet declares: its name, its value as the design
/// writes it, what was dropped from it, and whether it is marked
/// `scheme=fixed`: a value of its own, not a reference, that no dark
/// redeclaration changes, which is one colour in both schemes in CSS.
struct Token {
    name: String,
    value: String,
    note: Option<&'static str>,
    fixed: bool,
}

pub fn run(args: &[String]) -> ExitCode {
    ExitCode::from(run_code(args))
}

fn run_code(args: &[String]) -> u8 {
    let (mut source, mut app) = (None, None);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--app" if i + 1 < args.len() => {
                app = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            word if !word.starts_with('-') && source.is_none() => {
                source = Some(PathBuf::from(word));
                i += 1;
            }
            _ => {
                eprintln!("{USAGE}");
                return 2;
            }
        }
    }
    let Some(source) = source else {
        eprintln!("{USAGE}");
        return 2;
    };
    let css = match std::fs::read_to_string(&source) {
        Ok(css) => css,
        Err(e) => {
            eprintln!("contract forma import css: {}: {e}", source.display());
            return 2;
        }
    };
    let app = app.unwrap_or_else(|| PathBuf::from("."));
    if crate::forma::refuse_input(&app) {
        return 2;
    }
    let dir = if app.is_dir() {
        app.clone()
    } else {
        app.parent().map(Path::to_path_buf).unwrap_or_default()
    };
    // The design the compiler reads: the file app.json's "forma" names, else
    // `app.forma` beside `app.contract`.
    let path = crate::forma::design(&app)
        .or_else(|| contract::design_path(&dir.join("app.contract")))
        .unwrap_or_else(|| dir.join("app.forma"));
    let current = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            eprintln!("contract forma import css: {}: {e}", path.display());
            return 2;
        }
    };
    let key = marker_key(&source, &dir);
    let start = format!("// forma:import {key}");
    let (base, at) = match without_block(current.as_deref().unwrap_or("forma app\n"), &start) {
        Ok(found) => found,
        Err(why) => {
            eprintln!("contract forma import css: {}: {why}", path.display());
            return 2;
        }
    };
    let own = match exact_forma::parse(&base) {
        Ok(design) => design,
        Err(all) => {
            for d in &all {
                eprintln!("{}:{d}", path.display());
            }
            eprintln!("contract forma import css: the design does not parse; nothing written");
            return 1;
        }
    };
    let taken: Vec<String> = own
        .tokens
        .iter()
        .chain(&own.icons)
        .map(|t| t.name.value.clone())
        .chain(own.dials.iter().map(|d| d.name.value.clone()))
        .collect();
    let (mut tokens, mut refused, scope_refused) = read(&css);
    tokens.retain(|t| {
        let outside = taken.contains(&t.name);
        if outside {
            refused.push((
                format!("--{}", t.name),
                format!(
                    "the design declares `{}` outside the import's markers, and that token stays",
                    t.name
                ),
            ));
        }
        !outside
    });
    // Each token the evaluator or the compiler refuses is dropped, and the
    // rest checked again: a reference to a dropped one is refused in turn.
    let built = dir.join("app.contract");
    let app = match built.is_file() {
        true => contract::forma_params::params_of(&built),
        false => contract::forma_params::AppParams::default(),
    };
    // Each non-final pass either drops a token or clears one `fixed` mark, so
    // checking finishes in at most `2 * tokens.len() + 1` passes.
    let max_passes = tokens.len().saturating_mul(2).saturating_add(1);
    let mut passes = 0;
    let (text, folded, outside) = loop {
        passes += 1;
        assert!(passes <= max_passes, "css import check did not converge");
        let (text, first) = render(&base, at, &start, &tokens);
        let block = first..first + tokens.len();
        let (said, folded) = match checked(&text, &path, &built, &dir, &app) {
            Ok(checked) => checked,
            Err(why) => {
                eprintln!("contract forma import css: {why}; nothing written");
                return 2;
            }
        };
        let (mut dropped, mut outside) = (vec![false; tokens.len()], Vec::new());
        let mut unmarked = false;
        for refusal in said {
            match refusal.line.filter(|line| block.contains(line)) {
                // Not a colour, or one that follows the scheme (a system
                // colour): the token stands without the mark.
                Some(line) if refusal.id == "forma-scheme-fixed" && tokens[line - first].fixed => {
                    tokens[line - first].fixed = false;
                    unmarked = true;
                }
                Some(line) if !dropped[line - first] => {
                    dropped[line - first] = true;
                    let t = &tokens[line - first];
                    let why = format!("[{}] {}", refusal.id, refusal.message);
                    refused.push((
                        format!("--{}", t.name),
                        format!("`{} = {}`: {why}", t.name, t.value),
                    ));
                }
                Some(_) => {}
                None => outside.push(refusal.shown),
            }
        }
        if !dropped.contains(&true) && !unmarked {
            break (text, folded, outside);
        }
        let mut k = 0;
        tokens.retain(|_| {
            k += 1;
            !dropped[k - 1]
        });
    };
    let say_refused = || {
        for (name, why) in &refused {
            eprintln!("  refused {name}: {why}");
        }
        if scope_refused {
            eprintln!("{}", scope_hint());
        }
    };
    if !outside.is_empty() {
        eprintln!(
            "contract forma import css: with this import, {} is refused outside the import's markers, so it is left as it was:",
            path.display()
        );
        for shown in &outside {
            eprintln!("  {shown}");
        }
        say_refused();
        return 1;
    }
    if !refused.is_empty() {
        eprintln!(
            "contract forma import css: {}: {} refused; nothing written:",
            source.display(),
            refused.len(),
        );
        say_refused();
        return 1;
    }
    debug_assert!(outside.is_empty() && refused.is_empty());
    if let Err(e) = std::fs::write(&path, &text) {
        eprintln!("contract forma import css: {}: {e}", path.display());
        return 2;
    }
    println!(
        "{} → {}: {} token{} between `{start}` and `{END}`",
        source.display(),
        path.display(),
        tokens.len(),
        if tokens.len() == 1 { "" } else { "s" },
    );
    for t in &tokens {
        let checked = folded
            .iter()
            .find(|f| exact_forma::exports_names(&t.name, &f.name, f.role.as_deref()))
            .expect("an imported token has been checked");
        let kind = checked.kind.name();
        let role = checked
            .role
            .as_ref()
            .map_or(String::new(), |r| format!("  (overrides role {r})"));
        let note = t.note.map_or(String::new(), |n| format!("  ({n})"));
        println!("  {} = {}{}  {kind}{role}{note}", t.name, t.value, mark(t));
    }
    let fixed = tokens.iter().filter(|t| t.fixed).count();
    if fixed > 0 {
        println!(
            "{fixed} colour{} no dark value in the stylesheet, so {} `scheme=fixed`: one colour in light and dark, as CSS draws {}. A `light-dark(light, dark)` pair follows the reader's scheme.",
            if fixed == 1 { " has" } else { "s have" },
            if fixed == 1 { "it is marked" } else { "each is marked" },
            if fixed == 1 { "it" } else { "them" },
        );
    }
    0
}

/// One refusal of a candidate design: the design's line it is on (`None`
/// for another file's), its id and words, and how it is said.
struct Refusal {
    line: Option<usize>,
    id: String,
    message: String,
    shown: String,
}

/// Every refusal of `text` as the design at `path`, as `contract forma
/// check` makes them: the evaluator's fold with the app's params and its
/// packages' designs, then the compiler's build; and the folded tokens.
/// An `Err` when the build could not be made.
fn checked(
    text: &str,
    path: &Path,
    built: &Path,
    dir: &Path,
    app: &contract::forma_params::AppParams,
) -> Result<(Vec<Refusal>, Vec<exact_forma::Checked>), String> {
    let vocab = contract_lower::forma_vocab();
    let file = contract::forma_uses::shown(path, dir);
    let folded = match (app.tokens.is_empty(), app.packages.is_empty()) {
        (true, true) => exact_forma::check(text, &vocab),
        (_, false) => {
            contract::forma_params::fold_with(text, app, &vocab, Some(&file)).map(|(f, _)| f)
        }
        (false, true) => exact_forma::parse(text).and_then(|d| {
            exact_forma::check_design(contract::forma_params::laid(&d, app, Some(&file)), &vocab)
        }),
    };
    let folding = match folded {
        Ok(folding) => folding,
        Err(all) => {
            let said = all.iter().map(|d| Refusal {
                line: Some(d.line as usize),
                id: d.id.to_string(),
                message: d.message.clone(),
                shown: contract::forma_params::located(d, app, path),
            });
            return Ok((said.collect(), Vec::new()));
        }
    };
    let svgs = crate::forma::svgs(&folding, Some(dir), app);
    // An app with params or packages' designs is admitted by its own build,
    // which reads this text in place of the file's.
    let whole = !app.tokens.is_empty() || app.failed || !app.packages.is_empty();
    let compiled = match whole && path.is_file() {
        true => contract::with_design_text(path, text.to_string(), || {
            crate::forma::admission(text, &svgs, Some(built.to_path_buf()))
        })?,
        false => crate::forma::admission(text, &svgs, None)?,
    };
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let said = compiled.into_iter().map(|(file, line, col, id, message)| {
        let design = file
            .as_deref()
            .is_none_or(|f| canonical(f) == canonical(path));
        let at = file.unwrap_or_else(|| path.to_path_buf());
        Refusal {
            line: design.then_some(line as usize),
            shown: format!("{}:{line}:{col}: {id}: {message}", at.display()),
            id,
            message,
        }
    });
    Ok((said.collect(), folding.tokens))
}

/// One custom property declaration read: its name, its value, whether only
/// the dark scheme applies it, and what decides between two for one name
/// (CSS Cascade 4 §6: importance, then specificity, then order of
/// appearance).
struct Decl {
    name: String,
    value: String,
    dark: bool,
    rank: (bool, u8, usize),
}

/// The stylesheet's tokens in the order it first declares them, each custom
/// property refused with why, and whether any declaration was refused by scope.
fn read(css: &str) -> (Vec<Token>, Vec<(String, String)>, bool) {
    let (blocks, deep) = css_read(css);
    let mut refused: Vec<(String, String)> = deep
        .into_iter()
        .map(|d| (d.prelude, format!("line {}: {}, not read", d.line, d.why)))
        .collect();
    let mut decls: Vec<Decl> = Vec::new();
    let mut scope_refused = false;
    for block in &blocks {
        let (dark, specificity) = match scope(&block.context) {
            Ok(scope) => scope,
            Err(why) => {
                if !block.decls.is_empty() {
                    scope_refused = true;
                }
                for (name, _) in &block.decls {
                    refused.push((name.clone(), why.clone()));
                }
                continue;
            }
        };
        for (name, raw) in &block.decls {
            let (value, important) = importance(raw);
            let rank = (important, specificity, decls.len());
            let name = name.clone();
            decls.push(Decl {
                name,
                value,
                dark,
                rank,
            });
        }
    }
    let mut names: Vec<&str> = Vec::new();
    for d in &decls {
        if !names.contains(&d.name.as_str()) {
            names.push(&d.name);
        }
    }
    // The declaration that wins `name` in a scheme: the light one reads
    // `:root` alone, the dark one `:root` and the dark query's.
    let winner = |name: &str, dark: bool| {
        (decls.iter())
            .filter(|d| d.name == name && (dark || !d.dark))
            .max_by_key(|d| d.rank)
    };
    let mut tokens = Vec::new();
    for var in names {
        let Some(name) = var.strip_prefix("--").filter(|n| exact_forma::is_name(n)) else {
            refused.push((
                var.to_string(),
                format!("`{var}` names no Forma token: past its `--`, a name is identifiers joined by dots"),
            ));
            continue;
        };
        let Some(light) = winner(var, false) else {
            refused.push((
                var.to_string(),
                "declared only under `prefers-color-scheme: dark`: `:root` gives it no light side"
                    .into(),
            ));
            continue;
        };
        let (light_value, mut note) = match value(&light.value) {
            Ok(v) => v,
            Err(why) => {
                refused.push((var.to_string(), why));
                continue;
            }
        };
        let dark = winner(var, true).filter(|d| d.rank != light.rank);
        let own = !light.value.to_ascii_lowercase().contains("var(");
        let mut fixed = own && !light_value.to_ascii_lowercase().contains("light-dark(");
        let value = match dark.map(|d| value(&d.value)) {
            None => light_value,
            Some(Err(why)) => {
                refused.push((var.to_string(), format!("its dark value: {why}")));
                continue;
            }
            Some(Ok((dark, dropped))) => {
                note = note.or(dropped);
                fixed &= dark == light_value;
                match dark == light_value {
                    true => light_value,
                    false => format!("light-dark({light_value}, {dark})"),
                }
            }
        };
        let name = name.to_string();
        tokens.push(Token {
            name,
            value,
            note,
            fixed,
        });
    }
    debug_assert!(!scope_refused || !refused.is_empty());
    (tokens, refused, scope_refused)
}

/// Fixed one-sentence hint printed once after any scope refusal, naming the
/// scoped-theme verbs from [`crate::forma_import::CssThemeKind::ALL`].
fn scope_hint() -> String {
    let verbs: Vec<String> = crate::forma_import::CssThemeKind::ALL
        .iter()
        .map(|k| format!("`forma import {}`", k.verb()))
        .collect();
    debug_assert!(!verbs.is_empty());
    let list = match verbs.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
    };
    format!(
        "`forma import css` reads only `:root` (or `html`) declarations outside other selectors, layers, and at-rules (with optional `@media (prefers-color-scheme: dark)`); for scoped themes, see {list} (`contract vocab css`, docs/contract-for-agents.md#importing-a-shadcn-or-tailwind-theme)."
    )
}

/// A declaration's value without its `!important`, and whether it had one.
fn importance(raw: &str) -> (String, bool) {
    let v = raw.trim();
    let lower = v.to_ascii_lowercase();
    let bang = lower
        .strip_suffix("important")
        .map(str::trim_end)
        .and_then(|rest| rest.strip_suffix('!'));
    match bang {
        Some(rest) => (v[..rest.len()].trim_end().to_string(), true),
        None => (v.to_string(), false),
    }
}

/// Allow spaces around punctuation, never inside a keyword.
fn dark_query(rule: &str) -> bool {
    let Some((at, query)) = rule.strip_suffix(')').and_then(|s| s.split_once('(')) else {
        return false;
    };
    at.trim_ascii_end() == "@media"
        && query.split_once(':').is_some_and(|(name, value)| {
            name.trim_ascii() == "prefers-color-scheme" && value.trim_ascii() == "dark"
        })
}

/// The root and dark query can nest in either order. A pseudo-class
/// outranks a type selector.
fn scope(context: &[String]) -> Result<(bool, u8), String> {
    let refused = || {
        let shown = context.join(" { ") + &" }".repeat(context.len().saturating_sub(1));
        let switched = context.iter().any(|c| c.contains('.') || c.contains('['));
        match switched {
            true => format!("`{shown}` is a scope the page switches: in Forma that is an app axis, which the design declares (`axes`, docs/recipes/forma.md)"),
            false => format!("`{shown}` is neither block the import reads: `:root` (or `html`), and `:root` inside `@media (prefers-color-scheme: dark)`"),
        }
    };
    let mut dark = false;
    let mut specificity = 0;
    for selector in context {
        match selector.to_ascii_lowercase().as_str() {
            ":root" => specificity = 2,
            "html" => specificity = specificity.max(1),
            rule if dark_query(rule) => dark = true,
            _ => return Err(refused()),
        }
    }
    (specificity > 0)
        .then_some((dark, specificity))
        .ok_or_else(refused)
}

/// A custom property's value as a token's: on one line, and one whole
/// `var()` as the name it references; what was dropped from it, if anything.
fn value(raw: &str) -> Result<(String, Option<&'static str>), String> {
    let v = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if v.is_empty() {
        return Err("an empty value".into());
    }
    if !v.to_ascii_lowercase().contains("var(") {
        return Ok((v, None));
    }
    match contract_lower::var_tokens::whole_var(&v) {
        Some((name, fallback)) if exact_forma::is_name(&name) => Ok((
            name,
            fallback.then_some("its fallback dropped: a token is never undefined"),
        )),
        Some((name, _)) => Err(format!(
            "`{v}` references `--{name}`, which names no Forma token"
        )),
        None => Err(format!("`{v}` is composed around a `var()`: Forma writes the value it makes, or an expression over the tokens it names bare (`color-mix(in srgb, brand 60%, white)`)")),
    }
}

/// The source's name in the markers: its path from the app's directory, as
/// written when it is outside.
fn marker_key(source: &Path, dir: &Path) -> String {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let (file, dir) = (canonical(source), canonical(dir));
    match file.strip_prefix(&dir) {
        Ok(inside) => inside.display().to_string(),
        Err(_) => source.display().to_string(),
    }
}

/// `design` without the block `start` opens, and the line it stood at.
fn without_block(design: &str, start: &str) -> Result<(String, Option<usize>), String> {
    let lines: Vec<&str> = design.lines().collect();
    let Some(open) = lines.iter().position(|l| l.trim() == start) else {
        return Ok((design.to_string(), None));
    };
    let Some(close) = lines[open..].iter().position(|l| l.trim() == END) else {
        return Err(format!(
            "`{start}` has no `{END}` after it: mend the markers, then import"
        ));
    };
    let mut kept: Vec<&str> = lines[..open].to_vec();
    kept.extend(&lines[open + close + 1..]);
    Ok((kept.join("\n") + "\n", Some(open)))
}

/// The design with the block written: where it stood (`at`), else at the end
/// of the `theme` block, else in a `theme` block of its own at the end. The
/// text, and the line (1-based) of the block's first token.
fn render(base: &str, at: Option<usize>, start: &str, tokens: &[Token]) -> (String, usize) {
    let mut lines: Vec<String> = base.lines().map(str::to_string).collect();
    let theme = lines.iter().position(|l| l.trim_end() == "theme");
    let (at, indent) = match (at, theme) {
        (Some(at), _) => (at, theme_indent(&lines, theme)),
        (None, Some(t)) => {
            // After the block's last indented line: a line at the margin,
            // a comment's too, opens what follows it.
            let mut end = t + 1;
            for (k, l) in lines.iter().enumerate().skip(t + 1) {
                if !l.trim().is_empty() && !l.starts_with(' ') {
                    break;
                }
                if !l.trim().is_empty() {
                    end = k + 1;
                }
            }
            (end, theme_indent(&lines, theme))
        }
        (None, None) => {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            lines.push(String::new());
            lines.push("theme".into());
            (lines.len(), "  ".to_string())
        }
    };
    let mut block = vec![format!("{indent}{start}")];
    block.extend(
        tokens
            .iter()
            .map(|t| format!("{indent}{} = {}{}", t.name, t.value, mark(t))),
    );
    block.push(format!("{indent}{END}"));
    lines.splice(at..at, block);
    (lines.join("\n") + "\n", at + 2)
}

/// A token's mark after its value, as the design writes it.
fn mark(t: &Token) -> &'static str {
    if t.fixed {
        "  scheme=fixed"
    } else {
        ""
    }
}

/// The indent of the `theme` block's entries, two spaces when it has none.
fn theme_indent(lines: &[String], theme: Option<usize>) -> String {
    theme
        .and_then(|t| lines.get(t + 1..)?.iter().find(|l| !l.trim().is_empty()))
        .filter(|l| l.starts_with(' '))
        .map(|l| " ".repeat(l.len() - l.trim_start().len()))
        .unwrap_or_else(|| "  ".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_refusal_flag_tracks_scoped_declarations_only() {
        for css in [
            ":root { --bg: white; }\n.dark { --bg: black; }\n",
            "[data-theme=\"dark\"] { --bg: black; }\n",
            "@layer base { :root { --bg: white; } }\n",
            "@theme { --color-rose: red; }\n",
            "@variant dark { --bg: black; }\n",
            "@media(prefers-color-scheme:d ark) { :root { --bg: black; } }",
            "@media (min-width: 600px) { :root { --bg: black; } }\n",
            ":root { --radius: 8px; }\nbutton.compact { --radius: 2px; }\n",
            "@media (prefers-color-scheme: dark) { --bg: black; }\n",
        ] {
            let (_, refused, scope_refused) = read(css);
            assert!(scope_refused, "expected scope_refused for:\n{css}");
            assert!(!refused.is_empty(), "expected refused entries for:\n{css}");
        }

        for css in [
            ":root { --bg: white; }\n@media (prefers-color-scheme: dark) { :root { --bg: black; } }\n",
            ":root { --bg: white; @media(prefers-color-scheme:dark) { --bg: black; } }",
            "@media( prefers-color-scheme : dark ) { :root { --bg: black; } }",
            ":root { --bg: white; @media (prefers-color-scheme: dark) { --bg: black; } }\n",
            ":root { --bg: white; }\n.dark { color: red; }\n",
            ":root { --1x: 4px; --brand: hsl(var(--h) 50% 40%); }\n",
            "@media (prefers-color-scheme: dark) { :root { --only-dark: black; } }\n",
        ] {
            let (_, _, scope_refused) = read(css);
            assert!(!scope_refused, "unexpected scope_refused for:\n{css}");
        }
    }

    #[test]
    fn scope_hint_names_every_scoped_css_theme_verb() {
        let hint = scope_hint();
        for kind in crate::forma_import::CssThemeKind::ALL {
            let verb = format!("`forma import {}`", kind.verb());
            assert!(hint.contains(&verb), "missing {verb} in: {hint}");
        }
        assert!(
            hint.contains("`contract vocab css`"),
            "missing vocab ref: {hint}"
        );
        assert!(
            hint.contains("docs/contract-for-agents.md#importing-a-shadcn-or-tailwind-theme"),
            "missing guide section: {hint}"
        );
    }

    #[test]
    fn transactional_refusal_leaves_disk_untouched_and_valid_import_writes() {
        struct TempDir(PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = TempDir(
            std::env::temp_dir().join(format!("forma-import-css-unit-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(&dir.0).unwrap();
        let css = dir.0.join("tokens.css");
        let forma = dir.0.join("app.forma");
        let args = vec![
            css.to_str().unwrap().to_string(),
            "--app".to_string(),
            dir.0.to_str().unwrap().to_string(),
        ];

        // Absent design + `.dark` refusal: exits 1 and creates no file.
        std::fs::write(&css, ":root { --bg: #ffffff; }\n.dark { --bg: #000000; }\n").unwrap();
        assert_eq!(run_code(&args), 1);
        assert!(!forma.exists());

        // Existing design + `.dark` refusal: exits 1 and stays byte-identical.
        let existing = b"forma app\n\ntheme\n  brand = #c8102e  scheme=fixed\n";
        std::fs::write(&forma, existing).unwrap();
        assert_eq!(run_code(&args), 1);
        assert_eq!(std::fs::read(&forma).unwrap(), existing);

        // Existing design + evaluator refusal alongside valid token: exits 1 and stays byte-identical.
        std::fs::write(&css, ":root { --ink: #111111; --grid: 1fr 2fr; }\n").unwrap();
        assert_eq!(run_code(&args), 1);
        assert_eq!(std::fs::read(&forma).unwrap(), existing);

        // Valid stylesheet: exits 0 and writes the marker block while keeping author tokens.
        std::fs::write(
            &css,
            ":root { --bg: #ffffff; }\n@media (prefers-color-scheme: dark) { :root { --bg: #000000; } }\n",
        )
        .unwrap();
        assert_eq!(run_code(&args), 0);
        let written = std::fs::read_to_string(&forma).unwrap();
        assert!(
            written.contains("brand = #c8102e  scheme=fixed")
                && written.contains("bg = light-dark(#ffffff, #000000)"),
            "{written}"
        );
    }
}
