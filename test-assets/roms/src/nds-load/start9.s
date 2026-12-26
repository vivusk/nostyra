@ Start of the ARM9: protection regions, caches, tightly coupled memory, stacks.
    .syntax unified
    .arch armv5te
    .arm
    .section .start, "ax"
    .global _start
_start:
    mov r0, #0x04000000
    str r0, [r0, #0x208]
    ldr r0, =0x00002078
    mcr p15, 0, r0, c1, c0, 0       @ all off
    mov r0, #0
    mcr p15, 0, r0, c7, c5, 0       @ empty both caches
    mcr p15, 0, r0, c7, c6, 0
    mcr p15, 0, r0, c7, c10, 4
    ldr r0, =0x027E000A             @ data memory: 16 KiB
    mcr p15, 0, r0, c9, c1, 0
    mov r0, #0x20                   @ code memory: repeats over 32 MiB
    mcr p15, 0, r0, c9, c1, 1
    ldr r0, =0x0000003F             @ everything
    mcr p15, 0, r0, c6, c0, 0
    ldr r0, =0x0200002B             @ main memory: 4 MiB, cached
    mcr p15, 0, r0, c6, c1, 0
    ldr r0, =0x023FF017             @ its last 4 KiB: not cached
    mcr p15, 0, r0, c6, c2, 0
    mov r0, #0
    mcr p15, 0, r0, c6, c3, 0
    mcr p15, 0, r0, c6, c4, 0
    mcr p15, 0, r0, c6, c5, 0
    mcr p15, 0, r0, c6, c6, 0
    mcr p15, 0, r0, c6, c7, 0
    mov r0, #2
    mcr p15, 0, r0, c2, c0, 0
    mcr p15, 0, r0, c2, c0, 1
    mcr p15, 0, r0, c3, c0, 0
    ldr r0, =0x33333333
    mcr p15, 0, r0, c5, c0, 2
    mcr p15, 0, r0, c5, c0, 3
    ldr r0, =0x0005707D
    mcr p15, 0, r0, c1, c0, 0

    msr cpsr_c, #0xD3
    ldr sp, =0x027E3FC0
    msr cpsr_c, #0xD2
    ldr sp, =0x027E3F80
    msr cpsr_c, #0xDF
    ldr sp, =0x027E3E00

    ldr r0, =__fast_load
    ldr r1, =__fast_start
    ldr r2, =__fast_end
1:  cmp r1, r2
    ldrlo r3, [r0], #4
    strlo r3, [r1], #4
    blo 1b
    ldr r1, =__bss_start
    ldr r2, =__bss_end
    mov r3, #0
2:  cmp r1, r2
    strlo r3, [r1], #4
    blo 2b
    msr cpsr_c, #0x1F
    ldr r0, =main
    bx r0
    .ltorg

    .global wait_for_interrupt
    .thumb
    .thumb_func
wait_for_interrupt:
    swi #4
    bx lr

@ Writes the data cache back so that a DMA sees it.
    .arm
    .global flush_data
    .type flush_data, %function
flush_data:
    add r1, r1, r0
    bic r0, r0, #31
1:  mcr p15, 0, r0, c7, c14, 1
    add r0, r0, #32
    cmp r0, r1
    blo 1b
    mov r0, #0
    mcr p15, 0, r0, c7, c10, 4
    bx lr
