//! DSP-3: board, tile and decompression helpers of SD Gundam GX.
//!
//! Behaves like the chip in the published bus recording of the game's intro, which the
//! undocumented commands $02 and $1E were worked out from.

use super::dsp3_board::{Board, Cursor};
use super::dsp3_decoder::Decoder;
use crate::state_codec::state_fields;

/// Status register bits.
const READY: u8 = 0x80;
const WANTS_STREAM: u8 = 0x40;
const SECOND_BYTE: u8 = 0x10;
const BYTE_WIDE: u8 = 0x04;

const IDLE: u8 = 0x80;
const END: u16 = 0xFFFF;

/// What the transfer that runs now is for.
const COMMAND: u8 = 0;
const PARAMETERS: u8 = 1;
/// The last result of a command.
const RESULT: u8 = 2;
const DUMP: u8 = 3;
const BITMAP: u8 = 4;
const TILE: u8 = 5;
const STREAM: u8 = 6;
const STREAM_OUTPUT: u8 = 7;
const DIRECTION: u8 = 8;
const PATH_CELL: u8 = 9;
const PATH_COST: u8 = 10;
const PATH_COSTS_END: u8 = 11;
const PATH_RESULTS: u8 = 12;
const PATH_TOTAL: u8 = 13;
const SPRITE: u8 = 14;
const SPRITE_PLACE: u8 = 15;
const SPRITE_PLACED: u8 = 16;
const SPRITE_TILE: u8 = 17;
const LIST: u8 = 18;

pub struct Dsp3 {
    command: u8,
    stage: u8,
    /// The running transfer: `at` of `size` bytes, to the SNES if `sending`.
    sending: bool,
    at: u8,
    size: u8,
    data: [u8; 8],
    /// Rounds left, or the position in the data ROM.
    count: u16,
    range: [u8; 2],
    cursor: Cursor,
    board: Board,
    decoder: Decoder,
}

state_fields!(Dsp3: command, stage, sending, at, size, data, count, range, cursor, board, decoder);

impl Dsp3 {
    pub fn new() -> Box<Self> {
        Box::new(Self {
            command: 0,
            stage: COMMAND,
            sending: false,
            at: 0,
            size: 1,
            data: [0; 8],
            count: 0,
            range: [0; 2],
            cursor: Cursor::default(),
            board: Board::new(),
            decoder: Decoder::new(),
        })
    }

    pub fn reset(&mut self) {
        self.receive(COMMAND, 1);
        self.board.set_start(0, 0);
    }

    pub fn status(&self) -> u8 {
        // The path results are words with a byte after each.
        let byte_wide = self.size == 1 || self.size == 3 && self.at == 2;
        let half = if byte_wide {
            BYTE_WIDE
        } else {
            self.at % 2 * SECOND_BYTE
        };
        READY
            | half
            | if self.stage == STREAM {
                WANTS_STREAM
            } else {
                0
            }
    }

    pub fn write(&mut self, value: u8) {
        if !self.sending {
            self.data[usize::from(self.at) & 7] = value;
            self.count_byte();
        }
    }

    pub fn read(&mut self) -> u8 {
        if !self.sending {
            return IDLE;
        }
        let value = self.data[usize::from(self.at) & 7];
        self.count_byte();
        value
    }

    fn count_byte(&mut self) {
        self.at += 1;
        if self.at >= self.size {
            self.advance();
        }
    }

    fn receive(&mut self, stage: u8, size: u8) {
        (self.stage, self.sending, self.at, self.size) = (stage, false, 0, size);
    }

    fn send(&mut self, stage: u8, bytes: &[u8]) {
        self.data[..bytes.len()].copy_from_slice(bytes);
        (self.stage, self.sending) = (stage, true);
        (self.at, self.size) = (0, bytes.len() as u8);
    }

