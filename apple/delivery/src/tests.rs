use super::*;

#[test]
fn first_pixel_releases_the_launch_reply_even_on_refusal() {
    let mut host = AppleDeliveryHost {
        session: None,
        reply: vec![0; 4096],
        error: String::new(),
    };
    // SAFETY: The host is exclusively borrowed and its reply has no readers.
    assert!(!unsafe { exact_delivery_mark_first_pixel(std::ptr::from_mut(&mut host).cast(), 0) });
    assert_eq!(host.reply.capacity(), 0);
}

#[test]
fn suspend_and_abandon_release_the_launch_reply() {
    for release in [exact_delivery_suspend, exact_delivery_abandon] {
        let mut host = AppleDeliveryHost {
            session: None,
            reply: vec![1; 8192],
            error: String::new(),
        };
        // SAFETY: The host is exclusively borrowed and its reply has no readers.
        assert!(!unsafe { release(std::ptr::from_mut(&mut host).cast()) });
        assert_eq!(host.reply.capacity(), 0);
    }
}

#[test]
fn failed_handle_preserves_existing_error_without_mutation() {
    let mut host = AppleDeliveryHost {
        session: None,
        reply: Vec::new(),
        error: "existing open failure".to_string(),
    };
    let raw: *mut c_void = std::ptr::from_mut(&mut host).cast();
    let mut ptr: *const u8 = std::ptr::dangling();
    let mut len = 1usize;
    let name = b"app.plan";
    // SAFETY: `raw` is live and exclusive, `name`, `ptr`, and `len` are valid for the call.
    assert!(!unsafe {
        exact_delivery_open_asset(raw, name.as_ptr(), name.len(), &mut ptr, &mut len)
    });
    assert!(ptr.is_null());
    assert_eq!(len, 0);
    let mut out_ptr: *const u8 = std::ptr::dangling();
    let mut out_len = 1usize;
    // SAFETY: `raw` is live and exclusive, output pointers are valid for the call.
    assert!(!unsafe {
        exact_delivery_stage_metadata(
            raw,
            name.as_ptr(),
            name.len(),
            0,
            &mut out_ptr,
            &mut out_len,
        )
    });
    assert!(out_ptr.is_null());
    assert_eq!(out_len, 0);
    let manifest_hex = [b'0'; 64];
    // SAFETY: `raw` is live and exclusive, `manifest_hex` is valid 64-byte hex for the call.
    assert!(!unsafe { exact_delivery_activate(raw, 0, manifest_hex.as_ptr(), manifest_hex.len()) });
    let mut err_len = 0usize;
    // SAFETY: `raw` is live and exclusive, `err_len` is writable.
    let err_ptr = unsafe { exact_delivery_error(raw, &mut err_len) };
    // SAFETY: `err_ptr` points to `err_len` valid UTF-8 bytes owned by `host.error`.
    let err =
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(err_ptr, err_len)) };
    assert_eq!(err, "existing open failure");
}
