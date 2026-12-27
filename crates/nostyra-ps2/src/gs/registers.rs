//! The graphics chip's registers, those that drawing goes by.

/// What exists twice; the primitive says which one counts.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Context {
    pub tex0: u64,
    pub tex1: u64,
    pub clamp: u64,
    pub offset: u64,
    pub scissor: u64,
    pub alpha: u64,
    pub test: u64,
    pub fba: u64,
    pub frame: u64,
    pub zbuf: u64,
    pub mips: [u64; 2],
}

kept!(Context {
    tex0,
    tex1,
    clamp,
    offset,
    scissor,
    alpha,
    test,
    fba,
    frame,
    zbuf,
    mips
});

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Registers {
    pub context: [Context; 2],
    pub prim: u64,
    pub prmode: u64,
    pub prmodecont: u64,
    pub rgbaq: u64,
    pub st: u64,
    pub uv: u64,
    pub fog: u64,
    pub texclut: u64,
    pub texa: u64,
    pub fogcol: u64,
    pub dimx: u64,
    pub dthe: u64,
    pub colclamp: u64,
    pub pabe: u64,
    pub scanmsk: u64,
    pub bitbltbuf: u64,
    pub trxpos: u64,
    pub trxreg: u64,
    pub trxdir: u64,
}

kept!(Registers {
    context,
    prim,
    prmode,
    prmodecont,
    rgbaq,
    st,
    uv,
    fog,
    texclut,
    texa,
    fogcol,
    dimx,
    dthe,
    colclamp,
    pabe,
    scanmsk,
    bitbltbuf,
    trxpos,
    trxreg,
    trxdir
});

/// Numbers of registers.
pub mod number {
    pub const PRIM: u8 = 0x00;
    pub const RGBAQ: u8 = 0x01;
    pub const ST: u8 = 0x02;
    pub const UV: u8 = 0x03;
    pub const XYZF2: u8 = 0x04;
    pub const XYZ2: u8 = 0x05;
    pub const FOG: u8 = 0x0A;
    pub const XYZF3: u8 = 0x0C;
    pub const XYZ3: u8 = 0x0D;
    pub const HWREG: u8 = 0x54;
}

/// The registers that the main processor reads and writes itself.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Privileged {
    pub pmode: u64,
    pub smode1: u64,
    pub smode2: u64,
    pub dispfb: [u64; 2],
    pub display: [u64; 2],
    pub extbuf: u64,
    pub extdata: u64,
    pub extwrite: u64,
    pub bgcolor: u64,
    pub csr: u64,
    pub imr: u64,
    pub busdir: u64,
    pub siglblid: u64,
}

kept!(Privileged {
    pmode,
    smode1,
    smode2,
    dispfb,
    display,
    extbuf,
    extdata,
    extwrite,
    bgcolor,
    csr,
    imr,
    busdir,
    siglblid
});

/// Bits of the status register that ask for an interrupt.
pub mod csr {
    pub const SIGNAL: u64 = 1;
    pub const FINISH: u64 = 1 << 1;
    pub const HSYNC: u64 = 1 << 2;
    pub const VSYNC: u64 = 1 << 3;
    pub const FIELD: u64 = 1 << 13;
}

#[inline(always)]
pub const fn bits(value: u64, from: u32, count: u32) -> u32 {
    ((value >> from) & ((1 << count) - 1)) as u32
}
