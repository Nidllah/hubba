//! The bridge between the Android app (Kotlin, `Native.kt`) and hubba's network service.
//! Text in, text out: what the texts mean is in `hubba_devices::phone`.

mod look;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hubba_devices::phone::{self, Phone};
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring};
use jni::JNIEnv;

static PHONE: Mutex<Option<Phone>> = Mutex::new(None);

fn phone() -> MutexGuard<'static, Option<Phone>> {
    PHONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s).map(Into::into).map_err(|e| e.to_string())
}

/// To Kotlin. (No memory for a text: null, with Java's own error waiting.)
fn give(env: &JNIEnv, s: &str) -> jstring {
    env.new_string(s)
        .map_or(std::ptr::null_mut(), JString::into_raw)
}

/// What went wrong, or null.
fn outcome(env: &JNIEnv, r: Result<(), String>) -> jstring {
    match r {
        Ok(()) => std::ptr::null_mut(),
        Err(e) => give(env, &e),
    }
}

#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_start<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    data: JString<'l>,
    arrivals: JString<'l>,
    name: JString<'l>,
) -> jstring {
    let mut start = || {
        let mut running = phone();
        if running.is_none() {
            let (data, arrivals) = (text(&mut env, &data)?, text(&mut env, &arrivals)?);
            let name = text(&mut env, &name)?;
            *running = Some(Phone::start(data.into(), arrivals.into(), &name)?);
        }
        Ok(())
    };
    let r = start();
    outcome(&env, r)
}

#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_stop(_: JNIEnv, _: JObject) {
    *phone() = None;
}

#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_networks<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    networks: JString<'l>,
) -> jstring {
    let r = text(&mut env, &networks).and_then(|n| match &*phone() {
        Some(p) => p.set_networks(&n),
        None => Ok(()),
    });
    outcome(&env, r)
}

#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_battery(
    _: JNIEnv,
    _: JObject,
    percent: jint,
    charging: jboolean,
) {
    if let Ok(percent) = u8::try_from(percent) {
        phone::set_battery(percent, charging != 0);
    }
}

#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_ask<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    ask: JString<'l>,
) -> jstring {
    let r = text(&mut env, &ask).and_then(|a| match &*phone() {
        Some(p) => p.command(&a),
        None => Err("hubba isn't running".into()),
    });
    outcome(&env, r)
}

/// Sleeps, so never on the app's main thread.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_await(
    _: JNIEnv,
    _: JObject,
    seen: jlong,
    most_ms: jlong,
) -> jlong {
    let most = Duration::from_millis(u64::try_from(most_ms).unwrap_or(0));
    phone::wait(seen.cast_unsigned(), most).cast_signed()
}

#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_state(env: JNIEnv, _: JObject) -> jstring {
    let state = phone().as_ref().map_or("{}".into(), Phone::state);
    give(&env, &state)
}

#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_happened(
    env: JNIEnv,
    _: JObject,
) -> jstring {
    give(&env, &phone::take_happened())
}

/// What to draw with (see [`look`]). Null if there is no such theme.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_look<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    theme: JString<'l>,
) -> jstring {
    let look = text(&mut env, &theme).ok().and_then(|t| look::describe(&t));
    look.map_or(std::ptr::null_mut(), |l| give(&env, &l))
}

/// A font or a picture that [`look`] names. Null if the theme has none.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_lookFile<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    theme: JString<'l>,
    name: JString<'l>,
) -> jbyteArray {
    let (theme, name) = (text(&mut env, &theme), text(&mut env, &name));
    let file = theme
        .ok()
        .zip(name.ok())
        .and_then(|(t, n)| look::file(&t, &n));
    file.and_then(|f| env.byte_array_from_slice(f).ok())
        .map_or(std::ptr::null_mut(), |a| a.into_raw())
}
