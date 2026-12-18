use super::*;

#[test]
fn system_scheme_reaches_the_first_and_next_frames_on_both_owners() {
    use crate::captured::{both, exact_links_create_deferred};
    let bytes = contract::compile(
        r#"type Prefs = { prefersColorScheme: string, safeAreaTop: number }
component App:
  resource vp = exactViewport() as shape Prefs
  view:
    text `${vp.prefersColorScheme}:${vp.safeAreaTop}`
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        for worker in [false, true] {
            let create = if worker {
                exact_worker_create_inputs
            } else {
                both::plain
            };
            let links = if worker {
                ptr::dangling_mut()
            } else {
                exact_links_create_deferred()
            };
            let report = if worker {
                exact_worker_resize_with_window_insets_and_scheme
            } else {
                both::exact_session_resize_with_window_insets_and_scheme
            };
            let open = if worker {
                exact_worker_open
            } else {
                both::exact_session_open
            };
            let raw = create(
                bytes.as_ptr(),
                bytes.len(),
                1,
                390.,
                700.,
                16.,
                Some(measure_fixed),
                links,
            );
            let wake = worker.then(|| attach_wake(raw));
            let mut scene = exact_scene::Snapshot::default();
            let safe = SafeAreaInsets {
                top: 12.,
                ..Default::default()
            };
            for (index, dark) in [true, false, true].into_iter().enumerate() {
                assert_eq!(
                    report(
                        raw,
                        390.,
                        700.,
                        16.,
                        safe,
                        false,
                        safe,
                        false,
                        safe,
                        ptr::null(),
                        true,
                        dark
                    ),
                    1
                );
                if index == 0 {
                    assert!(open(raw, b"/".as_ptr(), 1));
                }
                let rev = if let Some(wake) = &wake {
                    wait_revision(raw, wake)
                } else {
                    let raw_rev = both::exact_session_take(raw);
                    assert!(!raw_rev.is_null());
                    let rev = Box::from_raw(raw_rev.cast::<Revision>());
                    assert!(both::exact_session_acknowledge(raw, &receipt(&rev)));
                    rev
                };
                scene.apply(&rev).unwrap();
                let (_, text) = scene
                    .all_reading_order()
                    .into_iter()
                    .find_map(|id| scene.row::<exact_scene::Text>(id))
                    .unwrap();
                assert_eq!(text, if dark { "dark:12" } else { "light:12" });
            }
            if worker {
                exact_worker_free(raw);
            } else {
                both::exact_session_free(raw);
            }
        }
    }
}
