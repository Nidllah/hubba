//! The functions hubba gives a plugin (see `ABI.md`), wrapped so the rest of the crate
//! never touches pointers.
//!
//! Outside WebAssembly (e.g. `cargo test` of a plugin on your computer) a small fake hubba
//! stands in: files live in memory, the log goes to stderr. So plugin logic can be unit
//! tested like any Rust code.

#[cfg(target_arch = "wasm32")]
mod imports {
    #[link(wasm_import_module = "hubba")]
    unsafe extern "C" {
        pub fn input_read(ptr: *mut u8);
        pub fn output_write(ptr: *const u8, len: i32);
        pub fn result_read(ptr: *mut u8);
        pub fn log(level: i32, ptr: *const u8, len: i32);
        pub fn panic(ptr: *const u8, len: i32);
        pub fn store_read(name: *const u8, name_len: i32) -> i32;
        pub fn store_write(name: *const u8, name_len: i32, ptr: *const u8, len: i32) -> i32;
        pub fn store_replace(name: *const u8, name_len: i32, ptr: *const u8, len: i32) -> i32;
        pub fn store_generation(name: *const u8, name_len: i32) -> i64;
        pub fn store_hold(name: *const u8, name_len: i32) -> i32;
        pub fn store_release(name: *const u8, name_len: i32);
        pub fn now_ms() -> i64;
        pub fn random() -> i64;
        pub fn request_repaint();
        pub fn set_location(ptr: *const u8, len: i32);
        pub fn set_nav_status(kind: i32, count: i32);
        pub fn set_search_revision(revision: i64);

        pub fn ui_text(ptr: *const u8, len: i32, style: i32);
        pub fn ui_section(ptr: *const u8, len: i32);
        pub fn ui_button(ptr: *const u8, len: i32, style: i32) -> i32;
        pub fn ui_toggle(ptr: *const u8, len: i32, on: i32) -> i32;
        pub fn ui_checkbox(ptr: *const u8, len: i32, on: i32) -> i32;
        pub fn ui_text_input(hp: *const u8, hl: i32, vp: *const u8, vl: i32, flags: i32) -> i32;
        pub fn ui_slider(ptr: *const u8, len: i32, v: f64, min: f64, max: f64, step: f64) -> f64;
        pub fn ui_progress(fraction: f32, ptr: *const u8, len: i32);
        pub fn ui_chip(ptr: *const u8, len: i32, colour: i32, flags: i32) -> i32;
        pub fn ui_hyperlink(tp: *const u8, tl: i32, up: *const u8, ul: i32);
        pub fn ui_web(up: *const u8, ul: i32, height: f32);
        pub fn ui_separator();
        pub fn ui_space(px: f32);
        pub fn ui_tooltip(ptr: *const u8, len: i32);
        pub fn ui_last(what: i32) -> i32;
        pub fn ui_available_width() -> f32;
        pub fn ui_begin(kind: i32, width: f32);
        pub fn ui_end();

        pub fn http_request(ptr: *const u8, len: i32) -> i64;
        pub fn http_poll(handle: i64) -> i32;
        pub fn http_wait(handle: i64, timeout_ms: i64) -> i32;

        pub fn ws_open(ptr: *const u8, len: i32) -> i64;
        pub fn ws_send(handle: i64, ptr: *const u8, len: i32) -> i32;
        pub fn ws_poll(handle: i64) -> i32;
        pub fn ws_wait(handle: i64, timeout_ms: i64) -> i32;
        pub fn ws_closed(handle: i64) -> i32;
        pub fn ws_close(handle: i64);
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::imports as h;

    // Lengths fit in i32: wasm32 memory is at most 4 GB and hubba limits it to 256 MB.
    fn len(bytes: &[u8]) -> i32 {
        i32::try_from(bytes.len()).unwrap_or(i32::MAX)
    }

    fn take_result(n: i32) -> Option<Vec<u8>> {
        let n = usize::try_from(n).ok()?;
        let mut buf = vec![0u8; n];
        unsafe { h::result_read(buf.as_mut_ptr()) };
        Some(buf)
    }

    pub fn input(n: usize) -> Vec<u8> {
        let mut buf = vec![0u8; n];
        unsafe { h::input_read(buf.as_mut_ptr()) };
        buf
    }

    pub fn output(bytes: &[u8]) {
        unsafe { h::output_write(bytes.as_ptr(), len(bytes)) };
    }

    pub fn log(level: i32, text: &str) {
        unsafe { h::log(level, text.as_ptr(), len(text.as_bytes())) };
    }

    pub fn panic(text: &str) {
        unsafe { h::panic(text.as_ptr(), len(text.as_bytes())) };
    }

    pub fn store_read(name: &str) -> Option<Vec<u8>> {
        take_result(unsafe { h::store_read(name.as_ptr(), len(name.as_bytes())) })
    }

    pub fn store_write(name: &str, bytes: &[u8]) -> bool {
        unsafe {
            h::store_write(
                name.as_ptr(),
                len(name.as_bytes()),
                bytes.as_ptr(),
                len(bytes),
            ) == 0
        }
    }

    /// [`store_write`] that keeps the old file beside the new one.
    pub fn store_replace(name: &str, bytes: &[u8]) -> bool {
        unsafe {
            h::store_replace(
                name.as_ptr(),
                len(name.as_bytes()),
                bytes.as_ptr(),
                len(bytes),
            ) == 0
        }
    }

    pub fn store_generation(name: &str) -> i64 {
        unsafe { h::store_generation(name.as_ptr(), len(name.as_bytes())) }
    }

    /// Nobody else can save the file until [`store_release`].
    pub fn store_hold(name: &str) {
        // If someone else keeps it for too long, hubba saves what is written later.
        let _ = unsafe { h::store_hold(name.as_ptr(), len(name.as_bytes())) };
    }

    pub fn store_release(name: &str) {
        unsafe { h::store_release(name.as_ptr(), len(name.as_bytes())) };
    }

    pub fn now_ms() -> i64 {
        unsafe { h::now_ms() }
    }

    pub fn random() -> u64 {
        unsafe { h::random() }.cast_unsigned()
    }

    pub fn request_repaint() {
        unsafe { h::request_repaint() };
    }

    pub fn set_location(text: &str) {
        unsafe { h::set_location(text.as_ptr(), len(text.as_bytes())) };
    }

    pub fn set_nav_status(kind: i32, count: i32) {
        unsafe { h::set_nav_status(kind, count) };
    }

    pub fn set_search_revision(revision: i64) {
        unsafe { h::set_search_revision(revision) };
    }

    pub fn ui_text(text: &str, style: i32) {
        unsafe { h::ui_text(text.as_ptr(), len(text.as_bytes()), style) };
    }

    pub fn ui_section(text: &str) {
        unsafe { h::ui_section(text.as_ptr(), len(text.as_bytes())) };
    }

    pub fn ui_button(text: &str, style: i32) -> bool {
        unsafe { h::ui_button(text.as_ptr(), len(text.as_bytes()), style) != 0 }
    }

    pub fn ui_toggle(text: &str, on: bool) -> bool {
        unsafe { h::ui_toggle(text.as_ptr(), len(text.as_bytes()), i32::from(on)) != 0 }
    }

    pub fn ui_checkbox(text: &str, on: bool) -> bool {
        unsafe { h::ui_checkbox(text.as_ptr(), len(text.as_bytes()), i32::from(on)) != 0 }
    }

    /// The new text if it was edited.
    pub fn ui_text_input(hint: &str, value: &str, flags: i32) -> Option<String> {
        let n = unsafe {
            h::ui_text_input(
                hint.as_ptr(),
                len(hint.as_bytes()),
                value.as_ptr(),
                len(value.as_bytes()),
                flags,
            )
        };
        take_result(n).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    pub fn ui_slider(text: &str, v: f64, min: f64, max: f64, step: f64) -> f64 {
        unsafe { h::ui_slider(text.as_ptr(), len(text.as_bytes()), v, min, max, step) }
    }

    pub fn ui_progress(fraction: f32, text: &str) {
        unsafe { h::ui_progress(fraction, text.as_ptr(), len(text.as_bytes())) };
    }

    pub fn ui_chip(text: &str, colour: i32, flags: i32) -> bool {
        unsafe { h::ui_chip(text.as_ptr(), len(text.as_bytes()), colour, flags) != 0 }
    }

    pub fn ui_web(url: &str, height: f32) {
        unsafe { h::ui_web(url.as_ptr(), len(url.as_bytes()), height) };
    }

    pub fn ui_hyperlink(text: &str, url: &str) {
        unsafe {
            h::ui_hyperlink(
                text.as_ptr(),
                len(text.as_bytes()),
                url.as_ptr(),
                len(url.as_bytes()),
            );
        }
    }

    pub fn ui_separator() {
        unsafe { h::ui_separator() };
    }

    pub fn ui_space(px: f32) {
        unsafe { h::ui_space(px) };
    }

    pub fn ui_tooltip(text: &str) {
        unsafe { h::ui_tooltip(text.as_ptr(), len(text.as_bytes())) };
    }

    pub fn ui_last(what: i32) -> bool {
        unsafe { h::ui_last(what) != 0 }
    }

    pub fn ui_available_width() -> f32 {
        unsafe { h::ui_available_width() }
    }

    pub fn ui_begin(kind: i32, width: f32) {
        unsafe { h::ui_begin(kind, width) };
    }

    pub fn ui_end() {
        unsafe { h::ui_end() };
    }

    pub fn http_request(json: &[u8]) -> i64 {
        unsafe { h::http_request(json.as_ptr(), len(json)) }
    }

    /// The answer (JSON) once it has arrived.
    pub fn http_poll(handle: i64) -> Option<Vec<u8>> {
        take_result(unsafe { h::http_poll(handle) })
    }

    pub fn http_wait(handle: i64, timeout_ms: i64) -> Option<Vec<u8>> {
        take_result(unsafe { h::http_wait(handle, timeout_ms) })
    }

    pub fn ws_open(json: &[u8]) -> i64 {
        unsafe { h::ws_open(json.as_ptr(), len(json)) }
    }

    pub fn ws_send(handle: i64, text: &str) -> bool {
        unsafe { h::ws_send(handle, text.as_ptr(), len(text.as_bytes())) == 0 }
    }

    /// The next message, or why there is none ([`super::WS_CLOSED`]).
    pub fn ws_poll(handle: i64) -> Result<Vec<u8>, i32> {
        let n = unsafe { h::ws_poll(handle) };
        take_result(n).ok_or(n)
    }

    pub fn ws_wait(handle: i64, timeout_ms: i64) -> Result<Vec<u8>, i32> {
        let n = unsafe { h::ws_wait(handle, timeout_ms) };
        take_result(n).ok_or(n)
    }

    pub fn ws_closed(handle: i64) -> Option<Vec<u8>> {
        take_result(unsafe { h::ws_closed(handle) })
    }

    pub fn ws_close(handle: i64) {
        unsafe { h::ws_close(handle) };
    }
}

/// The fake hubba for native builds (tests).
#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static FILES: RefCell<HashMap<String, (Vec<u8>, i64)>> = RefCell::new(HashMap::new());
    }

