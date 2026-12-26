; A program as heavy as a 3D game, to measure emulators with. See the builder for the
; numbers. Lists for one picture are made while the one before is drawn, as games do.

start:
    mov.l =0x8CFFF000,r15
    mov.l =0x00040001,r0
    lds r0,fpscr
    mov.l =interrupt-0x600,r0
    ldc r0,vbr
    ; registers of the machine: pairs of address and value
    mov.l =settings,r4
setup:
    mov.l @r4+,r0
    tst r0,r0
    bt setup_done
    mov.l @r4+,r1
    bra setup
    mov.l r1,@r0
setup_done:
    ; what has to be in video memory: address, size in words, data
    mov.l =uploads,r4
upload:
    mov.l @r4+,r5
    tst r5,r5
    bt upload_done
    mov.l @r4+,r6
    mov.l @r4+,r7
upload_word:
    mov.l @r7+,r0
    mov.l r0,@r5
    dt r6
    bf/s upload_word
    add #4,r5
    bra upload
    nop
upload_done:
    mov.l =0x40000000,r0            ; interrupts from now on
    ldc r0,sr
    mov #0,r8                       ; r8: number of the picture
    bra picture
    nop
    .pool

; r8: picture, r9: buffers in use, r10: level (rows of 64 bytes)
picture:
    mov.l =frame_word,r0
    mov.l r8,@r0
    ; the level changes with the time, not with the pictures: some levels miss a few
    mov.l =flags,r1
    mov.l @(8,r1),r0
    mov.l =LEVEL_SHIFT,r1
    shld r1,r0
    and #3,r0
    mov.l =levels,r10
    shll2 r0
    shll2 r0
    shll2 r0
    add r0,r10
    mov.l =buffers,r9
    mov r8,r0
    and #1,r0
    shll2 r0
    shll2 r0
    shll2 r0
    add r0,r9
    ; tell the chip where the new lists go
    mov.l =0xA05F8124,r1
    mov.l @(0,r9),r0
    mov.l r0,@r1                    ; list base
    mov.l @(4,r9),r0
    mov.l r0,@(4,r1)                ; data base
    mov.l @(8,r9),r0
    mov.l r0,@(8,r1)                ; list limit
    mov.l @(12,r9),r0
    mov.l r0,@(12,r1)               ; data limit
    mov.l =0x000E0013,r0
    mov.l r0,@(0x18,r1)             ; tiles
    mov.l =0x00010202,r0
    mov.l r0,@(0x1C,r1)             ; sizes of the lists
    mov.l =0xA05F8164,r2
    mov.l @(16,r9),r0
    mov.l r0,@r2                    ; behind the first blocks
    mov.l =0x80000000,r0
    mov.l r0,@(0x20,r1)             ; start
    mov.l @(0x20,r1),r0
    mov.l =think,r0
    jsr @r0
    nop
    mov.l =draw_objects,r0
    jsr @r0
    nop
    mov.l =draw_sprites,r0
    jsr @r0
    mov.l @(8,r10),r4
    mov.l =draw_sprites,r0
    jsr @r0
    mov.l @(12,r10),r4
    ; wait for the picture before, and for the beam
    mov.l =flags,r4
    mov #4,r1                       ; drawn
wait_drawn:
    mov.l @r4,r0
    tst r1,r0
    bt wait_drawn
    mov.l =0x00200280,r1            ; all lists have arrived
wait_lists:
    mov.l @r4,r0
    and r1,r0
    cmp/eq r1,r0
    bf wait_lists
wait_beam:
    mov.l @(4,r4),r0
    tst r0,r0
    bt wait_beam
    mov #0,r0
    mov.l r0,@r4
    mov.l r0,@(4,r4)
    ; show the last picture, draw the new one
    mov.l =0xA05F8000,r1
    mov.l @(20,r9),r0
    mov.l r0,@(0x20,r1)             ; polygons
    mov.l @(24,r9),r0
    mov.l r0,@(0x2C,r1)             ; tiles
    mov.l =0xA05F8050,r2
    mov.l @(28,r9),r0
    mov.l r0,@r2                    ; seen
    mov.l @(32,r9),r0
    mov.l r0,@(0x10,r2)             ; drawn
    mov.l =0xA05F8088,r2
    mov.l =0x37800000,r0
    mov.l r0,@r2                    ; depth of the background
    mov.l =0x01170000,r0
    mov.l r0,@(4,r2)                ; and its polygon
    mov.l r0,@(0x14,r1)             ; start
    bra picture
    add #1,r8
    .pool

; Keeps which interrupts came, and counts how often the beam was at the end: since the
; last picture, and in all.
    .align 4
interrupt:
    mov.l =0xA05F6900,r0
    mov.l @r0,r1
    mov.l r1,@r0
    mov.l =flags,r2
    mov.l @r2,r3
    or r1,r3
    mov.l r3,@r2
    mov r1,r0
    tst #8,r0
    bt interrupt_done
    mov.l @(4,r2),r3
    add #1,r3
    mov.l r3,@(4,r2)
    mov.l @(8,r2),r3
    add #1,r3
    mov.l r3,@(8,r2)
interrupt_done:
    rte
    nop
    .pool
