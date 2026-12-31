//! The bytes of instructions with awkward operands, and of all the usual ones with vectors,
//! beside those of an assembler.

use super::packed::{EQUAL, LESS, NOT_LESS};
use super::writer::Place::{At, Code, Sum, Words};
use super::writer::{Alu, Shift, Test, Writer};

type Row = (&'static str, &'static str, fn(&mut Writer));

fn check(rows: &[Row]) {
    for (text, wanted, write) in rows {
        let mut writer = Writer::default();
        write(&mut writer);
        assert_eq!(hex(&writer), *wanted, "{text}");
    }
}

fn hex(writer: &Writer) -> String {
    let bytes = writer.code.iter();
    bytes.map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn instructions_have_the_right_bytes() {
    check(&[
        ("mov r13d, dword ptr [rbp - 128]", "448b6d80", |w| {
            w.mov(13, At(5, -128))
        }),
        ("mov rax, qword ptr [rsp + 8]", "488b442408", |w| {
            w.mov_x(0, At(4, 8))
        }),
        ("mov r8, qword ptr [r12]", "4d8b0424", |w| {
            w.mov_x(8, At(12, 0))
        }),
        ("mov eax, dword ptr [r13]", "418b4500", |w| {
            w.mov(0, At(13, 0))
        }),
        ("mov edx, dword ptr [rcx + 4*r11]", "428b1499", |w| {
            w.mov(2, Words(1, 11))
        }),
        ("mov byte ptr [rbx + rcx], sil", "4088340b", |w| {
            w.store(0, Sum(3, 1, 0), 6)
        }),
        ("mov word ptr [rbx + rcx], r8w", "664489040b", |w| {
            w.store(1, Sum(3, 1, 0), 8)
        }),
        (
            "mov qword ptr [rbp + r13 - 500], r15",
            "4e89bc2d0cfeffff",
            |w| w.store(3, Sum(5, 13, -500), 15),
        ),
        ("mov byte ptr [rbx + rcx], 0", "c6040b00", |w| {
            w.store_zero(0, Sum(3, 1, 0))
        }),
        ("mov word ptr [rbx + rcx], 0", "66c7040b0000", |w| {
            w.store_zero(1, Sum(3, 1, 0))
        }),
        ("mov dword ptr [rsp + 40], 0", "c744242800000000", |w| {
            w.store_zero(2, At(4, 40))
        }),
        (
            "mov qword ptr [rbp + 640], 0",
            "48c7858002000000000000",
            |w| w.store_zero(3, At(5, 640)),
        ),
        ("movzx eax, dil", "400fb6c7", |w| {
            w.load(0, false, 0, 7.into())
        }),
        ("movzx r8d, word ptr [rbx + rcx]", "440fb7040b", |w| {
            w.load(1, false, 8, Sum(3, 1, 0))
        }),
        ("movsx r9, sil", "4c0fbece", |w| {
            w.load(0, true, 9, 6.into())
        }),
        ("movsx rdi, r10w", "490fbffa", |w| {
            w.load(1, true, 7, 10.into())
        }),
        ("movsxd rax, r9d", "4963c1", |w| {
            w.load(2, true, 0, 9.into())
        }),
        ("mov r9d, 305419896", "41b978563412", |w| {
            w.set_x(9, 0x1234_5678)
        }),
        ("mov rsi, -2", "48c7c6feffffff", |w| w.set_x(6, !1)),
        (
            "movabs r14, 81985529216486895",
            "49beefcdab8967452301",
            |w| w.set_x(14, 0x0123_4567_89AB_CDEF),
        ),
        ("lea r9d, [rsi - 128]", "448d4e80", |w| {
            w.lea(false, 9, At(6, -128))
        }),
        ("setb sil", "400f92c6400fb6f6", |w| w.set_if(Test::Below, 6)),
        ("cmovg rax, r13", "490f4fc5", |w| {
            w.mov_if(Test::Greater, true, 0, 13.into())
        }),
        ("xor r11d, dword ptr [rsp + 56]", "44335c2438", |w| {
            w.alu(Alu::Xor, false, 11, At(4, 56))
        }),
        ("or dword ptr [rsp + 56], r11d", "44095c2438", |w| {
            w.alu_store(Alu::Or, false, At(4, 56), 11)
        }),
        ("sub r12d, 5", "4183ec05", |w| {
            w.alu_const(Alu::Sub, false, 12, 5)
        }),
        (
            "cmp dword ptr [rsp + 120], 65536",
            "817c247800000100",
            |w| w.alu_const(Alu::Cmp, false, At(4, 120), 65536),
        ),
        ("add rsp, 152", "4881c498000000", |w| {
            w.alu_const(Alu::Add, true, 4, 152)
        }),
        ("test r9, r9", "4d85c9", |w| w.test(true, 9)),
        ("test ecx, 503316480", "f7c10000001e", |w| {
            w.test_const(1.into(), 0x1E00_0000)
        }),
        ("not r13", "49f7d5", |w| w.not(true, 13)),
        ("idiv r11d", "41f7fb", |w| w.div(true, 11)),
        ("imul r11d, dword ptr [rsp + 8]", "440faf5c2408", |w| {
            w.mul(false, 11, At(4, 8))
        }),
        ("sar r8d, 7", "41c1f807", |w| {
            w.shift_const(Shift::RightSigned, false, 8, 7)
        }),
        ("shlx rax, rsi, r8", "c4e2b9f7c6", |w| {
            w.shift_by(Shift::Left, true, 0, 6.into(), 8)
        }),
        ("sarx r9d, r14d, r15d", "c44202f7ce", |w| {
            w.shift_by(Shift::RightSigned, false, 9, 14.into(), 15)
        }),
        ("lzcnt r11d, r11d", "f3450fbddb", |w| {
            w.leading_zeros(11, 11)
        }),
        ("stmxcsr dword ptr [rsp + 8]", "0fae5c2408", |w| {
            w.store_rounding(At(4, 8))
        }),
        ("ldmxcsr dword ptr [rsp + 208]", "0fae9424d0000000", |w| {
            w.load_rounding(At(4, 208))
        }),
        ("jmp r9", "41ffe1", |w| w.jump_reg(9)),
        (
            "vmovups xmm8, xmmword ptr [rbp - 640]",
            "c578108580fdffff",
            |w| w.movups(8, At(5, -640)),
        ),
        (
            "vmovups xmmword ptr [rbx + rcx], xmm12",
            "c57811240b",
            |w| w.movups_store(Sum(3, 1, 0), 12),
        ),
        ("vmovss xmm9, dword ptr [rbp + 8]", "c57a104d08", |w| {
            w.movss_load(9, At(5, 8))
        }),
        ("vmovss dword ptr [rbp + 8], xmm9", "c57a114d08", |w| {
            w.movss_store(At(5, 8), 9)
        }),
        ("vmovlps qword ptr [rbx + rcx], xmm9", "c578130c0b", |w| {
            w.movlps_store(Sum(3, 1, 0), 9)
        }),
        ("vmovd xmm9, r11d", "c441796ecb", |w| w.movd(9, 11)),
        ("vmovd esi, xmm12", "c5797ee6", |w| w.lowest(false, 6, 12)),
        ("vmovq r9, xmm12", "c441f97ee1", |w| w.lowest(true, 9, 12)),
        ("vpextrq r8, xmm9, 1", "c443f916c801", |w| {
            w.extract(true, 8, 9, 1)
        }),
        ("vpextrd esi, xmm9, 3", "c4637916ce03", |w| {
            w.extract(false, 6, 9, 3)
        }),
        ("vpinsrq xmm9, xmm9, rdi, 1", "c463b122cf01", |w| {
            w.insert(true, 9, 9, 7, 1)
        }),
        ("vpinsrd xmm9, xmm9, r11d, 1", "c4433122cb01", |w| {
            w.insert(false, 9, 9, 11, 1)
        }),
        ("vpbroadcastd xmm9, xmm9", "c4427958c9", |w| {
            w.pbroadcastd(9, 9)
        }),
        ("vpermilps xmm14, xmm12, 170", "c4437904f4aa", |w| {
            w.permilps(14, 12, 170)
        }),
        ("vpshuflw xmm1, xmm9, 27", "c4c17b70c91b", |w| {
            w.pshuflw(1, 9, 27)
        }),
        ("vpshufhw xmm1, xmm1, 27", "c5fa70c91b", |w| {
            w.pshufhw(1, 1, 27)
        }),
        ("vblendps xmm9, xmm9, xmm4, 12", "c463310ccc0c", |w| {
            w.blendps(9, 9, 4, 12)
        }),
        ("vinsertps xmm9, xmm9, xmm4, 144", "c4633121cc90", |w| {
            w.insertps(9, 9, 4, 144)
        }),
        ("vblendvps xmm9, xmm14, xmm1, xmm15", "c463094ac9f0", |w| {
            w.choose(9, 14, 1, 15)
        }),
        (
            "vcmpgeps xmm14, xmm9, xmmword ptr [rbp + 16]",
            "c530c275100d",
            |w| w.cmpps(14, 9, At(5, 16), NOT_LESS),
        ),
        ("vcmpltps xmm3, xmm9, xmm1", "c5b0c2d901", |w| {
            w.cmpps(3, 9, 1, LESS)
        }),
        ("vucomiss xmm9, xmm14", "c441782ece", |w| w.ucomiss(9, 14)),
        ("vmovmskps r11d, xmm9", "c4417850d9", |w| w.movmskps(11, 9)),
        ("vpmovmskb eax, xmm1", "c5f9d7c1", |w| w.pmovmskb(0, 1)),
        ("vsqrtss xmm2, xmm9, xmm9", "c4c13251d1", |w| {
            w.sqrtss(2, 9, 9)
        }),
        ("vpsrad xmm9, xmm12, 31", "c4c13172e41f", |w| {
            w.shift_parts(2, 4, 9, 12, 31)
        }),
        ("vpsllq xmm2, xmm1, 48", "c5e973f130", |w| {
            w.shift_parts(3, 6, 2, 1, 48)
        }),
        ("vpsrlw xmm9, xmm4, 3", "c5b171d403", |w| {
            w.shift_parts(1, 2, 9, 4, 3)
        }),
        ("vpalignr xmm9, xmm4, xmm12, 5", "c443590fcc05", |w| {
            w.palignr(9, 4, 12, 5)
        }),
        ("vpminud xmm9, xmm4, xmm12", "c442593bcc", |w| {
            w.pminud(9, 4, 12)
        }),
        ("vcvttps2dq xmm9, xmm12", "c4417a5bcc", |w| {
            w.cvttps2dq(9, 12)
        }),
        ("vcvtdq2ps xmm9, xmm12", "c441785bcc", |w| w.cvtdq2ps(9, 12)),
        ("vmovsldup xmm14, xmm9", "c4417a12f1", |w| w.movsldup(14, 9)),
        ("vmovshdup xmm14, xmm9", "c4417a16f1", |w| w.movshdup(14, 9)),
        ("vmovhlps xmm9, xmm9, xmm4", "c53012cc", |w| {
            w.movhlps(9, 9, 4)
        }),
        ("vpackusdw xmm9, xmm14, xmm15", "c442092bcf", |w| {
            w.packusdw(9, 14, 15)
        }),
    ]);
}

/// All with xmm9, xmm12 and xmm4.
#[test]
fn vectors_have_the_right_bytes() {
    check(&[
        ("andps", "c51854cc", |w| w.andps(9, 12, 4)),
        ("orps", "c51856cc", |w| w.orps(9, 12, 4)),
        ("xorps", "c51857cc", |w| w.xorps(9, 12, 4)),
        ("addps", "c51858cc", |w| w.addps(9, 12, 4)),
        ("mulps", "c51859cc", |w| w.mulps(9, 12, 4)),
        ("subps", "c5185ccc", |w| w.subps(9, 12, 4)),
        ("minps", "c5185dcc", |w| w.minps(9, 12, 4)),
        ("maxps", "c5185fcc", |w| w.maxps(9, 12, 4)),
        ("addss", "c51a58cc", |w| w.addss(9, 12, 4)),
        ("mulss", "c51a59cc", |w| w.mulss(9, 12, 4)),
        ("subss", "c51a5ccc", |w| w.subss(9, 12, 4)),
        ("divss", "c51a5ecc", |w| w.divss(9, 12, 4)),
        ("sqrtss", "c51a51cc", |w| w.sqrtss(9, 12, 4)),
        ("movlhps", "c51816cc", |w| w.movlhps(9, 12, 4)),
        ("movhlps", "c51812cc", |w| w.movhlps(9, 12, 4)),
        ("pand", "c519dbcc", |w| w.pand(9, 12, 4)),
        ("por", "c519ebcc", |w| w.por(9, 12, 4)),
        ("pxor", "c519efcc", |w| w.pxor(9, 12, 4)),
        ("paddb", "c519fccc", |w| w.paddb(9, 12, 4)),
        ("paddw", "c519fdcc", |w| w.paddw(9, 12, 4)),
        ("paddd", "c519fecc", |w| w.paddd(9, 12, 4)),
        ("paddq", "c519d4cc", |w| w.paddq(9, 12, 4)),
        ("psubb", "c519f8cc", |w| w.psubb(9, 12, 4)),
        ("psubw", "c519f9cc", |w| w.psubw(9, 12, 4)),
        ("psubd", "c519facc", |w| w.psubd(9, 12, 4)),
        ("psubq", "c519fbcc", |w| w.psubq(9, 12, 4)),
        ("paddsb", "c519eccc", |w| w.paddsb(9, 12, 4)),
        ("paddsw", "c519edcc", |w| w.paddsw(9, 12, 4)),
        ("psubsb", "c519e8cc", |w| w.psubsb(9, 12, 4)),
        ("psubsw", "c519e9cc", |w| w.psubsw(9, 12, 4)),
        ("paddusb", "c519dccc", |w| w.paddusb(9, 12, 4)),
        ("paddusw", "c519ddcc", |w| w.paddusw(9, 12, 4)),
        ("psubusb", "c519d8cc", |w| w.psubusb(9, 12, 4)),
        ("psubusw", "c519d9cc", |w| w.psubusw(9, 12, 4)),
        ("pcmpgtb", "c51964cc", |w| w.pcmpgtb(9, 12, 4)),
        ("pcmpgtw", "c51965cc", |w| w.pcmpgtw(9, 12, 4)),
        ("pcmpgtd", "c51966cc", |w| w.pcmpgtd(9, 12, 4)),
        ("pcmpeqb", "c51974cc", |w| w.pcmpeqb(9, 12, 4)),
        ("pcmpeqw", "c51975cc", |w| w.pcmpeqw(9, 12, 4)),
        ("pcmpeqd", "c51976cc", |w| w.pcmpeqd(9, 12, 4)),
        ("pmaxsb", "c462193ccc", |w| w.pmaxsb(9, 12, 4)),
        ("pmaxsw", "c519eecc", |w| w.pmaxsw(9, 12, 4)),
        ("pmaxsd", "c462193dcc", |w| w.pmaxsd(9, 12, 4)),
        ("pminsb", "c4621938cc", |w| w.pminsb(9, 12, 4)),
        ("pminsw", "c519eacc", |w| w.pminsw(9, 12, 4)),
        ("pminsd", "c4621939cc", |w| w.pminsd(9, 12, 4)),
        ("pminub", "c519dacc", |w| w.pminub(9, 12, 4)),
        ("pminuw", "c462193acc", |w| w.pminuw(9, 12, 4)),
        ("pminud", "c462193bcc", |w| w.pminud(9, 12, 4)),
        ("pmaxud", "c462193fcc", |w| w.pmaxud(9, 12, 4)),
        ("punpcklbw", "c51960cc", |w| w.punpcklbw(9, 12, 4)),
        ("punpcklwd", "c51961cc", |w| w.punpcklwd(9, 12, 4)),
        ("punpckldq", "c51962cc", |w| w.punpckldq(9, 12, 4)),
        ("punpcklqdq", "c5196ccc", |w| w.punpcklqdq(9, 12, 4)),
        ("punpckhbw", "c51968cc", |w| w.punpckhbw(9, 12, 4)),
        ("punpckhwd", "c51969cc", |w| w.punpckhwd(9, 12, 4)),
        ("punpckhdq", "c5196acc", |w| w.punpckhdq(9, 12, 4)),
        ("punpckhqdq", "c5196dcc", |w| w.punpckhqdq(9, 12, 4)),
        ("packsswb", "c51963cc", |w| w.packsswb(9, 12, 4)),
        ("packssdw", "c5196bcc", |w| w.packssdw(9, 12, 4)),
        ("packuswb", "c51967cc", |w| w.packuswb(9, 12, 4)),
        ("packusdw", "c462192bcc", |w| w.packusdw(9, 12, 4)),
        ("pmullw", "c519d5cc", |w| w.pmullw(9, 12, 4)),
        ("pmulhw", "c519e5cc", |w| w.pmulhw(9, 12, 4)),
        ("pshufb", "c4621900cc", |w| w.pshufb(9, 12, 4)),
    ]);
}

/// Distances count from the end of the instruction, wherever the code lies.
#[test]
fn places_in_the_code_are_found() {
    let mut writer = Writer {
        base: 0x100,
        ..Writer::default()
    };
    writer.jump(0x100);
    writer.permilps(1, Code(0x200), 0);
    let hole = writer.jump_if(Test::Greater);
    writer.ret();
    writer.land(hole);
    assert_eq!(
        hex(&writer),
        "e9fbffffff".to_owned() + "c4e379040df100000000" + "0f8f01000000" + "c3"
    );
}

#[test]
fn more_instructions_have_the_right_bytes() {
    check(&[
        (
            "vcmpeqss xmm1, xmm12, dword ptr [rbp + 64]",
            "c59ac24d4000",
            |w| w.cmpss(1, 12, At(5, 64), EQUAL),
        ),
        ("vfmadd231ss xmm0, xmm4, xmm13", "c4c259b9c5", |w| {
            w.fmadd231ss(0, 4, 13)
        }),
        ("vcvtsi2ss xmm9, xmm9, r10d", "c441322aca", |w| {
            w.cvtsi2ss(9, 9, 10)
        }),
        ("vcvttss2si r10d, xmm9", "c4417a2cd1", |w| {
            w.cvttss2si(10, 9)
        }),
        ("cmp byte ptr [r14 + rdx], 0", "41803c1600", |w| {
            w.compare_byte(Sum(14, 2, 0), 0)
        }),
        ("ror r12d, 16", "41c1cc10", |w| {
            w.shift_const(Shift::TurnRight, false, 12, 16)
        }),
        ("movsx r13d, byte ptr [rbx + rax]", "440fbe2c03", |w| {
            w.load_signed(0, 13, Sum(3, 0, 0))
        }),
        ("movsx esi, word ptr [rbx + rax]", "0fbf3403", |w| {
            w.load_signed(1, 6, Sum(3, 0, 0))
        }),
        ("imul r11d, dword ptr [rbp + 40]", "440faf5d28", |w| {
            w.mul(false, 11, At(5, 40))
        }),
    ]);
}
