pub(crate) const IOS_FFI_EXPORTS: &[(&str, bool)] = &[
    ("nostyra_game_open", false),
    ("nostyra_game_take_error", false),
    ("nostyra_string_free", false),
    ("nostyra_game_frame", false),
    ("nostyra_game_pixels", false),
    ("nostyra_game_audio", false),
    ("nostyra_game_fps", false),
    ("nostyra_game_sample_rate", false),
    ("nostyra_game_recovered", false),
    ("nostyra_game_flush", false),
    ("nostyra_game_close", false),
    ("nostyra_game_achievement_notice", false),
    ("nostyra_game_achievement_idle", false),
    ("nostyra_game_state_slots", false),
    ("nostyra_game_state", false),
    ("nostyra_game_state_slot_range", false),
    ("nostyra_game_state_notice", false),
    ("nostyra_game_state_thumbnail", false),
    ("nostyra_game_rewind_enable", false),
    ("nostyra_game_rewind_capture", false),
    ("nostyra_game_rewind_step", false),
    ("nostyra_game_analog_pad", false),
    ("nostyra_game_sticks", false),
    ("nostyra_game_pen", false),
    ("nostyra_game_lid", false),
    ("nostyra_game_grip", false),
    ("nostyra_game_rumble", false),
    ("nostyra_game_bench_available", false),
    ("nostyra_game_frame_timing", false),
    ("nostyra_app_will_enter_foreground", false),
    ("nostyra_background_work_expired", false),
    ("nostyra_game_take_core_messages", true),
    ("nostyra_game_system_ram", true),
    ("nostyra_test_achievement_run", true),
];
#[cfg(target_os = "ios")]
pub(crate) const fn listed(name: &str) -> bool {
    let mut i = 0;
    while i < IOS_FFI_EXPORTS.len() {
        let (candidate, debug) = IOS_FFI_EXPORTS[i];
        if (!debug || cfg!(debug_assertions)) && candidate.len() == name.len() {
            let mut j = 0;
            while j < name.len() && candidate.as_bytes()[j] == name.as_bytes()[j] {
                j += 1;
            }
            if j == name.len() {
                return true;
            }
        }
        i += 1;
    }
    false
}
