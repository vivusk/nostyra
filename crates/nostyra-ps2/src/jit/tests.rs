//! Random programs, run by the interpreter and translated: everything must be the same
//! afterwards.

mod numbers;
mod processor;
mod unit;

/// Tries all seeds from 1 to `count`, in parts at the same time where that is possible;
/// each part gives the first failure it finds.
fn try_parts(count: u64, part: impl Fn(&[u64]) -> Option<String> + Sync) {
    let seeds: Vec<u64> = (1..=count)
        .map(|n| n.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .collect();
    #[cfg(target_arch = "wasm32")]
    let failures: Vec<String> = {
        say_what_failed();
        part(&seeds).into_iter().collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let failures: Vec<String> = std::thread::scope(|scope| {
        let part = &part;
        let parts = seeds.chunks(seeds.len() / 4);
        let parts: Vec<_> = parts
            .map(|seeds| scope.spawn(move || part(seeds)))
            .collect();
        let parts = parts.into_iter();
        parts.filter_map(|part| part.join().unwrap()).collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// WebAssembly alone has no way to print.
#[cfg(target_arch = "wasm32")]
#[allow(unsafe_code)]
fn say_what_failed() {
    #[link(wasm_import_module = "test")]
    unsafe extern "C" {
        fn say(text: *const u8, bytes: usize);
    }
    std::panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        // SAFETY: the host only reads the text.
        unsafe { say(text.as_ptr(), text.len()) };
    }));
}
