use super::*;

unsafe fn valid(env: JNIEnv, stamp: JLongArray) -> bool {
    if array_len(env, stamp) == 3 {
        return true;
    }
    throw_refusal(env, "screen record requires three words");
    false
}

unsafe fn publish(env: JNIEnv, stamp: JLongArray, incarnation: u64, revision: u64, value: u8) {
    let set: extern "C" fn(JNIEnv, JLongArray, JSize, JSize, *const JLong) =
        std::mem::transmute(env_fn(env, FN_SET_LONG_ARRAY_REGION));
    let words = [incarnation as JLong, revision as JLong, JLong::from(value)];
    set(env, stamp, 0, 3, words.as_ptr());
}

#[cfg(exact_wakelock)]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_power_WakeNative_takeDelta(
    env: JNIEnv,
    class: JClass,
    handle: JLong,
    stamp: JLongArray,
) -> JByteArray {
    if handle == 0 || !valid(env, stamp) {
        return ptr::null_mut();
    }
    let delta = Java_exact_android_Native_takeDelta(env, class, handle);
    if !raw::exception_pending(env) {
        let wake = (*(handle as *const Session)).engine.wakelock();
        publish(env, stamp, wake.incarnation, wake.revision, wake.held as u8);
    }
    delta
}

#[cfg(exact_orientationlock)]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_OrientationNative_sample(
    env: JNIEnv,
    _: JClass,
    handle: JLong,
    base: JInt,
    natural: JInt,
    observed: JInt,
    stamp: JLongArray,
) -> JBoolean {
    if handle == 0 || !valid(env, stamp) {
        return 0;
    }
    let engine = &mut (*(handle as *mut Session)).engine;
    let Some(o) = engine.observe_orientation(base as u8, 15, natural as u8, observed as u8) else {
        return 0;
    };
    publish(env, stamp, o.incarnation, o.revision, o.mask);
    1
}
