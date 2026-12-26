//! Decoded instructions of the SH-4, one number of 64 bits each.
//!
//! | bits | |
//! |---|---|
//! | 0-7 | kind |
//! | 8-11 | register n |
//! | 12-15 | register m |
//! | 16-27 | a small number, in the unit it is used in (signed or not, as the kind says) |
//! | 48-63 | time from this instruction to the end of its run (`code.rs`) |
//!
//! A jump with a slot has its distance in bits 8 to 19 and the instruction in the slot, in
//! the form above, from bit 20 on.

/// Bits of an instruction without its time.
pub const BODY: u32 = 28;
pub const SLOT_AT: u32 = 20;
pub const REST_AT: u32 = 48;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(transparent)]
pub struct Op(pub u64);

impl Op {
    pub const fn new(kind: u8, n: u32, m: u32, number: i32) -> Self {
        let number = (number as u32 & 0xFFF) as u64;
        Self(kind as u64 | (n as u64 & 15) << 8 | (m as u64 & 15) << 12 | number << 16)
    }

    pub const fn jump(kind: u8, argument: i32, slot: Self) -> Self {
        let argument = (argument as u32 & 0xFFF) as u64;
        Self(kind as u64 | argument << 8 | (slot.0 & ((1 << BODY) - 1)) << SLOT_AT)
    }

    #[inline(always)]
    pub const fn kind(self) -> u8 {
        self.0 as u8
    }
    #[inline(always)]
    pub const fn with_kind(self, kind: u8) -> Self {
        Self(self.0 & !0xFF | kind as u64)
    }
    #[inline(always)]
    pub const fn n(self) -> usize {
        (self.0 >> 8) as usize & 15
    }
    #[inline(always)]
    pub const fn m(self) -> usize {
        (self.0 >> 12) as usize & 15
    }
    #[inline(always)]
    pub const fn number(self) -> u32 {
        (self.0 >> 16) as u32 & 0xFFF
    }
    #[inline(always)]
    pub const fn signed(self) -> u32 {
        ((self.0 as i64) << 36 >> 52) as u32
    }
    /// How far a jump goes, in instructions.
    #[inline(always)]
    pub const fn distance(self) -> i32 {
        ((self.0 as i64) << 44 >> 52) as i32
    }
    #[inline(always)]
    pub const fn slot(self) -> Self {
        Self(self.0 >> SLOT_AT & ((1 << BODY) - 1))
    }
    #[inline(always)]
    pub const fn rest(self) -> u64 {
        self.0 >> REST_AT
    }
}

macro_rules! kinds {
    ($($name:ident $cost:literal,)*) => {
        #[derive(Clone, Copy, Debug)]
        #[repr(u8)]
        #[allow(clippy::upper_case_acronyms)]
        enum Kind { $($name,)* }
        /// What an instruction does, as numbers to match on.
        #[allow(non_upper_case_globals)]
        pub mod kind {
            $(pub const $name: u8 = super::Kind::$name as u8;)*
            pub const LAST: u8 = [$($name),*].len() as u8 - 1;
        }
        const COSTS: [u8; 256] = {
            let mut costs = [2; 256];
            $(costs[Kind::$name as usize] = $cost;)*
            costs
        };
        #[cfg(feature = "profile")]
        pub const NAMES: &[&str] = &[$(stringify!($name),)*];
    };
}

