use super::*;

#[test]
fn seeded_native_guard_requires_an_unbound_name_in_static_scope() {
    let guard = "typeof navigator !== 'undefined' ? navigator.x : 0";
    for source in [
        "let navigator; GUARD",
        "function f(navigator) { return GUARD; }",
        "import { navigator } from 'p'; GUARD",
        "GUARD; function navigator() {}",
        "GUARD; class navigator {}",
        "function f() { return GUARD; if (false) var navigator; }",
        "try {} catch (navigator) { GUARD; }",
        "with (obj) { GUARD; }",
        "function f() { eval('var navigator'); return () => GUARD; }",
    ] {
        let text = source.replace("GUARD", guard);
        assert_eq!(rewrite(&text, SourceType::unambiguous()), None, "{text}");
    }
    for name in ["Math", "Headers", "Function", "unknownGlobal"] {
        let text = guard.replace("navigator", name);
        assert_eq!(rewrite(&text, SourceType::mjs()), None, "{text}");
    }
    let local = format!("function local(navigator) {{ return {guard}; }}");
    let changed = rewrite(&format!("{local}\n{guard}"), SourceType::ts()).unwrap();
    assert!(changed.starts_with(&local));
    assert!(!changed.ends_with(guard));
}
