//! The bridge between the Android app (Kotlin, `Native.kt`) and hubba's network service and
//! task boards. Text in, text out: what the texts mean is in `hubba_devices::phone` and
//! `hubba_tasks::phone`.

mod look;

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use hubba_core::chat::phone::{Device, Devices, PhoneChat};
use hubba_core::{serde_json::json, PluginContext};
use hubba_devices::phone::{self, Phone};
use hubba_tasks::phone::{example, PhoneTasks, Version};
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring};
use jni::JNIEnv;

static PHONE: Mutex<Option<Phone>> = Mutex::new(None);

/// The app's folder, and what the boards and the network service hand each other.
static HOME: OnceLock<PluginContext> = OnceLock::new();

/// The boards, once somebody asked for them. They stay while the network service rests:
/// the person can go on with them, and it all goes on its way when it is back.
static TASKS: Mutex<Option<PhoneTasks>> = Mutex::new(None);

/// What the app has on its screen: the theme, and how the boards were.
static SHOWN: Mutex<Option<(String, Version)>> = Mutex::new(None);

/// The chat with the assistant on one of the person's computers.
static CHAT: Mutex<Option<PhoneChat>> = Mutex::new(None);

fn chat<R>(f: impl FnOnce(&mut PhoneChat) -> R) -> R {
    let mut chat = CHAT.lock().unwrap_or_else(PoisonError::into_inner);
    f(chat.get_or_insert_default())
}

/// The other devices, while the network service runs.
struct Others;

impl Devices for Others {
    fn paired(&self) -> Vec<Device> {
        phone().as_ref().map_or_default(Devices::paired)
    }

    fn send_text(&self, device: &str, text: &str) -> Result<(), String> {
        let phone = phone();
        let phone = phone.as_ref().ok_or("hubba isn't running")?;
        phone.send_text(device, text)
    }
}

fn home() -> Result<&'static PluginContext, String> {
    HOME.get().ok_or_else(|| "hubba has no folder yet".into())
}

fn tasks<R>(f: impl FnOnce(&mut PhoneTasks) -> R) -> Result<R, String> {
    let home = home()?;
    let mut tasks = TASKS.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(f(tasks.get_or_insert_with(|| PhoneTasks::new(home))))
}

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

/// First of all: the app's own folder. Only the first call counts.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_home<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    data: JString<'l>,
) {
    if let Ok(data) = text(&mut env, &data) {
        HOME.get_or_init(|| PluginContext::new(data).with_background_services(true));
    }
}

#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_start<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    arrivals: JString<'l>,
    name: JString<'l>,
) -> jstring {
    let mut start = || {
        let mut running = phone();
        if running.is_none() {
            let arrivals = text(&mut env, &arrivals)?;
            let name = text(&mut env, &name)?;
            *running = Some(Phone::start(home()?, arrivals.into(), &name)?);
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

/// The boards as they are now, in the colours of `theme`, with what arrived taken in and
/// what changed here on its way. Null if nothing changed since the last call. Works with files, so never on the app's main thread.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_tasks<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    theme: JString<'l>,
) -> jstring {
    let state = text(&mut env, &theme).and_then(|theme| {
        let p = look::palette(&theme).ok_or("no such theme")?;
        tasks(|t| {
            t.tick();
            let now = Some((theme, t.version()));
            let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
            if *shown == now {
                return None;
            }
            *shown = now;
            Some(t.state(&p))
        })
    });
    match state {
        Ok(Some(s)) => give(&env, &s),
        _ => std::ptr::null_mut(),
    }
}

/// What the person did with a task. Returns `{"task": …}`, or `{"wrong": …}`. Not on the
/// main thread either.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_askTasks<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    ask: JString<'l>,
) -> jstring {
    let done = text(&mut env, &ask).and_then(|a| tasks(|t| t.ask(&a))?);
    let answer = match done {
        Ok(task) => json!({ "task": task }),
        Err(wrong) => json!({ "wrong": wrong }),
    };
    give(&env, &answer.to_string())
}

/// What the chat shows (`hubba_core::chat::phone`).
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_chat(env: JNIEnv, _: JObject) -> jstring {
    let state = home().map(|home| chat(|c| c.state(&home.chats(), &Others).to_string()));
    give(&env, &state.unwrap_or_else(|_| "{}".into()))
}

/// What the person did in the chat.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_askChat<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    act: JString<'l>,
) -> jstring {
    let r = text(&mut env, &act).and_then(|act| {
        let hub = home()?.chats();
        chat(|c| c.act(&act, &hub, &Others, phone::changed))
    });
    outcome(&env, r)
}

/// The themes there are, as `[{"id": …, "name": …, "dark": …}]`.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_looks(env: JNIEnv, _: JObject) -> jstring {
    give(&env, &look::all())
}

/// A made-up board in the colours of a theme (`hubba_tasks::phone::example`), or null.
#[no_mangle]
extern "system" fn Java_io_github_nidllah_hubba_Native_lookExample<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    theme: JString<'l>,
) -> jstring {
    let palette = text(&mut env, &theme).ok().and_then(|t| look::palette(&t));
    palette.map_or(std::ptr::null_mut(), |p| give(&env, &example(&p)))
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
