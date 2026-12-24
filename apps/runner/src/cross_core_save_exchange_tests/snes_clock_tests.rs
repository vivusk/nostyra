//! SNES cartridge clocks (S-RTC, RTC-4513): Snes9x and our core keep them in different
//! formats, so each has a file of its own and neither touches the other's. The battery
//! RAM stays shared. The ROMs take commands through battery RAM
//! (`build-nostyra-test-snes-clock-roms.py`).

use super::*;

const COMMAND: usize = 0x01;
const TO_SET: usize = 0x10;
const DIGITS_READ: usize = 0x20;
const SET_CLOCK: u8 = 1;
const READ_CLOCK: u8 = 2;

/// Lets the ROM carry out `command`.
fn command(session: &mut CoreSession, command: u8) {
    session.save_ram_mut().unwrap()[COMMAND] = command;
    run(session, HeldInput::None, 10);
    assert_eq!(session.save_ram_mut().unwrap()[COMMAND], 0, "carried out");
}

/// `date`: day, month and year among the digits of [`TO_SET`].
fn check_clock(rom: &str, own_bytes: usize, digits: &[u8], date: std::ops::Range<usize>) {
    let (old, own) = ("snes9x", "nostyra_snes");
    let data = scratch("exchange-snes-clock");
    let game = Game {
        system: &SNES,
        rom: repo(&format!("test-assets/roms/{rom}")),
        data: data.path(),
    };
    let (old_clock, own_clock) = (game.file("rtc.bin"), game.file("rtc.nostyra.bin"));
    let boots = |file: &Path| fs::read(file).unwrap()[0];

    game.play(old, |session| run(session, HeldInput::None, 60));
    let snes9x = fs::read(&old_clock).unwrap();
    let srm = game.file("save.srm");
    let first = boots(&srm);
    assert!(!own_clock.exists());

    game.play(own, |session| {
        assert_eq!(session.rtc_mut().unwrap().len(), own_bytes, "{rom}");
        run(session, HeldInput::None, 60);
        let ram = session.save_ram_mut().unwrap();
        ram[TO_SET..TO_SET + digits.len()].copy_from_slice(digits);
        command(session, SET_CLOCK);
    });
    assert_eq!(boots(&srm), first + 1, "{rom}: shared battery RAM");
    assert_eq!(fs::read(&old_clock).unwrap(), snes9x, "{rom}: not touched");
    let nostyra = fs::read(&own_clock).unwrap();
    assert_eq!(nostyra.len(), own_bytes);

    game.play(old, |session| {
        assert_eq!(session.rtc_mut().unwrap(), snes9x, "{rom}: its own clock");
        run(session, HeldInput::None, 60);
    });
    assert_eq!(boots(&srm), first + 2);
    assert_eq!(fs::read(&own_clock).unwrap(), nostyra, "{rom}: not touched");

    game.play(own, |session| {
        run(session, HeldInput::None, 60);
        command(session, READ_CLOCK);
        let ram = session.save_ram_mut().unwrap();
        let read = &ram[DIGITS_READ..DIGITS_READ + digits.len()];
        assert_eq!(read[date.clone()], digits[date], "{rom}: still set");
    });
    let of_own_clock = game.backups();
    let mut of_own_clock = of_own_clock.iter().filter(|n| n.starts_with("rtc.nostyra"));
    assert!(of_own_clock.any(|name| name.ends_with(old)));
}

/// 15 July 1995, 12:34:00.
#[test]
fn cross_core_save_exchange_snes_clocks_stay_apart() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !available(["snes9x", "nostyra_snes"]) {
        return;
    }
    let s_rtc = [0, 0, 4, 3, 2, 1, 5, 1, 7, 5, 9, 9];
    check_clock("nostyra-test-srtc.sfc", 8, &s_rtc, 6..12);
    // Weekday 6; control registers: running, 24-hour clock.
    let rtc4513 = [0, 0, 4, 3, 2, 1, 5, 1, 7, 0, 5, 9, 6, 0, 0, 4];
    check_clock("nostyra-test-spc7110-rtc.sfc", 24, &rtc4513, 6..12);
}
