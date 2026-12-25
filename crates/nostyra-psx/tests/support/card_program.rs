//! A made-up program that saves its progress: every time somebody presses Cross on the first
//! controller, it reads a number from each memory card and writes the next one. While Cross
//! is held, the small motor of that controller turns. The core's tests and the runner's
//! start it as a file of its own (`.exe`).

/// Where the number is on a card. The whole piece is filled with it.
pub const PROGRESS: std::ops::Range<usize> = 0x2000..0x2400;
const FIRST_SECTOR: u32 = 0x40;
const END_SECTOR: u32 = 0x48;
const START: u32 = 0x8001_0000;

// Registers.
const ZERO: u32 = 0;
const RESULT: u32 = 2;
const BYTE: u32 = 4;
const PORT: u32 = 5;
const SCRATCH: u32 = 9;
const PRESSED: u32 = 16;
const PRESSED_BEFORE: u32 = 17;
const NUMBER: u32 = 18;
const SELECTED: u32 = 19;
const SECTOR: u32 = 20;
const WAY_BACK: u32 = 21;
const LEFT: u32 = 22;
const DEVICES: u32 = 23;
const LINK: u32 = 31;

// Devices, from 0x1F800000.
const SERIAL_DATA: u32 = 0x1040;
const SERIAL_STATUS: u32 = 0x1044;
const SERIAL_MODE: u32 = 0x1048;
const SERIAL_CONTROL: u32 = 0x104A;
const SERIAL_RATE: u32 = 0x104E;
const INTERRUPTS: u32 = 0x1070;
const INTERRUPT_MASK: u32 = 0x1074;

/// Writes down opcodes. What is after a jump or a branch still runs before it.
struct Code(Vec<u32>);

impl Code {
    fn here(&self) -> u32 {
        START + 4 * self.0.len() as u32
    }

    fn immediate(&mut self, opcode: u32, from: u32, to: u32, value: u32) {
        self.0
            .push(opcode << 26 | from << 21 | to << 16 | value & 0xFFFF);
    }

    /// `to` = `from` + `value`.
    fn add(&mut self, to: u32, from: u32, value: u32) {
        self.immediate(0x09, from, to, value);
    }

    fn and(&mut self, to: u32, from: u32, value: u32) {
        self.immediate(0x0C, from, to, value);
    }

    fn load_halfword(&mut self, to: u32, device: u32) {
        self.immediate(0x25, DEVICES, to, device);
        self.0.push(0);
    }

    fn store_halfword(&mut self, from: u32, device: u32) {
        self.immediate(0x29, DEVICES, from, device);
    }

    fn branch_if_zero(&mut self, register: u32, to: u32) {
        let offset = to.wrapping_sub(self.here() + 4) >> 2;
        self.immediate(0x04, register, ZERO, offset);
        self.0.push(0);
    }

    fn branch_unless_zero(&mut self, register: u32, to: u32) {
        let offset = to.wrapping_sub(self.here() + 4) >> 2;
        self.immediate(0x05, register, ZERO, offset);
        self.0.push(0);
    }

    fn call(&mut self, function: u32) {
        self.0.push(3 << 26 | function >> 2 & 0x3FF_FFFF);
    }

    fn go_to(&mut self, register: u32) {
        self.0.push(register << 21 | 8);
        self.0.push(0);
    }

    /// Sends bytes to whoever is selected.
    fn send(&mut self, exchange: u32, bytes: &[u32]) {
        for &byte in bytes {
            self.call(exchange);
            self.add(BYTE, ZERO, byte);
        }
    }

    /// Sends the byte in a register, `times` times.
    fn send_register(&mut self, exchange: u32, register: u32, times: u32) {
        self.add(LEFT, ZERO, times);
        let again = self.here();
        self.call(exchange);
        self.add(BYTE, register, 0);
        self.add(LEFT, LEFT, u32::MAX);
        self.branch_unless_zero(LEFT, again);
    }
}

