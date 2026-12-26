; What a game does besides drawing: many small things that move, look at each other, and are
; handled by functions behind pointers. r10: level.

think:
    sts.l pr,@-r15
    mov.l r8,@-r15
    mov.l r9,@-r15
    mov.l r11,@-r15
    mov.l r12,@-r15
    mov.l r13,@-r15
    mov.l r14,@-r15
    mov.l @(16,r10),r11             ; things to handle, more than there are
    mov.l =things,r12
    mov.l =kinds,r13
    mov #0,r14                      ; what was found out
next_thing:
    mov.l @(24,r12),r0              ; kind
    shll2 r0
    mov.l @(r0,r13),r1
    jsr @r1
    mov r12,r4
    add r0,r14
    ; the next one is behind a pointer
    mov.l @(28,r12),r12
    dt r11
    bf next_thing
    mov.l =think_result,r0
    mov.l r14,@r0
    mov.l @r15+,r14
    mov.l @r15+,r13
    mov.l @r15+,r12
    mov.l @r15+,r11
    mov.l @r15+,r9
    mov.l @r15+,r8
    lds.l @r15+,pr
    rts
    nop
    .pool

; It flies: place and speed, and the walls it bounces off. r4: the thing.
kind_flies:
    mov r4,r1
    add #12,r1
    mov r4,r2
    mov.l =wall,r3
    fmov.s @r3,fr4
    mov #3,r5
fly_axis:
    fmov.s @r2,fr0
    fmov.s @r1,fr1
    fadd fr1,fr0
    fcmp/gt fr4,fr0
    bf fly_not_over
    fneg fr1
    bra fly_store
    fmov fr4,fr0
fly_not_over:
    fldi0 fr2
    fcmp/gt fr0,fr2
    bf fly_store
    fneg fr1
    fldi0 fr0
fly_store:
    fmov.s fr0,@r2
    fmov.s fr1,@r1
    add #4,r1
    dt r5
    bf/s fly_axis
    add #4,r2
    rts
    mov #1,r0

; It looks around: the distance to the next eight, and which of them is the nearest.
kind_looks:
    sts.l pr,@-r15
    mov.l r8,@-r15
    mov.l r9,@-r15
    mov.l @(28,r4),r8
    mov #8,r9
    mov.l =far_away,r3
    fmov.s @r3,fr8
    mov #0,r7
look_at:
    bsr distance
    mov r8,r5
    fcmp/gt fr0,fr8
    bf look_next
    fmov fr0,fr8
    mov r8,r7
look_next:
    mov.l @(28,r8),r8
    dt r9
    bf look_at
    mov.l r7,@(20,r4)
    mov r7,r0
    mov.l @r15+,r9
    mov.l @r15+,r8
    lds.l @r15+,pr
    rts
    and #15,r0

; r4, r5: two things. fr0: the square of their distance.
distance:
    mov r4,r1
    mov r5,r2
    fmov.s @r1+,fr1
    fmov.s @r2+,fr2
    fsub fr2,fr1
    fmov.s @r1+,fr3
    fmov.s @r2+,fr2
    fsub fr2,fr3
    fmov.s @r1+,fr5
    fmov.s @r2+,fr2
    fsub fr2,fr5
    fmul fr1,fr1
    fmov fr3,fr0
    fmac fr0,fr3,fr1
    fmov fr5,fr0
    fmac fr0,fr5,fr1
    rts
    fmov fr1,fr0

; It counts: bits and bytes of a word, with a table.
kind_counts:
    mov.l @(16,r4),r1
    mov.l =bit_table,r2
    mov #0,r3
    mov #4,r5
count_byte:
    extu.b r1,r0
    mov.b @(r0,r2),r0
    shlr8 r1
    extu.b r0,r0
    dt r5
    bf/s count_byte
    add r0,r3
    mov.l @(16,r4),r1
    mov r3,r0
    tst #1,r0
    bt count_even
    mov r1,r2
    shll2 r2
    add r2,r1
count_even:
    add #7,r1
    rotr r1
    mov.l r1,@(16,r4)
    rts
    mov r3,r0

; It copies: 64 bytes from one place to another, with a sum.
kind_copies:
    mov.l @(16,r4),r0
    mov.l =0x7FC0,r1
    and r1,r0
    mov.l =scratch,r1
    add r0,r1
    mov.l =scratch+0x8000,r2
    add r0,r2
    mov #8,r5
    mov #0,r0
copy_two:
    mov.l @r1+,r3
    mov.l @r1+,r6
    add r3,r0
    mov.l r3,@r2
    xor r6,r0
    mov.l r6,@(4,r2)
    dt r5
    bf/s copy_two
    add #8,r2
    mov.l @(16,r4),r1
    mov.l =0x1234567,r2
    add r2,r1
    mov.l r1,@(16,r4)
    rts
    and #15,r0
    .pool
