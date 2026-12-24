//! Turns GSU machine code into steps.
//!
//! A step is an instruction together with the prefixes in front of it and the operand
//! bytes behind it, so running it needs no look at the prefix state at all.

/// More prefixes than any sensible program puts in front of an instruction.
const MOST_PREFIXES: usize = 3;
/// Prefixes, opcode and two operand bytes.
pub(super) const LONGEST_STEP: usize = MOST_PREFIXES + 3;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Action {
    /// Left to the instruction-by-instruction interpreter.
    #[default]
    Slow,
    Nop,
    Cache,
    Always,
    GreaterEqual,
    Less,
    NotEqual,
    Equal,
    Plus,
    Minus,
    CarryClear,
    CarrySet,
    OverflowClear,
    OverflowSet,
    Loop,
    Jump,
    JumpConstant,
    Link,
    Move,
    MoveFlags,
    Lsr,
    Asr,
    Div2,
    Rol,
    Ror,
    Swap,
    Not,
    SignExtend,
    LowByte,
    HighByte,
    Merge,
    Add,
    AddConstant,
    AddCarry,
    AddCarryConstant,
    Subtract,
    SubtractConstant,
    SubtractBorrow,
    Compare,
    And,
    AndConstant,
    AndNot,
    AndNotConstant,
    Or,
    OrConstant,
    Xor,
    XorConstant,
    Multiply,
    MultiplyConstant,
    MultiplyUnsigned,
    MultiplyUnsignedConstant,
    MultiplyHigh,
    MultiplyLong,
    Increment,
    Decrement,
    SetConstant,
    LoadByte,
    LoadWord,
    LoadDirect,
    StoreByte,
    StoreWord,
    StoreDirect,
    StoreBack,
    RomByte,
    RomHighByte,
    RomLowByte,
    RomSignedByte,
    RomColor,
    Color,
    Plot,
}

impl Action {
    /// Whether the instruction may set the program counter by itself.
    fn is_jump(self) -> bool {
        self as u8 >= Self::Always as u8 && self as u8 <= Self::JumpConstant as u8
    }

    /// Whether nothing but a jump lets the code go on behind it.
    pub(super) fn always_jumps(self) -> bool {
        matches!(self, Self::Always | Self::Jump | Self::JumpConstant)
    }

    fn writes_target(self) -> bool {
        !matches!(
            self,
            Self::Compare
                | Self::Color
                | Self::RomColor
                | Self::Plot
                | Self::StoreByte
                | Self::StoreWord
                | Self::StoreDirect
                | Self::StoreBack
        )
    }

