//! Registers of the radio: which bits can be written, and what they hold at first.

/// How many there are, with 16 bits each.
pub const COUNT: usize = 0x150;

/// Offset, bits that can be written, first value.
const TABLE: [(u16, u16, u16); 137] = [
    (0x000, 0, 0x1440),
    (MODE, 0x9FFF, 0),
    (0x006, 0x007F, 0),
    (TELLS_SENT, 0xFFFF, 0),
    (0x00A, 0xFFFF, 0),
    (REQUESTS, 0, 0),
    (ENABLED, 0xFFFF, 0),
    (0x018, 0xFFFF, 0),
    (0x01A, 0xFFFF, 0),
    (0x01C, 0xFFFF, 0),
    (0x020, 0xFFFF, 0),
    (0x022, 0xFFFF, 0),
    (0x024, 0xFFFF, 0),
    (0x028, 0x000F, 0),
    (0x02A, 0x07FF, 0),
    (0x02C, 0xFFFF, 0x0707),
    (0x02E, 0x0001, 0),
    (RECEIVE, 0xFF0E, 0),
    (0x032, 0xFFFF, 0),
    (0x034, 0, 0),
    (POWER_COUNTER, 0x0003, 1),
    (0x038, 0x0007, 3),
    (POWER_STATE, 0x0002, 0x0200),
    (POWER_FORCE, 0x8001, 0),
    (RANDOM, 0, 0),
    (0x048, 0x0003, 0),
    (READ_BEGIN, 0xFFFF, 0x4000),
    (READ_END, 0xFFFF, 0x4800),
    (RECEIVED_TO, 0, 0),
    (RECEIVE_AT, 0x0FFF, 0),
    (READ_AT, 0x1FFE, 0),
    (0x05A, 0x0FFF, 0),
    (READ_COUNT, 0x0FFF, 0),
    (READ_DATA, 0, 0),
    (READ_GAP, 0x1FFE, 0),
    (READ_SKIP, 0x0FFF, 0),
    (WRITE_AT, 0x1FFE, 0),
    (WRITE_COUNT, 0x0FFF, 0),
    (WRITE_DATA, 0, 0),
    (WRITE_GAP, 0x1FFE, 0),
    (WRITE_SKIP, 0x0FFF, 0),
    (BEACON_PLACE, 0xFFFF, 0),
    (0x084, 0x00FF, 0),
    (LISTEN_COUNT, 0x00FF, 0),
    (BEACON_INTERVAL, 0x03FF, 0x0064),
    (LISTEN_INTERVAL, 0x00FF, 0),
    (0x090, 0xFFFF, 0),
    (0x094, 0xFFFF, 0),
    (0x098, 0, 0),
    (0x09C, 0xFFFF, 0x0050),
    (SEND_PLACE, 0xFFFF, 0),
    (SEND_PLACE + 4, 0xFFFF, 0),
    (SEND_PLACE + 8, 0xFFFF, 0),
    (SEND_CLEAR, 0, 0x0050),
    (SEND_SET, 0, 0x0050),
    (SEND_REQUESTS, 0, 0x0010),
    (SEND_RESET, 0, 0),
    (0x0B6, 0, 0),
    (SEND_STATUS, 0, 0),
    (0x0BA, 0, 0),
    (0x0BC, 0x0003, 1),
    (0x0C0, 0xFFFF, 0),
    (0x0C4, 0xFFFF, 0),
    (0x0C8, 0, 0),
    (0x0D0, 0x1FFF, 0x0401),
    (0x0D4, 0x0003, 1),
    (0x0D8, 0x0FFF, 4),
    (0x0DA, 0xFFFF, 0x0602),
    (0x0E0, 0x000F, 8),
    (COUNTER_ON, 0x0001, 0),
    (COMPARE_ON, 0x0001, 0),
    (0x0EC, 0x3F1F, 0x3F03),
    (0x0EE, 0x0001, 1),
    (COMPARE, 0xFC00, 0xFC00),
    (COMPARE + 2, 0xFFFF, 0xFFFF),
    (COMPARE + 4, 0xFFFF, 0xFFFF),
    (COMPARE + 6, 0xFFFF, 0xFFFF),
    (0x10C, 0xFFFF, 0),
    (PRE_BEACON, 0xFFFF, 0),
    (0x118, 0xFFFF, 0),
    (BEACON_COUNT, 0xFFFF, 0),
    (0x120, 0x81FF, 0x0048),
    (0x122, 0xFFFF, 0x4840),
    (0x124, 0xFFFF, 0),
    (0x126, 0, 0x0080),
    (0x128, 0xFFFF, 0),
    (0x12A, 0, 0x1000),
    (0x130, 0x0FFF, 0x0142),
    (0x132, 0x8FFF, 0x8064),
    (POST_BEACON, 0xFFFF, 0xFFFF),
    (0x140, 0xFFFF, 0),
    (0x142, 0xFFFF, 0x2443),
    (0x144, 0x00FF, 0x0042),
    (0x146, 0x00FF, 0x0016),
    (0x148, 0x00FF, 0x0016),
    (0x14A, 0x00FF, 0x0016),
    (0x14C, 0xFFFF, 0x162C),
    (0x150, 0xFF3F, 0x0204),
    (0x154, 0x7A7F, 0x0058),
    (BASEBAND_CONTROL, 0, 0),
    (BASEBAND_WRITE, 0, 0),
    (BASEBAND_READ, 0, 0),
    (0x15E, 0, 0),
    (0x160, 0x4100, 0x0100),
    (0x168, 0x800F, 0x800D),
    (0x16A, 0, 1),
    (CHIP_CONTROL, 0xFFFF, 0x0800),
    (CHIP_DATA, 0xFFFF, 0xC008),
    (0x180, 0, 0),
    (0x184, 0x413F, 0x0018),
    (0x190, 0xFFFF, 0),
    (0x194, 0x0007, 0),
    (0x198, 0x000F, 0),
    (PINS, 0, 4),
    (0x1A0, 0x0933, 0),
    (0x1A2, 0x0003, 1),
    (0x1A4, 0xFFFF, 0),
    (0x1A8, 0, 0),
    (0x1AA, 0xFFFF, 0),
    (0x1AC, 0, 0),
    (0x1AE, 0xFFFF, 0),
    (0x1C0, 0x00FF, 0),
    (0x1C4, 0, 0),
    (0x1F0, 0x0003, 0),
    (0x204, 0, 0),
    (0x208, 0, 0),
    (0x20C, 0, 0x0050),
    (0x210, 0, 0),
    (STATUS, 0, 0),
    (REQUESTS_SET, 0, 0),
    (0x220, 0xFFFF, 0),
    (0x224, 0x0003, 3),
    (0x228, 0, 0),
    (0x230, 0x00FF, 0x0047),
    (0x234, 0x0EFF, 0x0EFF),
    (0x238, 0xFFFF, 0),
    (0x244, 0xFFFF, 0),
];

