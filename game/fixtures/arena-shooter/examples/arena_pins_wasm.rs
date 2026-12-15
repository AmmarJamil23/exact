#[path = "../tests/support/mod.rs"]
mod support;

/// Seven consecutive little-endian digests. The caller releases the instance after reading them.
#[no_mangle]
pub extern "C" fn arena_pins() -> *const [u64; 7] {
    let mut pins = [0; 7];
    pins[..6].copy_from_slice(&support::histories::histories(|_| {}));
    pins[6] = support::pair::drive();
    Box::into_raw(Box::new(pins))
}
