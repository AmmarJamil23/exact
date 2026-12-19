//! Swift accessibility presentation and scene runtime helpers generated from `scene.json`.
use super::*;

pub fn swift_traits(v: &Value) -> String {
    let names = v.as_array().into_iter().flatten().map(|t| format!(".{}", s(t)));
    format!("[{}]", names.collect::<Vec<_>>().join(", "))
}

/// The accessibility state an `Authored` row carries, and the UIKit presentation of the roles
/// and states the accessibility source presents, compiled only into an app that uses one.
pub fn access(table: &Value, rust: &mut String) -> String {
    let states = list(&table["states"]);
    let bits = lines(states.iter().enumerate(), |(i, st)| {
        format!("pub const {}: u32 = 1 << {i};", s(st).to_uppercase())
    });
    w!(rust, "/// Accessibility state an `Authored` row carries, one bit each.\npub mod state {{\n{bits}}}\n");
    let mut swift = String::from("// Generated from scene/tables/scene.json.\nimport UIKit\n");
    let bits = lines(states.iter().enumerate(), |(i, st)| {
        format!("    static let {}: UInt32 = 1 << {i}", s(st))
    });
    w!(swift, "enum SceneState {{\n{bits}}}\n");
    let roles = list(&table["roles"]);
    let mapped = roles.iter().filter(|r| r["uikit"]["feature"] == "accessibility");
    let access = lines(mapped, |r| {
        let u = &r["uikit"];
        let flag = |k: &str| u[k].as_bool().unwrap_or(false);
        let base_traits = swift_traits(&u["traits"]);
        let (prep, traits_expr) = match u["ios17_traits"].as_array().filter(|t| !t.is_empty()) {
            Some(_) => {
                let extra = swift_traits(&u["ios17_traits"]);
                (
                    format!(
                        "\n            var t: UIAccessibilityTraits = {base_traits}\n            if #available(iOS 17.0, *) {{ t.formUnion({extra}) }}\n           "
                    ),
                    "t".to_owned(),
                )
            }
            None => (String::new(), base_traits),
        };
        let mapping = format!(
            "        case .{}:{prep} return SceneAccess(element: {}, traits: {traits_expr}, container: .{}, named: {}, modal: {}, percent: {})",
            swift_case(s(r)),
            flag("element"),
            u["container"].as_str().unwrap_or("none"),
            flag("named"),
            flag("modal"),
            u["value"] == "percent"
        );
        if let Some(flag) = u["swift_flag"].as_str() {
            format!("#if {flag}\n{mapping}\n#endif")
        } else {
            mapping
        }
    });
    let control =
        roles.iter().filter(|r| r["control"] == true).map(|r| format!(".{}", swift_case(s(r))));
    let control = control.collect::<Vec<_>>().join(", ");
    let control_body = if control.is_empty() {
        "false".to_string()
    } else {
        format!("switch self {{ case {control}: return true; default: return false }}")
    };
    let selected = states
        .iter()
        .filter(|st| st["uikit"] == "selected")
        .map(|st| format!("SceneState.{}", s(st)));
    let selected = selected.collect::<Vec<_>>().join(" | ");
    w!(
        swift,
        "/// A role's UIKit presentation: an element with traits, or a container that is no element.\n\
         struct SceneAccess {{ let element: Bool; let traits: UIAccessibilityTraits; let container: UIAccessibilityContainerType; let named: Bool; let modal: Bool; let percent: Bool }}\n\
         extension SceneRole {{\n    /// The accessibility source's presentation, or nil for a role the core applier presents.\n    var access: SceneAccess? {{\n        switch self {{\n{access}        default: return nil\n        }}\n    }}\n    \
         /// A role a person operates: its content names it and is not read apart.\n    var control: Bool {{ {control_body} }}\n}}\n\
         /// The traits a node's state adds to its role's.\nfunc stateTraits(_ state: UInt32) -> UIAccessibilityTraits {{ state & ({selected}) != 0 ? .selected : [] }}\n"
    );
    swift
}

pub const RUNTIME_HELPERS: &str = r#"@inline(__always)
func sceneTableMask(_ tables: UInt64) -> UInt64 {
    tables == 0 ? ~0 : tables
}
@inline(__always)
func sceneLiveTables(_ header: UnsafePointer<ExactSceneHeader>) -> UInt64 {
    header.pointee.whole != 0 && header.pointee.tables != 0 ? header.pointee.tables : ~0
}
@inline(__always)
func sceneApplyHiddenRoots<R: SceneRevision>(
    _ revision: R, _ header: UnsafePointer<ExactSceneHeader>, into hiddenRoots: inout Set<UInt32>
) -> [UInt32] {
    let whole = header.pointee.whole != 0
    let mask = sceneTableMask(header.pointee.tables)
    var changed: [UInt32] = []
    if whole {
        hiddenRoots = []
    } else if !hiddenRoots.isEmpty, mask & (SceneTable.authoredBit | (1 << SceneTable.node.rawValue)) != 0 {
        for r in revision.removals
        where r.table == SceneTable.authored.rawValue || r.table == SceneTable.node.rawValue {
            let id = UInt32(truncatingIfNeeded: r.key)
            if hiddenRoots.remove(id) != nil { changed.append(id) }
        }
    }
    if mask & SceneTable.authoredBit != 0 {
        for r in revision.roles {
            if r.state & (1 << 4) != 0 {
                if hiddenRoots.insert(r.node).inserted && !whole { changed.append(r.node) }
            } else if hiddenRoots.remove(r.node) != nil {
                changed.append(r.node)
            }
        }
    }
    if hiddenRoots.isEmpty {
        hiddenRoots = []
    } else if hiddenRoots.capacity > 32 && hiddenRoots.count * 4 <= hiddenRoots.capacity {
        hiddenRoots = Set(hiddenRoots)
    }
    return changed
}
@inline(__always)
func sceneNodes(
    _ all: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt32>?,
    _ node: (UInt32) -> UnsafePointer<ExactSceneNode>?
) -> [ExactSceneNode] {
    var count = 0
    guard let ptr = all(&count), count > 0 else { return [] }
    var out: [ExactSceneNode] = []
    out.reserveCapacity(count)
    for i in 0..<count {
        if let n = node(ptr[i]) { out.append(n.pointee) }
    }
    return out
}
@inline(__always)
func sceneString(_ arena: UnsafeBufferPointer<UInt8>, _ offset: UInt32, _ count: UInt32) -> String {
    guard count > 0 else { return "" }
    let start = Int(offset)
    let len = Int(count)
    precondition(UInt64(offset) + UInt64(count) <= UInt64(arena.count))
    guard let base = arena.baseAddress else { return "" }
    return String(decoding: UnsafeBufferPointer(start: base.advanced(by: start), count: len), as: UTF8.self)
}
extension ExactSceneNode {
    @inline(__always) var tier: SceneTier { SceneKind(rawValue: kind)!.tier(flags) }
    @inline(__always) var frame: CGRect { CGRect(x: Double(x), y: Double(y), width: Double(width), height: Double(height)) }
}
"#;
