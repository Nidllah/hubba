//! Keeps one misbehaving plugin from taking the whole app down.

use std::panic::{catch_unwind, AssertUnwindSafe};

/// Run `f`; if it panics, return the panic message instead of crashing.
pub fn guard<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|e| {
        e.downcast_ref::<&str>()
            .map(std::string::ToString::to_string)
            .or_else(|| e.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".into())
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn catches_panics() {
        assert_eq!(super::guard(|| 1), Ok(1));
        let r: Result<(), String> = super::guard(|| panic!("boom {}", 1));
        assert_eq!(r, Err("boom 1".into()));
    }
}
