//! The bytes of some instructions with awkward operands, beside those of an assembler.

use super::arithmetic::{Alu, Shift};
use super::asm::Place::{At, Code, Sum};
use super::asm::{Asm, Cond};
use super::vector::NOT_ABOVE;

#[test]
fn instructions_have_the_right_bytes() {
    type Row = (&'static str, &'static str, fn(&mut Asm));
    let rows: &[Row] = &[
        ("mov r13d, dword ptr [rbp + -128]", "448b6d80", |a| {
            a.mov(13, At(5, -128))
        }),
        ("mov edi, dword ptr [rbp + 128]", "8bbd80000000", |a| {
            a.mov(7, At(5, 128))
        }),
        ("mov rax, qword ptr [rsp + 8]", "488b442408", |a| {
            a.mov_x(0, At(4, 8))
        }),
        ("mov r8, qword ptr [r12 + 0]", "4d8b0424", |a| {
            a.mov_x(8, At(12, 0))
        }),
        ("mov eax, dword ptr [r13 + 0]", "418b4500", |a| {
            a.mov(0, At(13, 0))
        }),
        ("mov byte ptr [rbx + rdx + 0], sil", "40883413", |a| {
            a.store(0, Sum(3, 2, 0), 6)
        }),
        ("mov byte ptr [rbx + rdx + 0], al", "880413", |a| {
            a.store(0, Sum(3, 2, 0), 0)
        }),
        ("mov word ptr [rbx + rdx + 0], r8w", "6644890413", |a| {
            a.store(1, Sum(3, 2, 0), 8)
        }),
        (
            "mov qword ptr [rbp + r13 + -500], r15",
            "4e89bc2d0cfeffff",
            |a| a.store(3, Sum(5, 13, -500), 15),
        ),
        (
            "mov dword ptr [rbp + 8], 305419896",
            "c7450878563412",
            |a| a.store_const(At(5, 8), 0x1234_5678),
        ),
        ("movzx r8d, byte ptr [rbx + rdx + 0]", "440fb60413", |a| {
            a.load(0, 8, Sum(3, 2, 0))
        }),
        ("movzx eax, word ptr [rbx + rdx + 0]", "0fb70413", |a| {
            a.load(1, 0, Sum(3, 2, 0))
        }),
        ("movzx eax, dil", "400fb6c7", |a| a.zero_byte(0, 7)),
        ("movsx r9d, sil", "440fbece", |a| a.sign_byte(9, 6)),
        ("movsx r9d, r10w", "450fbfca", |a| a.sign_half(9, 10)),
        ("movsxd rax, r9d", "4963c1", |a| a.sign_word(0, 9)),
        (
            "movbe r13w, word ptr [rbx + rdx + 0]",
            "66440f38f02c13",
            |a| a.load_turned(1, 13, Sum(3, 2, 0)),
        ),
        (
            "movbe esi, dword ptr [rbx + rdx + 16]",
            "0f38f0741310",
            |a| a.load_turned(2, 6, Sum(3, 2, 16)),
        ),
        (
            "movbe qword ptr [rbx + rdx + 0], rax",
            "480f38f10413",
            |a| a.store_turned(3, Sum(3, 2, 0), 0),
        ),
        ("rol ax, 8", "66c1c008", |a| a.turn(1, 0)),
        ("bswap r9d", "410fc9", |a| a.turn(2, 9)),
        ("bswap rax", "480fc8", |a| a.turn(3, 0)),
        ("push r12", "4154", |a| a.push(12)),
        ("pop rbp", "5d", |a| a.pop(5)),
        ("lea ecx, [rsi + -128]", "8d4e80", |a| a.lea(1, At(6, -128))),
        ("lea ecx, [r13 + r8 + 0]", "438d4c0500", |a| {
            a.lea(1, Sum(13, 8, 0))
        }),
        ("sub dword ptr [rbp + 8], 5", "836d0805", |a| {
            a.alu_const(Alu::Sub, At(5, 8), 5)
        }),
        ("and r9d, 305419896", "4181e178563412", |a| {
            a.alu_const(Alu::And, 9, 0x1234_5678)
        }),
        ("add rsp, 305419896", "4881c478563412", |a| {
            a.alu_x_const(Alu::Add, 4, 0x1234_5678)
        }),
        ("or byte ptr [rbp + 8], 5", "804d0805", |a| {
            a.alu_byte_const(Alu::Or, At(5, 8), 5)
        }),
        ("test byte ptr [rbp + 8], 32", "f6450820", |a| {
            a.test_byte_const(At(5, 8), 32)
        }),
        ("setb byte ptr [rbp + 8]", "0f924508", |a| {
            a.store_if(Cond::Below, At(5, 8))
        }),
        ("imul r9d, esi, 305419896", "4469ce78563412", |a| {
            a.mul_const(9, 6, 0x1234_5678)
        }),
        ("idiv r8d", "41f7f8", |a| a.div_signed(8)),
        ("shr r8d, 7", "41c1e807", |a| {
            a.shift_const(Shift::Right, 8, 7)
        }),
        ("rol eax, cl", "d3c0", |a| a.rotate_left_by_rcx(0)),
        ("cmovg eax, edx", "0f4fc2", |a| {
            a.mov_if(Cond::Greater, 0, 2)
        }),
        ("lzcnt r9d, r10d", "f3450fbdca", |a| a.leading_zeros(9, 10)),
        ("andn esi, r9d, r15d", "c4c230f2f7", |a| a.and_not(6, 9, 15)),
        ("shlx rax, rsi, r8", "c4e2b9f7c6", |a| {
            a.shift_by(Shift::Left, true, 0, 6, 8)
        }),
        ("sarx rdx, rax, r15", "c4e282f7d0", |a| {
            a.shift_by(Shift::RightSigned, true, 2, 0, 15)
        }),
        ("rorx r9d, esi, 9", "c4637bf0ce09", |a| {
            a.rotate_right(false, 9, 6, 9)
        }),
        ("rorx rdx, rax, 52", "c4e3fbf0d034", |a| {
            a.rotate_right(true, 2, 0, 52)
        }),
        (
            "vmovups xmm8, xmmword ptr [rbp + -640]",
            "c578108580fdffff",
            |a| a.load_pair(8, At(5, -640)),
        ),
        (
            "vmovups xmmword ptr [rsp + 8], xmm15",
            "c578117c2408",
            |a| a.store_pair(At(4, 8), 15),
        ),
        ("vaddsd xmm0, xmm9, xmm15", "c4c13358c7", |a| {
            a.addsd(0, 9, 15)
        }),
        ("vaddpd xmm13, xmm2, xmm7", "c56958ef", |a| {
            a.addpd(13, 2, 7)
        }),
        ("vfmadd231sd xmm0, xmm9, xmm8", "c4c2b1b9c0", |a| {
            a.fmadd_sd(0, 9, 8)
        }),
        ("vfmsub231pd xmm0, xmm2, xmm3", "c4e2e9bac3", |a| {
            a.fmsub_pd(0, 2, 3)
        }),
        ("vcvtsd2ss xmm0, xmm9, xmm8", "c4c1335ac0", |a| {
            a.cvtsd2ss(0, 9, 8)
        }),
        ("vcvttsd2si eax, xmm0", "c5fb2cc0", |a| a.cvttsd2si(0, 0)),
        ("vmovddup xmm9, xmm0", "c57b12c8", |a| a.movddup(9, 0)),
        ("vmovsd xmm9, xmm9, xmm0", "c53310c8", |a| {
            a.first_and_second(9, 0, 9)
        }),
        ("vshufpd xmm9, xmm2, xmm3, 2", "c569c6cb02", |a| {
            a.shufpd(9, 2, 3, 2)
        }),
        ("vcmple_oqpd xmm1, xmm1, xmm8", "c4c171c2c812", |a| {
            a.compare_pd(1, 1, 8, NOT_ABOVE)
        }),
        ("vblendvpd xmm8, xmm2, xmm3, xmm9", "c463694bc390", |a| {
            a.choose_pd(8, 2, 3, 9)
        }),
        ("vpinsrq xmm9, xmm9, rax, 0", "c463b122c800", |a| {
            a.insert_first(9, 0)
        }),
        ("vmovq rax, xmm9", "c461f97ec8", |a| a.double_of(0, 9)),
        ("vmovd xmm0, eax", "c5f96ec0", |a| a.movd(0, 0)),
        ("vucomisd xmm9, xmm8", "c441792ec8", |a| a.ucomisd(9, 8)),
        ("vpmovsxwd xmm0, xmm0", "c4e27923c0", |a| a.pmovsxwd(0, 0)),
        ("vpackusdw xmm0, xmm0, xmm0", "c4e2792bc0", |a| {
            a.packusdw(0, 0, 0)
        }),
    ];
    for (text, wanted, write) in rows {
        let mut asm = Asm::default();
        write(&mut asm);
        assert_eq!(hex(&asm), *wanted, "{text}");
    }
}

fn hex(asm: &Asm) -> String {
    asm.code.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Distances count from the end of the instruction, wherever the code lies.
#[test]
fn places_in_the_code_are_found() {
    let mut asm = Asm::new(0x100);
    asm.jump(0x100);
    asm.load_double(1, Code(0x200));
    let hole = asm.jump_if(Cond::Greater);
    asm.fill(hole, 0x100);
    assert_eq!(
        hex(&asm),
        "e9fbffffff".to_owned() + "c5fb100df3000000" + "0f8fedffffff"
    );
}
