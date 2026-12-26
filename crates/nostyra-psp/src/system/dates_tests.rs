//! The calendar, against dates that anybody can look up.

use super::desk::{Desk, DATA};
use super::errors;

const DATE: u32 = DATA;
const TICK: u32 = DATA + 0x100;
const OTHER: u32 = DATA + 0x200;
const TEXT: u32 = DATA + 0x300;

/// From the year 1 to 1970.
const FIRST: u64 = 62_135_596_800;

impl Desk {
    fn set_date(&mut self, [year, month, day, hour, minute, second]: [u16; 6]) {
        let numbers = [year, month, day, hour, minute, second];
        let bytes: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        self.console.write_bytes(DATE, &bytes);
        self.console.write_word(DATE + 12, 0);
    }

    fn date(&mut self) -> [u16; 6] {
        let bytes = self.console.read_bytes(DATE, 12);
        std::array::from_fn(|i| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]))
    }

    fn long(&self, at: u32) -> u64 {
        let [low, high] = [at, at + 4].map(|at| u64::from(self.console.read_word(at)));
        high << 32 | low
    }

    fn text(&mut self) -> String {
        let bytes = self.console.read_bytes(TEXT, 40);
        let bytes = bytes.into_iter().take_while(|byte| *byte != 0);
        bytes.map(char::from).collect()
    }
}

#[test]
fn dates_become_ticks_and_come_back() {
    let mut desk = Desk::new();
    // `date -u -d @<seconds>` says the same.
    let known = [
        ([1, 1, 1, 0, 0, 0], 0),
        ([1970, 1, 1, 0, 0, 0], FIRST),
        ([2000, 2, 29, 23, 59, 59], FIRST + 951_868_799),
        ([2005, 4, 3, 12, 34, 56], FIRST + 1_112_531_696),
        ([2038, 1, 19, 3, 14, 8], FIRST + 2_147_483_648),
    ];
    for (date, seconds) in known {
        desk.set_date(date);
        assert_eq!(desk.call("sceRtcGetTick", &[DATE, TICK]), 0);
        assert_eq!(desk.long(TICK), seconds * 1_000_000, "{date:?}");
        desk.set_date([0; 6]);
        assert_eq!(desk.call("sceRtcSetTick", &[DATE, TICK]), 0);
        assert_eq!(desk.date(), date);
    }
}

#[test]
fn months_and_years_have_their_own_lengths() {
    let mut desk = Desk::new();
    let cases = [
        (
            "Months",
            [2004, 11, 30, 1, 2, 3],
            1,
            [2004, 12, 30, 1, 2, 3],
        ),
        ("Months", [2004, 11, 30, 1, 2, 3], 2, [2005, 1, 30, 1, 2, 3]),
        (
            "Months",
            [2005, 3, 15, 1, 2, 3],
            -3,
            [2004, 12, 15, 1, 2, 3],
        ),
        ("Years", [2004, 2, 28, 1, 2, 3], -4, [2000, 2, 28, 1, 2, 3]),
        ("Years", [2004, 2, 29, 1, 2, 3], 1, [2005, 2, 28, 1, 2, 3]),
        ("Months", [2005, 1, 29, 1, 2, 3], 1, [2005, 2, 28, 1, 2, 3]),
    ];
    for (what, from, count, to) in cases {
        desk.set_date(from);
        desk.call("sceRtcGetTick", &[DATE, TICK]);
        let name = format!("sceRtcTickAdd{what}");
        assert_eq!(desk.call(&name, &[OTHER, TICK, count as u32]), 0);
        desk.call("sceRtcSetTick", &[DATE, OTHER]);
        assert_eq!(desk.date(), to, "{what} {count}");
    }
    assert_eq!(desk.call("sceRtcGetDaysInMonth", &[1900, 2]), 28);
    assert_eq!(desk.call("sceRtcGetDaysInMonth", &[2000, 2]), 29);
    // A Sunday.
    assert_eq!(desk.call("sceRtcGetDayOfWeek", &[2005, 4, 3]), 0);
}

#[test]
fn dates_are_written_and_read_as_text() {
    let mut desk = Desk::new();
    desk.set_date([2005, 4, 3, 12, 34, 56]);
    desk.call("sceRtcGetTick", &[DATE, TICK]);
    assert_eq!(desk.call("sceRtcFormatRFC2822", &[TEXT, TICK, 0]), 0);
    assert_eq!(desk.text(), "Sun, 03 Apr 2005 12:34:56 +0000");
    assert_eq!(desk.call("sceRtcParseDateTime", &[OTHER, TEXT]), 0);
    assert_eq!(desk.long(OTHER), desk.long(TICK));
    assert_eq!(desk.call("sceRtcFormatRFC3339", &[TEXT, TICK, 0]), 0);
    assert_eq!(desk.text(), "2005-04-03T12:34:56.00Z");
    assert_eq!(desk.call("sceRtcParseRFC3339", &[OTHER, TEXT]), 0);
    assert_eq!(desk.long(OTHER), desk.long(TICK));
}

#[test]
fn dates_that_do_not_exist_are_refused() {
    let mut desk = Desk::new();
    desk.set_date([2005, 13, 3, 12, 34, 56]);
    assert_ne!(desk.call("sceRtcCheckValid", &[DATE]), 0);
    assert_eq!(desk.call("sceRtcGetTick", &[0, 0]), errors::ILLEGAL_DATE);
}
