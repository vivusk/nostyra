use super::*;
export!(
    nostyra_game_analog_pad(enabled: bool) -> bool,
    session(|s| Ok(s.analog_pad(enabled)))
);
export!(
    nostyra_game_sticks(lx: i32, ly: i32, rx: i32, ry: i32) -> (),
    session(|s| {
        s.sticks([lx, ly, rx, ry]);
        Ok(())
    })
);
export!(
    nostyra_game_pen(x: i32, y: i32) -> bool,
    session(|s| Ok(s.pen((x >= 0 && y >= 0).then_some([x, y]))))
);
export!(
    nostyra_game_lid(closed: bool) -> bool,
    session(|s| Ok(s.lid(closed)))
);
export!(
    nostyra_game_grip(index: u32) -> bool,
    session(|s| Ok(s.grip(index as usize)))
);
export!(
    nostyra_game_rumble() -> u32,
    session(|s| Ok(s.rumble()))
);
#[cfg(debug_assertions)]
export!(
    nostyra_game_take_core_messages() -> *mut c_char,
    session(|s| owned(Some(s.core.take_core_messages().join("\n"))))
);
#[cfg(debug_assertions)]
export!(
    nostyra_game_system_ram(len: *mut usize) -> *const u8,
    session(|s| {
        if len.is_null() {
            return Err("Missing RAM length".into());
        }
        let ram = s.core.system_ram().unwrap_or_default();
        // SAFETY: caller supplies writable size_t storage, RAM borrowed until next core call.
        unsafe {
            len.write(ram.len());
        }
        Ok(if ram.is_empty() {
            ptr::null()
        } else {
            ram.as_ptr()
        })
    })
);