    pub fn input(_n: usize) -> Vec<u8> {
        Vec::new()
    }

    pub fn output(_bytes: &[u8]) {}

    pub fn log(level: i32, text: &str) {
        eprintln!("plugin log {level}: {text}");
    }

    pub fn panic(_text: &str) {}

    pub fn store_read(name: &str) -> Option<Vec<u8>> {
        FILES.with(|f| f.borrow().get(name).map(|(b, _)| b.clone()))
    }

    pub fn store_write(name: &str, bytes: &[u8]) -> bool {
        if serde_json::from_slice::<serde_json::Value>(bytes).is_err() {
            return false;
        }
        FILES.with(|f| {
            let mut f = f.borrow_mut();
            let generation = f.get(name).map_or(0, |(_, g)| g + 1);
            f.insert(name.to_owned(), (bytes.to_vec(), generation));
        });
        true
    }

    pub fn store_replace(name: &str, bytes: &[u8]) -> bool {
        FILES.with(|f| {
            let mut f = f.borrow_mut();
            let old = f.get(name).cloned();
            f.extend(old.map(|old| (format!("{name}.broken"), old)));
        });
        store_write(name, bytes)
    }

    pub fn store_generation(name: &str) -> i64 {
        FILES.with(|f| f.borrow().get(name).map_or(-1, |(_, g)| *g))
    }

