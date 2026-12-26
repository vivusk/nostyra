//! From the SH-4's opcodes to [`Op`].

use crate::op::kind as k;
use crate::op::{has_slot, Op};

/// An opcode that is not defined. The words that our BIOS puts into its places in memory.
pub const SERVICE: u16 = 0xFFFD;

/// Numbers of the control registers in `Stc`, `Ldc` and their relatives.
pub mod control {
    pub const SR: u32 = 0;
    pub const GBR: u32 = 1;
    pub const VBR: u32 = 2;
    pub const SSR: u32 = 3;
    pub const SPC: u32 = 4;
    pub const SGR: u32 = 5;
    pub const DBR: u32 = 6;
    /// Eight registers of the other bank.
    pub const BANK: u32 = 8;
}

/// Decodes an instruction; `slot` is the opcode behind it.
pub fn decode(opcode: u16, slot: u16) -> Op {
    let op = plain(opcode);
    if !has_slot(op.kind()) {
        return op;
    }
    let mut slot = plain(slot);
    if !fits_in_slot(slot.kind()) {
        slot = Op::new(k::Illegal, 0, 0, 0);
    }
    let argument = match op.kind() {
        k::Bra | k::Bsr => i32::from(opcode as i16) << 20 >> 20,
        k::BtS | k::BfS => i32::from(opcode as i8),
        _ => op.n() as i32,
    };
    Op::jump(op.kind(), argument, slot)
}

fn fits_in_slot(kind: u8) -> bool {
    !crate::op::ends_run(kind) && !matches!(kind, k::MovA | k::LoadPcW | k::LoadPcL)
}

