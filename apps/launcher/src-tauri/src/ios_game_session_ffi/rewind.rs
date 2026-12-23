use super::*;
export!(
    nostyra_game_rewind_enable(megabytes: i32) -> bool,
    session(|s| Ok(s.enable_rewind(megabytes)))
);
export!(
    nostyra_game_rewind_capture() -> bool,
    session(|s| Ok(s.capture_rewind()))
);
export!(
    nostyra_game_rewind_step() -> i32,
    session(|s| Ok(s.step_rewind() as i32))
);
