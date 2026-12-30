//! Clocks.

/// Seconds, for measuring only.
#[cfg(not(target_arch = "wasm32"))]
pub fn seconds() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Seconds, for what decides something.
#[cfg(not(target_arch = "wasm32"))]
pub fn now() -> f64 {
    seconds()
}

#[cfg(target_arch = "wasm32")]
pub fn now() -> f64 {
    use wasm_bindgen::prelude::wasm_bindgen;
    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = performance, js_name = now)]
        fn milliseconds() -> f64;
    }
    milliseconds() / 1e3
}

/// Not worth a call to the page.
#[cfg(target_arch = "wasm32")]
pub fn seconds() -> f64 {
    0.0
}
