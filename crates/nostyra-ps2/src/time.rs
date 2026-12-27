//! Seconds, for measuring only.

#[cfg(not(target_arch = "wasm32"))]
pub fn seconds() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// There is no clock without the page's help.
#[cfg(target_arch = "wasm32")]
pub fn seconds() -> f64 {
    0.0
}
