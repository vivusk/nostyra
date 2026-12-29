pub use std::time::Instant;
use std::time::SystemTime;

pub fn system_now() -> SystemTime {
    SystemTime::now()
}

/// Fills `bytes` from the system's random source.
pub fn fill_random(bytes: &mut [u8]) -> std::io::Result<()> {
    getrandom::fill(bytes).map_err(|error| std::io::Error::other(error.to_string()))
}