/// Counters of mistakes, which nobody makes here: first, last, bits.
const COUNTERS: [(u16, u16, u16); 2] = [(0x1B0, 0x1BE, 0xFFFF), (0x1D0, 0x1DE, 0xFFFF)];

pub const MODE: u16 = 0x004;
/// W_TXSTATCNT: which transfers besides the usual ones have a result.
pub const TELLS_SENT: u16 = 0x008;
pub const REQUESTS: u16 = 0x010;
pub const ENABLED: u16 = 0x012;
pub const RECEIVE: u16 = 0x030;
pub const POWER_COUNTER: u16 = 0x036;
pub const POWER_STATE: u16 = 0x03C;
pub const POWER_FORCE: u16 = 0x040;
pub const RANDOM: u16 = 0x044;
pub const READ_BEGIN: u16 = 0x050;
pub const READ_END: u16 = 0x052;
pub const RECEIVED_TO: u16 = 0x054;
pub const RECEIVE_AT: u16 = 0x056;
pub const READ_AT: u16 = 0x058;
pub const READ_COUNT: u16 = 0x05C;
pub const READ_DATA: u16 = 0x060;
pub const READ_GAP: u16 = 0x062;
pub const READ_SKIP: u16 = 0x064;
pub const WRITE_AT: u16 = 0x068;
pub const WRITE_COUNT: u16 = 0x06C;
pub const WRITE_DATA: u16 = 0x070;
pub const WRITE_GAP: u16 = 0x074;
pub const WRITE_SKIP: u16 = 0x076;
pub const BEACON_PLACE: u16 = 0x080;
pub const LISTEN_COUNT: u16 = 0x088;
pub const BEACON_INTERVAL: u16 = 0x08C;
pub const LISTEN_INTERVAL: u16 = 0x08E;
/// The first of three, 4 bytes apart.
pub const SEND_PLACE: u16 = 0x0A0;
pub const SEND_CLEAR: u16 = 0x0AC;
pub const SEND_SET: u16 = 0x0AE;
pub const SEND_REQUESTS: u16 = 0x0B0;
pub const SEND_RESET: u16 = 0x0B4;
pub const SEND_STATUS: u16 = 0x0B8;
pub const COUNTER_ON: u16 = 0x0E8;
pub const COMPARE_ON: u16 = 0x0EA;
pub const COMPARE: u16 = 0x0F0;
pub const COUNTER: u16 = 0x0F8;
pub const COUNTER_END: u16 = 0x0FE;
pub const PRE_BEACON: u16 = 0x110;
pub const BEACON_COUNT: u16 = 0x11C;
pub const POST_BEACON: u16 = 0x134;
pub const BASEBAND_CONTROL: u16 = 0x158;
pub const BASEBAND_WRITE: u16 = 0x15A;
pub const BASEBAND_READ: u16 = 0x15C;
pub const CHIP_CONTROL: u16 = 0x17C;
pub const CHIP_DATA: u16 = 0x17E;
pub const PINS: u16 = 0x19C;
pub const STATUS: u16 = 0x214;
pub const REQUESTS_SET: u16 = 0x21C;

/// What a reset through bit 14 of W_MODE_RST brings back to the first value.
pub const RESET: [u16; 23] = [
    0x006, 0x008, 0x00A, 0x018, 0x01A, 0x01C, 0x020, 0x022, 0x024, 0x028, 0x02A, 0x02C, 0x02E,
    READ_BEGIN, READ_END, 0x084, 0x0BC, 0x0D0, 0x0D4, 0x0E0, 0x0EC, 0x194, 0x230,
];

const fn column(is_mask: bool) -> [u16; COUNT] {
    // Places without a register read as all ones.
    let mut result = [if is_mask { 0 } else { 0xFFFF }; COUNT];
    let mut i = 0;
    while i < TABLE.len() {
        let (offset, mask, first) = TABLE[i];
        result[offset as usize / 2] = if is_mask { mask } else { first };
        i += 1;
    }
    let mut i = 0;
    while i < COUNTERS.len() {
        let (mut offset, last, mask) = COUNTERS[i];
        while offset <= last {
            result[offset as usize / 2] = if is_mask { mask } else { 0 };
            offset += 2;
        }
        i += 1;
    }
    result
}

pub const MASKS: [u16; COUNT] = column(true);
pub const FIRST: [u16; COUNT] = column(false);
