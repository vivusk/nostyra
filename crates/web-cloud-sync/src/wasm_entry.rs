//! The module as the page's worker sees it (`sync-worker.ts`): put a request where `request`
//! says, call `run` through `WebAssembly.promising`, fetch the answer from `response`.
//! `stop` may be called while `run` is suspended.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once, PoisonError};

use cloud_sync::{SyncPhase, SyncProgress};

use crate::{answer, Answer, Request, Roots};

/// The folders as the worker mounts them.
const DATA: &str = "/data";
const FOLDER: &str = "/cloud";

/// The request until `run` takes it, then the answer.
static MESSAGE: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static PROGRESS: Mutex<Option<Arc<SyncProgress>>> = Mutex::new(None);
static SETUP: Once = Once::new();

/// Where the `len` bytes of the request go.
#[no_mangle]
pub extern "C" fn request(len: usize) -> *mut u8 {
    let mut message = MESSAGE.lock().unwrap_or_else(PoisonError::into_inner);
    *message = vec![0; len];
    message.as_mut_ptr()
}

/// Does the request; the length of the answer.
#[no_mangle]
pub extern "C" fn run() -> usize {
    SETUP.call_once(|| {
        let _ = tracing::subscriber::set_global_default(crate::console_log::ConsoleLog);
        std::panic::set_hook(Box::new(|panic| web_disk::log(0, &panic.to_string())));
    });
    let request = std::mem::take(&mut *MESSAGE.lock().unwrap_or_else(PoisonError::into_inner));
    let answer = match serde_json::from_slice::<Request>(&request) {
        Ok(request) => with_progress(|progress| {
            let roots = Roots {
                data: PathBuf::from(DATA),
                folder: PathBuf::from(FOLDER),
            };
            answer(&roots, request, progress)
        }),
        Err(error) => Answer::Skipped {
            reason: format!("bad request: {error}"),
        },
    };
    let answer = serde_json::to_vec(&answer).unwrap_or_default();
    let len = answer.len();
    *MESSAGE.lock().unwrap_or_else(PoisonError::into_inner) = answer;
    len
}

/// Where the answer is.
#[no_mangle]
pub extern "C" fn response() -> *const u8 {
    MESSAGE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ptr()
}

/// Stops the running sync at the next file or piece of one. 1: it is just putting files in
/// their places and finishes that first.
#[no_mangle]
pub extern "C" fn stop() -> u32 {
    let progress = PROGRESS.lock().unwrap_or_else(PoisonError::into_inner);
    let progress = progress.as_deref();
    progress.map_or(0, |progress| {
        u32::from(progress.cancel_and_phase() == SyncPhase::Applying)
    })
}

/// The locks are never held during `job`: it is suspended, and `stop` comes in meanwhile.
fn with_progress<T>(job: impl FnOnce(&SyncProgress) -> T) -> T {
    let progress = Arc::new(SyncProgress::new());
    *PROGRESS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&progress));
    let result = job(&progress);
    *PROGRESS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    result
}
