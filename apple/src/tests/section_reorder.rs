use super::*;
use exact_scene::{NativeEvent, Reorder};
use gestures::*;

const SOURCE: &str = include_str!("../../../contract/tests/fixtures/section-reorder.contract");
const MOVES: &str = include_str!("../../../contract/tests/fixtures/section-reorder.txt");

// With the 25-byte tuple overhead, Y is one byte over the limit and Z fits.
fn expand(value: &str) -> String {
    value
        .replace('X', &"A".repeat(1024))
        .replace('Y', &"é".repeat(500))
        .replace('Z', &("é".repeat(499) + "z"))
}

extern "C" fn viewport(_: *mut c_void, _: u32, out: *mut f64) -> bool {
    unsafe { slice::from_raw_parts_mut(out, 9) }
        .copy_from_slice(&[0., 0., 390., 460., 0., 0., 460., 0., 0.]);
    true
}

extern "C" fn commit(ctx: *mut c_void, _: u64, _: u32, bytes: *const u8, len: usize) {
    let value = unsafe { slice::from_raw_parts(bytes, len) };
    unsafe { &mut *ctx.cast::<String>() }.push_str(&String::from_utf8_lossy(value));
}

// Chromium runs the same action and checks the same order and four arguments.
#[test]
fn grouped_reorder_matches_web() {
    for case in MOVES.lines() {
        let mut fields = case.splitn(6, ' ');
        let [initial, action, order, payload] = std::array::from_fn(|_| fields.next().unwrap());
        let label = fields.next().unwrap_or("Reorder");
        let edits: Vec<[String; 2]> = serde_json::from_str(fields.next().unwrap_or("[]")).unwrap();
        let (order, payload) = (expand(order), expand(payload));
        let names: Vec<_> = initial.chars().map(|c| expand(&c.to_string())).collect();
        let mut src = SOURCE.to_owned();
        for [from, to] in edits {
            assert!(src.contains(&from), "{case}");
            src = src.replacen(&from, &to, 1);
        }
        if initial == "ab" {
            src = src.replace("inset-grouped", "grouped");
        }
        let src = src.replace(r#"["a", "b", "c", "d"]"#, &format!("{names:?}"));
        let bytes = contract::compile(&src).unwrap().encode();
        let mut session =
            Session::boot::<true>(&bytes, 1, 390., 700., 17., Box::new(Measured)).unwrap();
        let mut held = Held::default();
        held.scene.apply(&presented(&mut session)).unwrap();
        let scene = &held.scene;
        let records = scene.rows::<Reorder>();
        if label == "none" {
            assert!(records.is_empty(), "{case}");
            if action == "form" {
                let labels = scene.rows::<exact_scene::Label>();
                assert!(labels.values().any(|(_, s)| s == "First field"));
            } else {
                let texts = &scene.tables().sides.texts;
                assert!(names
                    .iter()
                    .all(|name| texts.values().any(|(_, s)| s == name)));
            }
            continue;
        }
        let flat = label == "flat";
        for (r, _) in records.values().filter(|(r, _)| r.role != 2) {
            assert_eq!(r.flags, u32::from(!flat), "{case}");
        }
        if !flat {
            for (grip, _) in records.values().filter(|(r, _)| r.role == 2) {
                let key = &scene.row::<Reorder>(grip.row_node).unwrap().1;
                let prefix = if label == "key" {
                    String::new()
                } else {
                    format!("{label} ")
                };
                let name = &scene.row::<exact_scene::Label>(grip.node).unwrap().1;
                assert_eq!(name, &format!("{prefix}{key}"), "{case}");
                assert_eq!(scene.role(grip.node), Some(exact_scene::Role::Button));
            }
        }
        let (list, _) = records.values().find(|(r, _)| r.role == 0).unwrap();
        let rows = || records.values().filter(|(r, _)| r.role == 1);
        let first = rows().min_by_key(|(r, _)| r.index).unwrap().0.node;
        let last = rows().max_by_key(|(r, _)| r.index).unwrap().0.node;
        let upward = matches!(action, "first" | "top" | "up");
        let source = if upward { last } else { first };
        let owns = |r: &Reorder| r.role == 2 && r.row_node == source;
        let (handle, _) = records.values().find(|(r, _)| owns(r)).unwrap();
        assert_eq!(scene.window_frame(handle.node).unwrap().2, 44., "{case}");
        let grip = u64::from(handle.node);
        let mut value = String::new();
        let mut gesture = AppleGestureSession::new();
        let raw = (&raw mut gesture).cast();
        unsafe {
            exact_gesture_reorder_sync_snapshot(
                raw,
                (&raw const held).cast(),
                Some(exact_snapshot_visit_reorders),
                0.,
                ptr::null_mut(),
                Some(viewport),
                None,
            );
            if matches!(action, "up" | "down") {
                let kind = u32::from(!upward);
                let mask =
                    exact_gesture_reorder_available_actions(raw, grip, ptr::null_mut(), None);
                assert_eq!(mask & (1 << kind) != 0, initial.len() > 1, "{case}");
                exact_gesture_reorder_step_action(raw, grip, kind, 0, 0.1);
            } else {
                let y = |n| {
                    f64::from(
                        scene.window_frame(n).unwrap().1 - scene.window_frame(list.node).unwrap().1,
                    )
                };
                let target = match action {
                    "top" => 22.,
                    "bottom" => y(last) + 95.,
                    "first" => y(first) + 4.,
                    "last" | "cancel" => y(last) + 56.,
                    _ => panic!("{case}"),
                };
                let end = if action == "cancel" { 3 } else { 2 };
                for (phase, point, time) in [
                    (0, y(source) + 30., 0.),
                    (1, target, 0.1),
                    (end, target, 0.2),
                ] {
                    exact_gesture_reorder_step_pointer(
                        raw,
                        1,
                        phase,
                        30.,
                        point,
                        time,
                        &grip,
                        1,
                        ptr::null_mut(),
                        None,
                    );
                }
            }
            let count = exact_gesture_take_commits(raw, (&raw mut value).cast(), Some(commit));
            assert_eq!(count, usize::from(payload != "ready"), "{case}");
        }
        if !value.is_empty() {
            let node = scene.item(list.node).unwrap().node;
            assert!(session.post(Event::Native {
                target: Target::new(scene.header.revision, node.node, node.generation),
                kind: NativeEvent::ReorderDrop,
                request: 0,
                value,
            }));
            assert!(session.run());
            held.scene.apply(&presented(&mut session)).unwrap();
        }
        let records = held.scene.rows::<Reorder>();
        let mut result: Vec<_> = records.values().filter(|(r, _)| r.role == 1).collect();
        result.sort_by_key(|(r, _)| r.index);
        let keys: String = result.iter().map(|(_, key)| key.as_str()).collect();
        let texts = &held.scene.tables().sides.texts;
        assert_eq!(keys, order, "{case}");
        assert!(texts.values().any(|(_, s)| s == &payload), "{case}");
    }
}
