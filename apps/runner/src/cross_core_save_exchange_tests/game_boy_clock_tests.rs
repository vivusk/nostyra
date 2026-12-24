//! The clock of Game Boy cartridges (MBC3), which both cores keep in `rtc.bin`.

use super::*;

/// Seconds, minutes, hours, days and the day's high bits (each u32), then the same
/// latched and the Unix time.
const GB_CLOCK_BYTES: usize = 48;

/// The Game Boy cartridge clock goes on in the other core, from the same `rtc.bin`.
#[test]
fn cross_core_save_exchange_game_boy_clock_both_ways() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !available(["mgba", "nostyra_gb"]) {
        return;
    }
    for cores in [["mgba", "nostyra_gb"], ["nostyra_gb", "mgba"]] {
        let data = scratch("exchange-gb-clock");
        let game = Game {
            system: &GB,
            rom: test_rom("gb"),
            data: data.path(),
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        // 5 days, 03:20:10, saved an hour ago.
        let registers = [10u32, 20, 3, 5, 0].map(u32::to_le_bytes).concat();
        let saved_at = (now.as_secs() - 3600).to_le_bytes();
        let clock = [&registers[..], &registers, &saved_at].concat();
        assert_eq!(clock.len(), GB_CLOCK_BYTES);
        fs::write(game.file("rtc.bin"), &clock).unwrap();
        for core in [cores[0], cores[1], cores[0]] {
            let before = fs::read(game.file("rtc.bin")).unwrap();
            game.play(core, |session| {
                assert_eq!(session.rtc_mut().unwrap(), before, "{core} loads it");
                run(session, HeldInput::None, 30);
            });
            let after = fs::read(game.file("rtc.bin")).unwrap();
            assert_eq!(after.len(), GB_CLOCK_BYTES, "{core}");
            let register = |i: usize| after[i * 4];
            assert_eq!(
                [register(1), register(2), register(3)],
                [20, 4, 5],
                "{cores:?}: minute, hour and day after {core}"
            );
        }
        let clocks = game.backups();
        let clocks = clocks.iter().filter(|name| name.starts_with("rtc.bin"));
        assert_eq!(clocks.count(), 2, "one backup for each core");
    }
}