/// The program as a file.
pub fn card_program() -> Vec<u8> {
    let mut code = Code(vec![0; 2]);

    // Sends BYTE to the serial port, RESULT is the answer.
    let exchange = code.here();
    code.load_halfword(SCRATCH, SERIAL_STATUS);
    code.and(SCRATCH, SCRATCH, 1);
    code.branch_if_zero(SCRATCH, exchange);
    code.immediate(0x28, DEVICES, BYTE, SERIAL_DATA);
    let waiting = code.here();
    code.load_halfword(SCRATCH, SERIAL_STATUS);
    code.and(SCRATCH, SCRATCH, 2);
    code.branch_if_zero(SCRATCH, waiting);
    code.immediate(0x24, DEVICES, RESULT, SERIAL_DATA);
    code.go_to(LINK);

    // Saves on the card in the port that the control word PORT selects.
    let save = code.here();
    code.add(WAY_BACK, LINK, 0);
    code.add(SELECTED, PORT, 0);
    code.store_halfword(SELECTED, SERIAL_CONTROL);
    code.send(
        exchange,
        &[0x81, b'R'.into(), 0, 0, 0, FIRST_SECTOR, 0, 0, 0, 0, 0],
    );
    code.add(NUMBER, RESULT, 1);
    // The other bytes, their checksum and the end.
    code.send_register(exchange, ZERO, 0x7F + 2);
    code.store_halfword(ZERO, SERIAL_CONTROL);
    code.add(SECTOR, ZERO, FIRST_SECTOR);
    let next_sector = code.here();
    code.store_halfword(SELECTED, SERIAL_CONTROL);
    code.send(exchange, &[0x81, b'W'.into(), 0, 0, 0]);
    code.send_register(exchange, SECTOR, 1);
    code.send_register(exchange, NUMBER, 0x80);
    // The number of equal bytes is even: the checksum is that of the sector number.
    code.send_register(exchange, SECTOR, 1);
    code.send(exchange, &[0, 0, 0]);
    code.store_halfword(ZERO, SERIAL_CONTROL);
    code.add(SECTOR, SECTOR, 1);
    code.immediate(0x0B, SECTOR, SCRATCH, END_SECTOR); // sltiu
    code.branch_unless_zero(SCRATCH, next_sector);
    code.go_to(WAY_BACK);

    let main = code.here();
    code.0[0] = 2 << 26 | main >> 2 & 0x3FF_FFFF;
    code.0.push(0x3C00_1F80 | DEVICES << 16); // lui
    code.immediate(0x2B, DEVICES, ZERO, INTERRUPT_MASK);
    for (value, device) in [(0xD, SERIAL_MODE), (0x88, SERIAL_RATE)] {
        code.add(SCRATCH, ZERO, value);
        code.store_halfword(SCRATCH, device);
    }
    code.add(PRESSED, ZERO, 0);
    code.add(PRESSED_BEFORE, ZERO, 1);
    let next_picture = code.here();
    code.load_halfword(SCRATCH, INTERRUPTS);
    code.and(SCRATCH, SCRATCH, 1);
    code.branch_if_zero(SCRATCH, next_picture);
    code.add(SCRATCH, ZERO, 0xFFFE);
    code.store_halfword(SCRATCH, INTERRUPTS);
    code.add(SCRATCH, ZERO, 3);
    code.store_halfword(SCRATCH, SERIAL_CONTROL);
    code.send(exchange, &[1, 0x42, 0, 0x40]);
    // The motor, as Cross was in the last picture.
    code.send_register(exchange, PRESSED, 1);
    code.store_halfword(ZERO, SERIAL_CONTROL);
    // Cross, 0 while it is pressed.
    code.and(PRESSED, RESULT, 0x40);
    code.immediate(0x0B, PRESSED, PRESSED, 1);
    // Only when it was not pressed before.
    code.add(SCRATCH, PRESSED_BEFORE, 0);
    code.add(PRESSED_BEFORE, PRESSED, 0);
    code.branch_unless_zero(SCRATCH, next_picture);
    code.branch_if_zero(PRESSED, next_picture);
    code.call(save);
    code.add(PORT, ZERO, 3);
    code.call(save);
    code.add(PORT, ZERO, 0x2003);
    code.branch_if_zero(ZERO, next_picture);

    let mut file = vec![0; 0x800];
    file[..8].copy_from_slice(b"PS-X EXE");
    let size = (4 * code.0.len()).next_multiple_of(0x800);
    for (at, value) in [
        (0x10, START),
        (0x18, START),
        (0x1C, size as u32),
        (0x30, 0x801F_FF00),
    ] {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    file.extend(code.0.into_iter().flat_map(u32::to_le_bytes));
    file.resize(0x800 + size, 0);
    file
}
