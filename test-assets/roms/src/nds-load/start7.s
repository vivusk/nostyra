@ Start of the ARM7.
    .syntax unified
    .arch armv4t
    .arm
    .section .start, "ax"
    .global _start
_start:
    mov r0, #0x04000000
    str r0, [r0, #0x208]
    msr cpsr_c, #0xD3
    ldr sp, =0x0380FFC0
    msr cpsr_c, #0xD2
    ldr sp, =0x0380FF80
    msr cpsr_c, #0xDF
    ldr sp, =0x0380FD00
    ldr r1, =__bss_start
    ldr r2, =__bss_end
    mov r3, #0
1:  cmp r1, r2
    strlo r3, [r1], #4
    blo 1b
    msr cpsr_c, #0x1F
    ldr r0, =main
    bx r0
    .ltorg

    .global halt
    .thumb
    .thumb_func
halt:
    swi #6
    bx lr
