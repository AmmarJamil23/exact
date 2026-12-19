//! Verifies that turn-allocated `ArrayBuffer`s on a pooled `RealmTemplate` VM are released
//! immediately when the turn returns instead of remaining pinned in idle heap memory.

use exact_js_api::{CallSignature, EngineConfig, JsEngine};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::compile_module;
use exact_js_value::Shape;
use exact_plan::Value;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

struct CountingAlloc;

static LIVE_BYTES: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        LIVE_BYTES.fetch_sub(layout.size() as isize, Ordering::Relaxed);
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, layout, new_size) };
        if !q.is_null() {
            LIVE_BYTES.fetch_add(
                new_size as isize - layout.size() as isize,
                Ordering::Relaxed,
            );
        }
        q
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn turn_allocated_array_buffers_release_immediately_on_idle() {
    let module = compile_module(
        "idle_ab.ts",
        r#"
        const templateBuf = new Uint8Array([11, 22, 33, 44]);
        export function burst(size: number, failAfter: boolean): number {
            const scratch = new Uint8Array(size);
            scratch[0] = templateBuf[0];
            scratch[size - 1] = templateBuf[3];
            if (failAfter) throw new Error("fail after big alloc");
            return scratch[0] + scratch[size - 1];
        }
        "#,
    )
    .unwrap();
    let sig = CallSignature {
        args: vec![Shape::Number, Shape::Bool],
        result: Some(Shape::Number),
    };
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();

    // Warm the template and pooled VM.
    let warm = engine
        .call_stateless(
            &module,
            "burst",
            &[Value::Number(16.0), Value::Bool(false)],
            Some(&sig),
        )
        .unwrap();
    assert_eq!(
        Value::from_bytes(&warm.value_bytes).unwrap(),
        Value::Number(55.0)
    );

    let baseline_live = LIVE_BYTES.load(Ordering::Relaxed);

    // Allocate 4 MiB inside a turn; on return, the turn's ArrayBuffer must already be freed.
    let out = engine
        .call_stateless(
            &module,
            "burst",
            &[Value::Number((4 << 20) as f64), Value::Bool(false)],
            Some(&sig),
        )
        .unwrap();
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::Number(55.0)
    );
    assert!(engine.last_charged_bytes() >= (4 << 20));
    drop(out);
    let retained_ok = LIVE_BYTES.load(Ordering::Relaxed) - baseline_live;
    assert!(
        retained_ok < (128 << 10),
        "idle engine retained {retained_ok} bytes after 4 MiB ArrayBuffer turn"
    );

    // Same guarantee when a turn throws an ordinary JS exception after allocating 4 MiB.
    let err = engine
        .call_stateless(
            &module,
            "burst",
            &[Value::Number((4 << 20) as f64), Value::Bool(true)],
            Some(&sig),
        )
        .unwrap_err();
    drop(err);
    let retained_err = LIVE_BYTES.load(Ordering::Relaxed) - baseline_live;
    assert!(
        retained_err < (128 << 10),
        "idle engine retained {retained_err} bytes after throwing 4 MiB ArrayBuffer turn"
    );

    // Template-owned buffer (`templateBuf`) must remain intact on subsequent calls!
    let verify = engine
        .call_stateless(
            &module,
            "burst",
            &[Value::Number(8.0), Value::Bool(false)],
            Some(&sig),
        )
        .unwrap();
    assert_eq!(
        Value::from_bytes(&verify.value_bytes).unwrap(),
        Value::Number(55.0)
    );
}