    // The files are this thread's own: nobody else saves them.
    pub fn store_hold(_name: &str) {}
    pub fn store_release(_name: &str) {}

    pub fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    pub fn random() -> u64 {
        use std::hash::{BuildHasher, RandomState};
        RandomState::new().hash_one(now_ms())
    }

    pub fn request_repaint() {}

    pub fn set_location(_text: &str) {}

    pub fn set_nav_status(_kind: i32, _count: i32) {}

    pub fn set_search_revision(_revision: i64) {}

    // Outside hubba nothing is drawn and nothing is ever clicked.
    pub fn ui_text(_text: &str, _style: i32) {}
    pub fn ui_section(_text: &str) {}
    pub fn ui_button(_text: &str, _style: i32) -> bool {
        false
    }
    pub fn ui_toggle(_text: &str, on: bool) -> bool {
        on
    }
    pub fn ui_checkbox(_text: &str, on: bool) -> bool {
        on
    }
    pub fn ui_text_input(_hint: &str, _value: &str, _flags: i32) -> Option<String> {
        None
    }
    pub fn ui_slider(_text: &str, v: f64, _min: f64, _max: f64, _step: f64) -> f64 {
        v
    }
    pub fn ui_progress(_fraction: f32, _text: &str) {}
    pub fn ui_chip(_text: &str, _colour: i32, _flags: i32) -> bool {
        false
    }
    pub fn ui_hyperlink(_text: &str, _url: &str) {}
    pub fn ui_web(_url: &str, _height: f32) {}
    pub fn ui_separator() {}
    pub fn ui_space(_px: f32) {}
    pub fn ui_tooltip(_text: &str) {}
    pub fn ui_last(_what: i32) -> bool {
        false
    }
    pub fn ui_available_width() -> f32 {
        600.0
    }
    pub fn ui_begin(_kind: i32, _width: f32) {}
    pub fn ui_end() {}

    // No network outside hubba: every request fails at once.
    pub fn http_request(_json: &[u8]) -> i64 {
        0
    }
    #[expect(clippy::unnecessary_wraps, reason = "same signature as inside hubba")]
    pub fn http_poll(_handle: i64) -> Option<Vec<u8>> {
        Some(br#"{"error": "no network outside hubba"}"#.to_vec())
    }
    pub fn http_wait(handle: i64, _timeout_ms: i64) -> Option<Vec<u8>> {
        http_poll(handle)
    }

    pub fn ws_open(_json: &[u8]) -> i64 {
        0
    }
    pub fn ws_send(_handle: i64, _text: &str) -> bool {
        false
    }
    pub fn ws_poll(_handle: i64) -> Result<Vec<u8>, i32> {
        Err(super::WS_CLOSED)
    }
    pub fn ws_wait(handle: i64, _timeout_ms: i64) -> Result<Vec<u8>, i32> {
        ws_poll(handle)
    }
    pub fn ws_closed(handle: i64) -> Option<Vec<u8>> {
        http_poll(handle)
    }
    pub fn ws_close(_handle: i64) {}
}

/// `ws_poll`: the connection is closed, `ws_closed` says why.
pub const WS_CLOSED: i32 = -3;

pub use imp::*;
