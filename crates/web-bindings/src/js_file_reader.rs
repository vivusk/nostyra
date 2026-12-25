//! wasm32 only: a registered content file read through its JS `read_at(offset, len)`
//! callback (a Worker's `FileReaderSync` over a `File` slice), a page at a time.

use std::cell::RefCell;
use std::io;

use content_file_source::{ContentFile, PagedFile, ReadAt};
use wasm_bindgen::JsValue;

thread_local! {
    static READERS: RefCell<Vec<js_sys::Function>> = const { RefCell::new(Vec::new()) };
}

/// Keeps `read_at` and returns its number.
pub fn push_reader(read_at: js_sys::Function) -> usize {
    READERS.with(|readers| {
        let mut readers = readers.borrow_mut();
        readers.push(read_at);
        readers.len() - 1
    })
}

/// Releases every callback (open files then fail with "file reader released").
pub fn clear_readers() {
    READERS.with(|readers| readers.borrow_mut().clear());
}

/// Opens reader number `reader`, a file of `len` bytes.
pub fn open_reader(reader: usize, len: u64) -> ContentFile {
    Box::new(PagedFile::new(JsReader(reader), len))
}

/// Only a number, so it is `Send` like every content file.
struct JsReader(usize);

impl ReadAt for JsReader {
    fn read_at(&mut self, offset: u64, size: usize) -> io::Result<Vec<u8>> {
        let chunk = READERS.with(|readers| {
            let readers = readers.borrow();
            let read_at = readers
                .get(self.0)
                .ok_or_else(|| io::Error::other("file reader released"))?;
            read_at
                .call2(
                    &JsValue::NULL,
                    &JsValue::from_f64(offset as f64),
                    &JsValue::from_f64(size as f64),
                )
                .map_err(|err| io::Error::other(format!("read_at failed: {err:?}")))
        })?;
        Ok(js_sys::Uint8Array::new(&chunk).to_vec())
    }
}
