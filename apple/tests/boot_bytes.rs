#[test]
fn a_worker_owns_the_input_until_decode_finishes() {
    for len in [0, 31, 1_048_579] {
        let mut input = (0..len).map(|i| i as u8).collect::<Vec<_>>();
        let plan = exact_apple_session::BootBytes::from(input.as_slice());
        input.fill(0);
        drop(input);
        std::thread::spawn(move || {
            assert_eq!(plan.len(), len);
            assert!(plan.iter().enumerate().all(|(i, &b)| b == i as u8));
        })
        .join()
        .unwrap();
    }
}
