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
        pub fn store_generation(name: *const u8, name_len: i32) -> i64;
        pub fn now_ms() -> i64;
        pub fn random() -> i64;
        pub fn request_repaint();
        pub fn set_location(ptr: *const u8, len: i32);
        pub fn set_nav_status(kind: i32, count: i32);
        pub fn set_search_revision(revision: i64);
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

    pub fn store_generation(name: &str) -> i64 {
        unsafe { h::store_generation(name.as_ptr(), len(name.as_bytes())) }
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

    pub fn store_generation(name: &str) -> i64 {
        FILES.with(|f| f.borrow().get(name).map_or(-1, |(_, g)| *g))
    }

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
}

pub use imp::*;
