use super::*;
export!(
    nostyra_game_state_slots() -> i32,
    session(|s| Ok(s.slots.occupied()))
);
export!(
    nostyra_game_state(slot: i32, load: bool) -> i32,
    session(|s| s.state(slot, load))
);
export!(
    nostyra_game_state_slot_range() -> i32,
    session(|s| Ok(s.range()))
);
export!(
    nostyra_game_state_notice() -> *mut c_char,
    session(|s| owned(s.slots.take_notice()))
);
export!(
    nostyra_game_state_thumbnail(slot: i32) -> *mut c_char,
    session(|s| {
        let path = s.slots.thumbnail(slot);
        owned(path.map(|path| path.to_string_lossy().into_owned()))
    })
);
