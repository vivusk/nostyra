//! Starts cartridges without the console's boot ROM.
//!
//! The start of a cartridge is encrypted with RSA so that only Atari could make cartridges
//! that run. The boot ROM decrypts it with the public key, checks it and jumps there. The
//! method is documented, and the key follows from the encrypted loaders that homebrew tools
//! publish together with their plain text. What is in the ROM area here is our own: a call
//! into the emulator, and the one routine that Atari's own loader uses.

/// Bytes in a block, and in what it holds once decrypted.
const BLOCK: usize = 51;
const PLAIN: usize = BLOCK - 1;
const MOST_BLOCKS: usize = 5;
/// The first byte of a decrypted block.
const MARK: u8 = 0x15;

const LIMBS: usize = 13;
/// A number of 416 bits, the lowest limb first.
type Number = [u32; LIMBS];

/// 0x35b5a394_2806d8a2_2695d771_b23cfd56_1c4a19b6_a3b02600_365a306e_3c4d6338_1bd41c13_
/// 6489364c_f2ba2a58_f4fee1fd_ac7e79
const KEY: Number = [
    0xFDAC_7E79,
    0x58F4_FEE1,
    0x4CF2_BA2A,
    0x1364_8936,
    0x381B_D41C,
    0x6E3C_4D63,
    0x0036_5A30,
    0xB6A3_B026,
    0x561C_4A19,
    0x71B2_3CFD,
    0xA226_95D7,
    0x9428_06D8,
    0x0035_B5A3,
];

/// Doubles `number` and adds `other` if `add`; the result is less than `KEY` if both are.
fn double_and_add(number: &mut Number, other: &Number, add: bool) {
    // Both steps stay below 2^416, as the key has only 406 bits.
    let mut carry = 0;
    for (limb, &other) in number.iter_mut().zip(other) {
        let sum = 2 * u64::from(*limb) + if add { u64::from(other) } else { 0 } + carry;
        *limb = sum as u32;
        carry = sum >> 32;
    }
    while !is_less(number, &KEY) {
        let mut borrow = false;
        for (limb, key) in number.iter_mut().zip(KEY) {
            let (difference, first) = limb.overflowing_sub(key);
            let (difference, second) = difference.overflowing_sub(borrow.into());
            *limb = difference;
            borrow = first || second;
        }
    }
}

fn is_less(a: &Number, b: &Number) -> bool {
    a.iter().rev().lt(b.iter().rev())
}

fn multiply(a: &Number, b: &Number) -> Number {
    let mut product = [0; LIMBS];
    for limb in a.iter().rev() {
        for bit in (0..32).rev() {
            double_and_add(&mut product, b, limb >> bit & 1 != 0);
        }
    }
    product
}

/// Decrypts what starts at the beginning of `data` and returns it with the number of bytes
/// it took; `None` if it is not a valid loader.
pub fn decrypt(data: impl Fn(usize) -> u8) -> Option<(Vec<u8>, usize)> {
    let blocks = usize::from(data(0).wrapping_neg());
    if !(1..=MOST_BLOCKS).contains(&blocks) {
        return None;
    }
    let mut plain = Vec::with_capacity(blocks * PLAIN);
    let mut sum = 0u8;
    for block in 0..blocks {
        let at = |byte: usize| data(1 + block * BLOCK + byte);
        let secret: Number = std::array::from_fn(|limb| {
            u32::from_le_bytes(std::array::from_fn(|i| {
                let byte = 4 * limb + i;
                if byte < BLOCK {
                    at(byte)
                } else {
                    0
                }
            }))
        });
        if !is_less(&secret, &KEY) {
            return None;
        }
        let cube = multiply(&multiply(&secret, &secret), &secret);
        let bytes: Vec<u8> = cube.iter().flat_map(|limb| limb.to_le_bytes()).collect();
        if bytes[PLAIN] != MARK {
            return None;
        }
        // The bytes are differences.
        for difference in &bytes[..PLAIN] {
            sum = sum.wrapping_add(*difference);
            plain.push(sum);
        }
    }
    (sum == 0).then_some((plain, 1 + blocks * BLOCK))
}

/// Where a loader goes, and where it starts.
pub const LOADER: u16 = 0x200;
/// Our calls into the emulator: load another encrypted part from the cartridge to the
/// address at 5 and run `LOADER`; and start over.
pub const LOAD_NEXT: u16 = 0xFE4A;
pub const RESTART: u16 = 0xFF80;
/// An opcode without a function that stands for such a call.
const CALL: u8 = 0x02;

pub const ROM: u16 = 0xFE00;
pub const ROM_SIZE: usize = 0x200;

/// Selects page A of the cartridge: shifts it out, the highest bit first.
const SELECT_PAGE: [u8; 31] = [
    0x48, 0xDA, 0x5A, // pha, phx, phy
    0xA0, 8, // ldy #8
    0xA2, 0,    // next: ldx #0
    0x0A, // asl
    0x90, 2, // bcc send
    0xA2, 2, // ldx #2
    0x8E, 0x8B, 0xFD, // send: stx IODAT
    0xA2, 3, // ldx #3
    0x8E, 0x87, 0xFD, // stx SYSCTL1
    0xCA, // dex
    0x8E, 0x87, 0xFD, // stx SYSCTL1
    0x88, // dey
    0xD0, 0xEA, // bne next
    0x7A, 0xFA, 0x68, 0x60, // ply, plx, pla, rts
];

/// What the processor sees from `ROM` on, up to the vectors.
pub fn rom() -> [u8; ROM_SIZE] {
    let mut rom = [0; ROM_SIZE];
    rom[..SELECT_PAGE.len()].copy_from_slice(&SELECT_PAGE);
    rom[usize::from(LOAD_NEXT - ROM)] = CALL;
    rom[usize::from(RESTART - ROM)] = CALL;
    // NMI, reset and IRQ. Programs switch the ROM off before they use interrupts.
    for (vector, target) in [(0x1FA, 0x3000), (0x1FC, RESTART), (0x1FE, RESTART)] {
        rom[vector..vector + 2].copy_from_slice(&target.to_le_bytes());
    }
    rom
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loader of the ROM that the project wrote itself.
    const CART: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.lnx");

    #[test]
    fn a_loader_is_decrypted() {
        let (plain, length) = decrypt(|at| CART[64 + at]).expect("a valid loader");
        assert_eq!((plain.len(), length), (50, 52));
    }

    #[test]
    fn damaged_loaders_are_refused() {
        for byte in 0..52 {
            let changed = |at: usize| CART[64 + at] ^ u8::from(at == byte);
            assert!(decrypt(changed).is_none(), "byte {byte}");
        }
        assert!(decrypt(|_| 0xFF).is_none());
        assert!(decrypt(|_| 0).is_none());
    }
}
