//! What the page's worker does for the module (imports `nostyra_host`). Texts and bytes go
//! over as address and length. A call that has an answer longer than a number keeps it until
//! [`take`] copies it. Numbers are `f64`: whole up to 2^53, and no BigInt in the way.

use std::io;
use std::time::Duration;

/// Calls of the worker, numbered as in `host-files.ts`.
#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum Op {
    Stat = 1,
    List = 2,
    CreateDirs = 3,
    RemoveFile = 4,
    RemoveDir = 5,
    Rename = 6,
    OpenRead = 7,
    ReadAt = 8,
    CloseRead = 9,
    Create = 10,
    Append = 11,
    Commit = 12,
    Discard = 13,
    Fetch = 14,
}

#[link(wasm_import_module = "nostyra_host")]
extern "C" {
    /// Suspends the module until the worker has an answer: a number from 0, or minus one of
    /// the codes of [`error`].
    fn call(
        op: u32,
        text: *const u8,
        text_len: usize,
        data: *const u8,
        data_len: usize,
        number: f64,
    ) -> f64;
    /// Copies the answer that was kept, exactly `len` bytes.
    fn take(to: *mut u8, len: usize);
    /// Milliseconds since 1970.
    fn clock() -> f64;
    /// `Date.getTimezoneOffset`.
    fn zone() -> f64;
    /// Milliseconds since the worker started; never goes back.
    fn running() -> f64;
    fn random(to: *mut u8, len: usize);
    fn print(level: u32, text: *const u8, len: usize);
}

/// `text` and `data` as the operation wants them; `number` too.
pub(crate) fn ask(op: Op, text: &str, data: &[u8], number: u64) -> io::Result<u64> {
    // SAFETY: both ranges are readable for the whole call: the module is suspended, and the
    // borrows live on. The worker only reads them.
    let answer = unsafe {
        call(
            op as u32,
            text.as_ptr(),
            text.len(),
            data.as_ptr(),
            data.len(),
            number as f64,
        )
    };
    if answer < 0.0 {
        return Err(error(-answer as u32));
    }
    Ok(answer as u64)
}

/// Like [`ask`], for operations whose number is the length of an answer that is kept.
pub(crate) fn ask_bytes(op: Op, text: &str, data: &[u8], number: u64) -> io::Result<Vec<u8>> {
    let len = ask(op, text, data, number)?;
    let len = usize::try_from(len).map_err(io::Error::other)?;
    let mut bytes = vec![0u8; len];
    // SAFETY: `bytes` has `len` writable bytes, the length the worker keeps.
    unsafe { take(bytes.as_mut_ptr(), len) };
    Ok(bytes)
}

fn error(code: u32) -> io::Error {
    let kind = match code {
        1 => io::ErrorKind::NotFound,
        2 => io::ErrorKind::PermissionDenied,
        3 => io::ErrorKind::StorageFull,
        4 => io::ErrorKind::Interrupted,
        5 => io::ErrorKind::ResourceBusy,
        6 => io::ErrorKind::TimedOut,
        7 => io::ErrorKind::ConnectionRefused,
        8 => io::ErrorKind::InvalidInput,
        _ => return io::Error::other("the browser refused the file access"),
    };
    kind.into()
}

pub(crate) fn unix_millis() -> u64 {
    // SAFETY: takes nothing and only returns a number.
    unsafe { clock() as u64 }
}

pub(crate) fn utc_minus_local_minutes() -> i64 {
    // SAFETY: as in `unix_millis`.
    unsafe { zone() as i64 }
}

pub(crate) fn running_for() -> Duration {
    // SAFETY: as in `unix_millis`.
    Duration::from_secs_f64(unsafe { running() }.max(0.0) / 1000.0)
}

/// Fills `bytes` from the browser's random source.
pub fn fill_random(bytes: &mut [u8]) -> io::Result<()> {
    // SAFETY: `bytes` is writable for its whole length.
    unsafe { random(bytes.as_mut_ptr(), bytes.len()) };
    Ok(())
}

/// A line for the browser's console; `level` 0 = error, 1 = warning, else information.
pub fn log(level: u32, text: &str) {
    // SAFETY: `text` is readable for its whole length, and the worker only reads it.
    unsafe { print(level, text.as_ptr(), text.len()) };
}

/// What a request came back with.
pub struct Fetched {
    /// Status, headers and the like, as JSON.
    pub head: Vec<u8>,
    pub body: Vec<u8>,
}

/// Sends the request described by `head` (JSON) with `body`.
pub fn fetch(head: &str, body: &[u8]) -> io::Result<Fetched> {
    let mut bytes = ask_bytes(Op::Fetch, head, body, 0)?;
    let len: [u8; 4] = bytes
        .get(..4)
        .and_then(|len| len.try_into().ok())
        .ok_or(io::ErrorKind::UnexpectedEof)?;
    let body_at = 4 + u32::from_le_bytes(len) as usize;
    if body_at > bytes.len() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let body = bytes.split_off(body_at);
    Ok(Fetched {
        head: bytes.split_off(4),
        body,
    })
}