/// Decodes without looking at the slot. Jumps have their register in n; `Bt` and `Bf` have
/// their distance where [`Op::distance`] looks.
fn plain(opcode: u16) -> Op {
    let word = u32::from(opcode);
    let (n, m, low) = (word >> 8 & 15, word >> 4 & 15, word & 15);
    let byte = word & 0xFF;
    let signed_byte = i32::from(opcode as i8);
    let op = |kind| Op::new(kind, n, m, 0);
    let at = |kind, scale: u32| Op::new(kind, n, m, (low * scale) as i32);
    let r0_at = |kind, scale: u32| Op::new(kind, m, m, (low * scale) as i32);
    let number = |kind| Op::new(kind, 0, 0, byte as i32);
    let gbr = |kind, scale: u32| Op::new(kind, 0, 0, (byte * scale) as i32);
    let control = |kind, register| Op::new(kind, n, register, 0);
    let illegal = Op::new(k::Illegal, 0, 0, 0);
    if opcode == SERVICE {
        return Op::new(k::Service, 0, 0, 0);
    }
    match word >> 12 {
        0x0 => match low {
            0x2 => match m {
                0..=4 => control(k::Stc, m),
                8.. => control(k::Stc, m),
                _ => illegal,
            },
            0x3 => match m {
                0x0 => op(k::Bsrf),
                0x2 => op(k::Braf),
                0x8 => op(k::Pref),
                0x9..=0xB => op(k::Ocb),
                0xC => op(k::MovCa),
                _ => illegal,
            },
            0x4 => op(k::StoreIndexB),
            0x5 => op(k::StoreIndexW),
            0x6 => op(k::StoreIndexL),
            0x7 => op(k::MulL),
            0x8 if n == 0 => match m {
                0x0 => op(k::ClrT),
                0x1 => op(k::SetT),
                0x2 => op(k::ClrMac),
                // LDTLB: there is no address translation yet.
                0x3 => op(k::Nop),
                0x4 => op(k::ClrS),
                0x5 => op(k::SetS),
                _ => illegal,
            },
            0x9 => match m {
                0x0 if n == 0 => op(k::Nop),
                0x1 if n == 0 => op(k::Div0U),
                0x2 => op(k::MovT),
                _ => illegal,
            },
            0xA => match m {
                0x0 => op(k::StsMach),
                0x1 => op(k::StsMacl),
                0x2 => op(k::StsPr),
                0x3 => control(k::Stc, control::SGR),
                0x5 => op(k::StsFpul),
                0x6 => op(k::StsFpscr),
                0xF => control(k::Stc, control::DBR),
                _ => illegal,
            },
            0xB if n == 0 => match m {
                0x0 => op(k::Rts),
                0x1 => op(k::Sleep),
                0x2 => op(k::Rte),
                _ => illegal,
            },
            0xC => op(k::LoadIndexB),
            0xD => op(k::LoadIndexW),
            0xE => op(k::LoadIndexL),
            0xF => op(k::MacL),
            _ => illegal,
        },
        0x1 => at(k::StoreAtL, 4),
        0x2 => match low {
            0x0 => op(k::StoreB),
            0x1 => op(k::StoreW),
            0x2 => op(k::StoreL),
            0x4 => op(k::StoreDecB),
            0x5 => op(k::StoreDecW),
            0x6 => op(k::StoreDecL),
            0x7 => op(k::Div0S),
            0x8 => op(k::Tst),
            0x9 => op(k::And),
            0xA => op(k::Xor),
            0xB => op(k::Or),
            0xC => op(k::CmpStr),
            0xD => op(k::Xtrct),
            0xE => op(k::MuluW),
            0xF => op(k::MulsW),
            _ => illegal,
        },
        0x3 => match low {
            0x0 => op(k::CmpEq),
            0x2 => op(k::CmpHs),
            0x3 => op(k::CmpGe),
            0x4 => op(k::Div1),
            0x5 => op(k::DmuluL),
            0x6 => op(k::CmpHi),
            0x7 => op(k::CmpGt),
            0x8 => op(k::Sub),
            0xA => op(k::SubC),
            0xB => op(k::SubV),
            0xC => op(k::Add),
            0xD => op(k::DmulsL),
            0xE => op(k::AddC),
            0xF => op(k::AddV),
            _ => illegal,
        },
        0x4 => match low {
            0xC => op(k::Shad),
            0xD => op(k::Shld),
            0xE if m >= 8 => control(k::Ldc, m),
            0xF => op(k::MacW),
            0x3 if m >= 8 => control(k::StcDec, m),
            0x7 if m >= 8 => control(k::LdcInc, m),
            _ => match byte {
                0x00 | 0x20 => op(k::Shll),
                0x01 => op(k::Shlr),
                0x02 => op(k::StsDecMach),
                0x03 | 0x13 | 0x23 | 0x33 | 0x43 => control(k::StcDec, m),
                0x04 => op(k::Rotl),
                0x05 => op(k::Rotr),
                0x06 => op(k::LdsIncMach),
                0x07 => op(k::LdcIncSr),
                0x17 | 0x27 | 0x37 | 0x47 => control(k::LdcInc, m),
                0x08 => op(k::Shll2),
                0x09 => op(k::Shlr2),
                0x0A => op(k::LdsMach),
                0x0B => op(k::Jsr),
                0x0E => op(k::LdcSr),
                0x1E | 0x2E | 0x3E | 0x4E => control(k::Ldc, m),
                0x10 => op(k::Dt),
                0x11 => op(k::CmpPz),
                0x12 => op(k::StsDecMacl),
                0x15 => op(k::CmpPl),
                0x16 => op(k::LdsIncMacl),
                0x18 => op(k::Shll8),
                0x19 => op(k::Shlr8),
                0x1A => op(k::LdsMacl),
                0x1B => op(k::TasB),
                0x21 => op(k::Shar),
                0x22 => op(k::StsDecPr),
                0x24 => op(k::Rotcl),
                0x25 => op(k::Rotcr),
                0x26 => op(k::LdsIncPr),
                0x28 => op(k::Shll16),
                0x29 => op(k::Shlr16),
                0x2A => op(k::LdsPr),
                0x2B => op(k::Jmp),
                0x32 => control(k::StcDec, control::SGR),
                0x52 => op(k::StsDecFpul),
                0x56 => op(k::LdsIncFpul),
                0x5A => op(k::LdsFpul),
                0x62 => op(k::StsDecFpscr),
                0x66 => op(k::LdsIncFpscr),
                0x6A => op(k::LdsFpscr),
                0xF2 => control(k::StcDec, control::DBR),
                0xF6 => control(k::LdcInc, control::DBR),
                0xFA => control(k::Ldc, control::DBR),
                _ => illegal,
            },
        },
        0x5 => at(k::LoadAtL, 4),
        0x6 => op([
            k::LoadB,
            k::LoadW,
            k::LoadL,
            k::Mov,
            k::LoadIncB,
            k::LoadIncW,
            k::LoadIncL,
            k::Not,
            k::SwapB,
            k::SwapW,
            k::NegC,
            k::Neg,
            k::ExtuB,
            k::ExtuW,
            k::ExtsB,
            k::ExtsW,
        ][low as usize]),
        0x7 => Op::new(k::AddImm, n, 0, signed_byte),
        0x8 => match n {
            0x0 => r0_at(k::StoreAtB, 1),
            0x1 => r0_at(k::StoreAtW, 2),
            0x4 => r0_at(k::LoadAtB, 1),
            0x5 => r0_at(k::LoadAtW, 2),
            0x8 => Op::new(k::CmpEqImm, 0, 0, signed_byte),
            0x9 => Op::jump(k::Bt, signed_byte, Op::default()),
            0xB => Op::jump(k::Bf, signed_byte, Op::default()),
            0xD => op(k::BtS),
            0xF => op(k::BfS),
            _ => illegal,
        },
        0x9 => Op::new(k::LoadPcW, n, 0, (byte * 2) as i32),
        0xA => op(k::Bra),
        0xB => op(k::Bsr),
        0xC => match n {
            0x0 => gbr(k::StoreGbrB, 1),
            0x1 => gbr(k::StoreGbrW, 2),
            0x2 => gbr(k::StoreGbrL, 4),
            0x3 => number(k::Trapa),
            0x4 => gbr(k::LoadGbrB, 1),
            0x5 => gbr(k::LoadGbrW, 2),
            0x6 => gbr(k::LoadGbrL, 4),
            0x7 => gbr(k::MovA, 4),
            0x8 => number(k::TstImm),
            0x9 => number(k::AndImm),
            0xA => number(k::XorImm),
            0xB => number(k::OrImm),
            0xC => number(k::TstB),
            0xD => number(k::AndB),
            0xE => number(k::XorB),
            _ => number(k::OrB),
        },
        0xD => Op::new(k::LoadPcL, n, 0, (byte * 4) as i32),
        0xE => Op::new(k::MovImm, n, 0, signed_byte),
        _ => match low {
            0x0 => op(k::Fadd),
            0x1 => op(k::Fsub),
            0x2 => op(k::Fmul),
            0x3 => op(k::Fdiv),
            0x4 => op(k::FcmpEq),
            0x5 => op(k::FcmpGt),
            0x6 => op(k::FmovLoadIndex),
            0x7 => op(k::FmovStoreIndex),
            0x8 => op(k::FmovLoad),
            0x9 => op(k::FmovLoadInc),
            0xA => op(k::FmovStore),
            0xB => op(k::FmovStoreDec),
            0xC => op(k::FmovReg),
            0xE => op(k::Fmac),
            0xD => match m {
                0x0 => op(k::Fsts),
                0x1 => op(k::Flds),
                0x2 => op(k::FloatFpul),
                0x3 => op(k::Ftrc),
                0x4 => op(k::Fneg),
                0x5 => op(k::Fabs),
                0x6 => op(k::Fsqrt),
                0x7 => op(k::Fsrra),
                0x8 => op(k::Fldi0),
                0x9 => op(k::Fldi1),
                0xA => op(k::Fcnvsd),
                0xB => op(k::Fcnvds),
                // n: the first register of the result; m: that of the other vector.
                0xE => Op::new(k::Fipr, n & 12, n << 2 & 12, 0),
                0xF if n & 1 == 0 => op(k::Fsca),
                0xF if n & 3 == 1 => Op::new(k::Ftrv, n & 12, 0, 0),
                0xF if n == 3 => op(k::Fschg),
                0xF if n == 11 => op(k::Frchg),
                _ => illegal,
            },
            _ => illegal,
        },
    }
}