// The time is in half cycles, on average: the processor can begin two instructions at once, but
// often waits for a result or for memory.
kinds! {
    Undecoded 0,
    // Moves.
    Nop 1, MovImm 1, Mov 1, MovT 2, MovA 2, SwapB 2, SwapW 2, Xtrct 2,
    LoadPcW 3, LoadPcL 3,
    LoadB 3, LoadW 3, LoadL 3, LoadIncB 3, LoadIncW 3, LoadIncL 3,
    LoadAtB 3, LoadAtW 3, LoadAtL 3, LoadIndexB 3, LoadIndexW 3, LoadIndexL 3,
    LoadGbrB 3, LoadGbrW 3, LoadGbrL 3,
    StoreB 2, StoreW 2, StoreL 2, StoreDecB 2, StoreDecW 2, StoreDecL 2,
    StoreAtB 2, StoreAtW 2, StoreAtL 2, StoreIndexB 2, StoreIndexW 2, StoreIndexL 2,
    StoreGbrB 2, StoreGbrW 2, StoreGbrL 2,
    // Calculations.
    Add 1, AddImm 1, AddC 2, AddV 2, Sub 1, SubC 2, SubV 2, Neg 1, NegC 2,
    CmpEqImm 1, CmpEq 1, CmpHs 1, CmpGe 1, CmpHi 1, CmpGt 1, CmpPz 1, CmpPl 1, CmpStr 2,
    Div0S 2, Div0U 2, Div1 2, Dt 1,
    MulL 4, MulsW 4, MuluW 4, DmulsL 4, DmuluL 4, MacL 8, MacW 8,
    ExtsB 1, ExtsW 1, ExtuB 1, ExtuW 1,
    And 1, AndImm 1, Or 1, OrImm 1, Xor 1, XorImm 1, Not 1, Tst 1, TstImm 1,
    AndB 8, OrB 8, XorB 8, TstB 6, TasB 10,
    Rotl 1, Rotr 1, Rotcl 1, Rotcr 1, Shad 1, Shld 1, Shll 1, Shlr 1, Shar 1,
    Shll2 1, Shlr2 1, Shll8 1, Shlr8 1, Shll16 1, Shlr16 1,
    // System.
    ClrMac 2, ClrS 2, SetS 2, ClrT 1, SetT 1, Ocb 2, MovCa 4, Pref 2,
    StsMach 4, StsMacl 4, StsPr 4, StsFpul 2, StsFpscr 2,
    StsDecMach 4, StsDecMacl 4, StsDecPr 4, StsDecFpul 2, StsDecFpscr 2,
    LdsMach 2, LdsMacl 2, LdsPr 4, LdsFpul 2, LdsFpscr 4,
    LdsIncMach 4, LdsIncMacl 4, LdsIncPr 4, LdsIncFpul 2, LdsIncFpscr 4,
    // Control registers, by m: see `decode::control`.
    Stc 4, StcDec 4, Ldc 4, LdcInc 6,
    // Floating point.
    Fldi0 1, Fldi1 1, FmovReg 1, Flds 1, Fsts 1, Fabs 1, Fneg 1,
    FmovLoad 3, FmovLoadIndex 3, FmovLoadInc 3, FmovStore 2, FmovStoreIndex 2, FmovStoreDec 2,
    Fadd 3, Fsub 3, Fmul 3, Fdiv 24, FcmpEq 3, FcmpGt 3, Fmac 3, Fsqrt 22,
    FloatFpul 3, Ftrc 3, Fcnvds 3, Fcnvsd 3, Fipr 3, Ftrv 8, Fsca 6, Fsrra 3, Frchg 1, Fschg 1,
    // The end of a run: jumps, and what has to look at events.
    Bt 2, Bf 2, BtS 2, BfS 2, Bra 2, Bsr 2, Braf 4, Bsrf 4, Jmp 4, Jsr 4, Rts 4,
    Rte 10, Trapa 14, Sleep 8, LdcSr 8, LdcIncSr 8,
    // Our own BIOS, called through an opcode that no program has.
    Service 8,
    Illegal 2,
    // The last place of a page, unless `looks_at_events`.
    PageEnd 0,
    // Several times ROTCL and DIV1, which is how all programs divide. It stands in the place of
    // the first ROTCL, the others are there as well: see `code.rs`.
    Divide 1,
}

/// What an instruction costs, in half cycles.
pub fn cost(kind: u8) -> u32 {
    u32::from(COSTS[usize::from(kind)])
}

/// Whether a run ends with this instruction.
pub fn ends_run(kind: u8) -> bool {
    (kind::Bt..=kind::PageEnd).contains(&kind)
}

/// Whether the instruction behind it runs before the jump.
pub fn has_slot(kind: u8) -> bool {
    (kind::BtS..=kind::Rts).contains(&kind) || kind == kind::Rte
}

/// Whether the main loop looks at events after it anyway. BT and BF do so only if they jump.
pub fn looks_at_events(kind: u8) -> bool {
    has_slot(kind)
        || matches!(
            kind,
            kind::Trapa | kind::Sleep | kind::Service | kind::LdcSr | kind::LdcIncSr
        )
}
