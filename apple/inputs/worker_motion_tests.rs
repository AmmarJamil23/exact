use super::*;

#[test]
fn interleaved_wheels_replace_only_the_identity_at_the_reused_sequence() {
    wheel_queue(2, |raw, a, shown| unsafe {
        let b = Target::new(a.revision, a.node + 1, a.generation);
        let mut first = shown;
        first.construction.generation += 1;
        let mut other = shown;
        other.construction.generation += 2;
        let post = |target: Target, identity: ShownIdentity| {
            let value = b"1,2,0,-3,1,0,none,0";
            let mut queued = false;
            exact_worker_native(
                raw,
                &target,
                &identity,
                exact_scene::NativeEvent::Wheel as u32,
                3,
                value.as_ptr(),
                value.len(),
                &mut queued,
            ) && queued
        };
        let pending = (*raw.cast::<WorkerSession>()).pending_shown.clone();
        assert!(post(a, first) && post(b, other));
        let mut expected = pending.lock().unwrap().clone();
        assert_eq!(
            expected.values().copied().collect::<Vec<_>>(),
            [first, other]
        );
        let a_sequence = *expected.first_key_value().unwrap().0;
        assert!(post(a, shown));
        expected.insert(a_sequence, shown);
        assert_eq!(*pending.lock().unwrap(), expected);
        // Restore the second listener's live construction before the worker runs.
        post(b, shown)
    });
}