    /// Whether the opcode's low digit names a register the step reads.
    fn reads_register(self) -> bool {
        use Action::*;
        matches!(
            self,
            Jump | MoveFlags
                | Add
                | AddCarry
                | Subtract
                | SubtractBorrow
                | Compare
                | And
                | AndNot
                | Or
                | Xor
                | Multiply
                | MultiplyUnsigned
                | StoreDirect
        )
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Step {
    pub action: Action,
    pub source: u8,
    pub target: u8,
    /// The register named by the opcode's low digit.
    pub register: u8,
    /// Constant, RAM address or branch distance.
    pub value: u16,
    /// Address of the byte behind the step, which running it fetches.
    pub after: u16,
    /// Bytes from the first prefix to the last operand.
    pub length: u8,
    /// Prefixes in front of the opcode.
    pub prefixes: u8,
    /// On a jump: the step behind it can run as its delay slot.
    pub has_slot: bool,
}

impl Step {
    /// The step at `pc`, whose bytes are `code`.
    pub(super) fn decode(code: [u8; LONGEST_STEP], pc: u16) -> Self {
        let mut prefixes = Prefixes::default();
        for (at, &opcode) in code[..=MOST_PREFIXES].iter().enumerate() {
            if prefixes.take(opcode) {
                continue;
            }
            let mut step =
                prefixes.finish(opcode, u16::from_le_bytes([code[at + 1], code[at + 2]]));
            step.prefixes = at as u8;
            step.length += step.prefixes + 1;
            step.after = pc.wrapping_add(u16::from(step.length));
            // R15 is only right between blocks of steps.
            let reads_pc = step.source == 15 || step.register == 15 && step.action.reads_register();
            if reads_pc {
                step.action = Action::Slow;
            }
            return step;
        }
        Self::default()
    }

    /// Whether the step does the same behind a jump as it does in line.
    pub(super) fn fits_slot(&self) -> bool {
        let depends_on_place = matches!(self.action, Action::Slow | Action::Cache | Action::Link);
        self.length == 1 && !depends_on_place && !self.action.is_jump()
    }
}

/// Prefixes seen so far.
#[derive(Default)]
struct Prefixes {
    alt: u8,
    with: bool,
    source: u8,
    target: u8,
}

impl Prefixes {
    /// Takes in a prefix; false if the opcode is none.
    fn take(&mut self, opcode: u8) -> bool {
        let n = opcode & 15;
        match opcode {
            0x10..=0x1F if !self.with => self.target = n,
            0x20..=0x2F => (self.source, self.target, self.with) = (n, n, true),
            0x3D..=0x3F => (self.with, self.alt) = (false, self.alt | (n - 12)),
            0xB0..=0xBF if !self.with => self.source = n,
            _ => return false,
        }
        true
    }

    fn is_empty(&self) -> bool {
        self.alt == 0 && !self.with && self.source == 0 && self.target == 0
    }

    /// The step for `opcode` behind these prefixes; its length counts the operands only.
    #[allow(clippy::too_many_lines)] // one flat table
    fn finish(&self, opcode: u8, operand: u16) -> Step {
        use Action::*;
        let n = opcode & 15;
        let mut step = Step {
            source: self.source,
            target: self.target,
            register: n,
            value: u16::from(n),
            ..Step::default()
        };
        let by_alt = |actions: [Action; 4]| actions[usize::from(self.alt & 3)];
        step.action = match opcode {
            0x01 => Nop,
            0x02 => Cache,
            0x03 => Lsr,
            0x04 => Rol,
            // Branches leave the prefixes standing for the instruction behind them.
            0x05..=0x0F if self.is_empty() => {
                step.length = 1;
                step.value = operand as u8 as i8 as u16;
                BRANCHES[usize::from(opcode - 5)]
            }
            0x10..=0x1F => {
                step.target = n;
                Move
            }
            0x30..=0x3B => by_alt([StoreWord, StoreByte, StoreWord, StoreByte]),
            0x3C => Loop,
            0x40..=0x4B => by_alt([LoadWord, LoadByte, LoadWord, LoadByte]),
            0x4C => by_alt([Plot, Slow, Plot, Slow]),
            0x4D => Swap,
            0x4E => by_alt([Color, Slow, Color, Slow]),
            0x4F => Not,
            0x50..=0x5F => by_alt([Add, AddCarry, AddConstant, AddCarryConstant]),
            0x60..=0x6F => by_alt([Subtract, SubtractBorrow, SubtractConstant, Compare]),
            0x70 => Merge,
            0x71..=0x7F => by_alt([And, AndNot, AndConstant, AndNotConstant]),
            0x80..=0x8F => by_alt([
                Multiply,
                MultiplyUnsigned,
                MultiplyConstant,
                MultiplyUnsignedConstant,
            ]),
            0x90 => StoreBack,
            0x91..=0x94 => Link,
            0x95 => SignExtend,
            0x96 => by_alt([Asr, Div2, Asr, Div2]),
            0x97 => Ror,
            0x98..=0x9D => by_alt([Jump, Slow, Jump, Slow]),
            0x9E => LowByte,
            0x9F => by_alt([MultiplyHigh, MultiplyLong, MultiplyHigh, MultiplyLong]),
            0xA0..=0xAF | 0xF0..=0xFF => {
                (step.length, step.target) = (1, n);
                let short = opcode < 0xF0;
                let action = by_alt([SetConstant, LoadDirect, StoreDirect, LoadDirect]);
                step.value = match (short, action) {
                    (true, SetConstant) => operand as u8 as i8 as u16,
                    (true, _) => (operand & 0xFF) << 1,
                    (false, _) => {
                        step.length = 2;
                        operand
                    }
                };
                action
            }
            0xB0..=0xBF => MoveFlags,
            0xC0 => HighByte,
            0xC1..=0xCF => by_alt([Or, Xor, OrConstant, XorConstant]),
            0xD0..=0xDE => {
                step.target = n;
                Increment
            }
            0xE0..=0xEE => {
                step.target = n;
                Decrement
            }
            0xDF => by_alt([RomColor, RomColor, Slow, Slow]),
            0xEF => by_alt([RomByte, RomHighByte, RomLowByte, RomSignedByte]),
            _ => Slow,
        };
        if step.target == 15 && step.action.writes_target() {
            // Writing the program counter is a jump.
            step.action = if step.action == SetConstant {
                JumpConstant
            } else {
                Slow
            };
        }
        step
    }
}

/// Opcodes $05-$0F.
const BRANCHES: [Action; 11] = [
    Action::Always,
    Action::GreaterEqual,
    Action::Less,
    Action::NotEqual,
    Action::Equal,
    Action::Plus,
    Action::Minus,
    Action::CarryClear,
    Action::CarrySet,
    Action::OverflowClear,
    Action::OverflowSet,
];