    fn send_word(&mut self, stage: u8, word: u16) {
        self.send(stage, &word.to_le_bytes());
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.data[at * 2], self.data[at * 2 + 1]])
    }

    /// A transfer is complete.
    fn advance(&mut self) {
        match self.stage {
            COMMAND => self.start(self.data[0]),
            PARAMETERS => self.run(),
            DIRECTION => {
                self.range[0] = self.data[0];
                self.receive(PARAMETERS, 2);
            }
            DUMP => self.dump(),
            BITMAP => {
                self.count = self.count.wrapping_sub(1);
                let planes = std::array::from_fn::<u8, 8, _>(|plane| {
                    self.data
                        .iter()
                        .fold(0, |bits, row| bits << 1 | row >> plane & 1)
                });
                self.send(TILE, &planes);
            }
            TILE if self.count > 0 => self.receive(BITMAP, 8),
            STREAM => {
                self.decoder.feed(self.word(0));
                self.decode();
            }
            STREAM_OUTPUT => self.decode(),
            PATH_CELL => self.receive(PATH_COST, 1),
            PATH_COST => {
                // Two bytes; the game always sends zero as the first.
                self.count ^= 1;
                if self.count == 1 {
                    self.receive(PATH_COST, 1);
                    return;
                }
                self.board.set_cost(self.cursor, self.data[0]);
                self.cursor.advance();
                self.ask_cost();
            }
            PATH_COSTS_END => self.receive(PATH_RESULTS, 2),
            PATH_RESULTS => {
                self.cursor = Cursor::over(self.data[0].saturating_add(1), self.data[1]);
                self.send_total();
            }
            PATH_TOTAL => {
                self.cursor.advance();
                self.send_total();
            }
            SPRITE if self.word(0) == END => self.receive(COMMAND, 1),
            SPRITE => self.receive(SPRITE_PLACE, 4),
            SPRITE_PLACE => {
                // Visible, at the same place.
                let [x0, x1, y0, y1, ..] = self.data;
                self.send(SPRITE_PLACED, &[1, 0, x0, x1, y0, y1]);
            }
            SPRITE_PLACED => self.receive(SPRITE_TILE, 2),
            SPRITE_TILE => self.receive(SPRITE, 2),
            LIST if self.word(0) != END => self.receive(LIST, 2),
            _ => self.receive(COMMAND, 1),
        }
    }

    fn start(&mut self, command: u8) {
        self.command = command;
        match command {
            0x02 | 0x38 => self.receive(PARAMETERS, 4),
            0x1C => self.receive(PARAMETERS, 6),
            0x03 | 0x06 | 0x0C | 0x0F | 0x18 | 0x1E | 0x1F | 0x2F | 0x3E => {
                self.receive(PARAMETERS, 2);
            }
            0x07 => self.receive(DIRECTION, 1),
            0x10 => self.receive(LIST, 2),
            _ => self.receive(COMMAND, 1),
        }
    }

    fn run(&mut self) {
        let [column, row, ..] = self.data;
        match self.command {
            // The scroll position; without effect in everything recorded.
            0x02 => self.receive(SPRITE, 2),
            0x03 => self.send_word(RESULT, self.board.offset(column, row)),
            0x06 => {
                (self.board.columns, self.board.rows) = (column, row);
                self.receive(COMMAND, 1);
            }
            0x07 => {
                let direction = usize::from(self.range[0]);
                let (column, row) = self.board.neighbour(direction, column, row);
                let [low, high] = self.board.offset(column, row).to_le_bytes();
                self.send(RESULT, &[column, row, low, high]);
            }
            0x18 => {
                self.count = self.word(0);
                self.receive(BITMAP, 8);
            }
            0x1C => self.send(RESULT, &[0; 4]),
            0x1E => {
                self.range = [column, row];
                self.cursor = self.board.begin(column, row);
                self.ask_cost();
            }
            0x1F => {
                self.count = 0;
                self.dump();
            }
            // Its RAM size.
            0x2F => self.send_word(RESULT, 0x300),
            0x38 => {
                self.decoder.start(self.word(0), self.word(1));
                self.decode();
            }
            0x3E => {
                self.board.set_start(column, row);
                self.send_word(RESULT, self.board.offset(column, row));
            }
            // A memory test, which passes.
            _ => self.send_word(RESULT, 0),
        }
    }

    fn dump(&mut self) {
        let word = self.board.rom[usize::from(self.count) & 0x3FF];
        self.count += 1;
        self.send_word(if self.count < 1024 { DUMP } else { RESULT }, word);
    }

    fn decode(&mut self) {
        if self.decoder.finished() {
            self.receive(COMMAND, 1);
        } else if let Some(word) = self.decoder.next() {
            self.send_word(STREAM_OUTPUT, word);
        } else {
            self.receive(STREAM, 2);
        }
    }

    fn ask_cost(&mut self) {
        self.count = 0;
        if self.cursor.finished() {
            self.board.find_paths(self.range[0], self.range[1]);
            self.send_word(PATH_COSTS_END, END);
        } else {
            self.send_word(PATH_CELL, self.board.cell(self.cursor));
        }
    }

    fn send_total(&mut self) {
        if self.cursor.finished() {
            self.send_word(RESULT, END);
        } else {
            let [low, high] = self.board.cell(self.cursor).to_le_bytes();
            self.send(PATH_TOTAL, &[low, high, self.board.total(self.cursor)]);
        }
    }
}
