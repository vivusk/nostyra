; Objects: a matrix for each, then every corner through it, with light, a texture, and the
; store queues to the chip.

; r10: level: number of objects, their table
draw_objects:
    sts.l pr,@-r15
    mov.l r8,@-r15
    mov.l r9,@-r15
    mov.l r10,@-r15
    mov.l r11,@-r15
    mov.l r12,@-r15
    mov.l r13,@-r15
    mov.l r14,@-r15
    mov r8,r14                      ; time
    mov.l @(0,r10),r11              ; objects left
    mov.l @(4,r10),r12              ; the next one
    mov.l =0xE0000000,r6            ; store queues
next_object:
    ; angles: start + time * speed
    mov.l @(0,r12),r0
    mov.l @(4,r12),r1
    mul.l r14,r1
    sts macl,r1
    add r1,r0
    lds r0,fpul
    fsca fpul,dr0                   ; fr0 sine, fr1 cosine of a
    mov.l @(8,r12),r0
    mov.l @(12,r12),r1
    mul.l r14,r1
    sts macl,r1
    add r1,r0
    lds r0,fpul
    fsca fpul,dr2                   ; fr2 sine, fr3 cosine of b
    mov.l =matrix,r0
    add #64,r0
    ; the last column is the place
    fldi1 fr15
    fmov.s fr15,@-r0
    mov r12,r1
    add #28,r1
    fmov.s @r1,fr14
    fmov.s fr14,@-r0
    add #-4,r1
    fmov.s @r1,fr13
    fmov.s fr13,@-r0
    add #-4,r1
    fmov.s @r1,fr12
    fmov.s fr12,@-r0
    ; third: sa*cb, -sb, ca*cb, 0
    fldi0 fr11
    fmov.s fr11,@-r0
    fmov fr1,fr10
    fmul fr3,fr10
    fmov.s fr10,@-r0
    fmov fr2,fr9
    fneg fr9
    fmov.s fr9,@-r0
    fmov fr0,fr8
    fmul fr3,fr8
    fmov.s fr8,@-r0
    ; second: sa*sb, cb, ca*sb, 0
    fmov.s fr11,@-r0
    fmov fr1,fr6
    fmul fr2,fr6
    fmov.s fr6,@-r0
    fmov.s fr3,@-r0
    fmov fr0,fr4
    fmul fr2,fr4
    fmov.s fr4,@-r0
    ; first: ca, 0, -sa, 0
    fmov.s fr11,@-r0
    fneg fr0
    fmov.s fr0,@-r0
    fmov.s fr11,@-r0
    fmov.s fr1,@-r0
    ; the light as the object sees it: one product per column
    mov.l =light,r1
    fmov.s @r1+,fr8
    fmov.s @r1+,fr9
    fmov.s @r1+,fr10
    fldi0 fr11
    mov.l =matrix,r0
    bsr load_vector
    nop
    fipr fv8,fv0
    fmov fr3,fr12
    bsr load_vector
    nop
    fipr fv8,fv0
    fmov fr3,fr13
    bsr load_vector
    nop
    fipr fv8,fv0
    fmov fr3,fr14
    mov.l =light_here,r1
    add #12,r1
    fmov.s fr14,@-r1
    fmov.s fr13,@-r1
    fmov.s fr12,@-r1
    ; the screen's matrix times this one
    mov.l =projection,r1
    bsr load_matrix
    nop
    frchg
    mov.l =matrix,r1
    bsr load_matrix
    nop
    ftrv xmtrx,fv0
    ftrv xmtrx,fv4
    ftrv xmtrx,fv8
    ftrv xmtrx,fv12
    frchg
    ; the head of its polygons
    mov.l @(32,r12),r1
    mov r6,r2
    mov #8,r3
copy_head:
    mov.l @r1+,r0
    mov.l r0,@r2
    dt r3
    bf/s copy_head
    add #4,r2
    pref @r6
    add #32,r6
    mov.l =light_here,r1
    fmov.s @r1+,fr8
    fmov.s @r1+,fr9
    fmov.s @r1+,fr10
    fldi0 fr11
    mov.l =light_scale,r1
    fmov.s @r1+,fr13
    fmov.s @r1+,fr14
    ; its strips
    mov.l @(36,r12),r4              ; corners
    mov.l @(40,r12),r13             ; strips
    mov.l =colors,r7
    mov.l =0xE0000000,r8            ; a corner
    mov.l =0xF0000000,r9            ; the last one
    bra next_strip
    nop
    .pool

next_strip:
    mov.l @r4+,r5
    add #28,r4                      ; the count has a row of its own
next_corner:
    fmov.s @r4+,fr0
    fmov.s @r4+,fr1
    fmov.s @r4+,fr2
    fldi1 fr3
    fmov.s @r4+,fr4
    fmov.s @r4+,fr5
    fmov.s @r4+,fr6
    fldi0 fr7
    ftrv xmtrx,fv0
    fipr fv8,fv4
    fldi1 fr12
    fdiv fr3,fr12
    fmul fr13,fr7
    fadd fr14,fr7
    ftrc fr7,fpul
    mov.l @r4+,r1                   ; place in the texture
    mov.l @r4+,r2
    fmul fr12,fr0
    fmul fr12,fr1
    sts fpul,r0
    shll2 r0
    mov.l @(r0,r7),r3
    add #28,r6
    mov.l r3,@r6
    mov.l r3,@-r6
    mov.l r2,@-r6
    mov.l r1,@-r6
    fmov.s fr12,@-r6
    fmov.s fr1,@-r6
    fmov.s fr0,@-r6
    dt r5
    bf/s corner_goes
    mov r8,r3
    mov r9,r3
corner_goes:
    mov.l r3,@-r6
    pref @r6
    tst r5,r5
    bf/s next_corner
    add #32,r6
    dt r13
    bf next_strip
    dt r11
    bt objects_done
    mov.l =next_object,r0
    jmp @r0
    add #48,r12
objects_done:
    bsr end_list
    nop
    mov.l @r15+,r14
    mov.l @r15+,r13
    mov.l @r15+,r12
    mov.l @r15+,r11
    mov.l @r15+,r10
    mov.l @r15+,r9
    mov.l @r15+,r8
    lds.l @r15+,pr
    rts
    nop
    .pool

; r0: four numbers for fv0
load_vector:
    fmov.s @r0+,fr0
    fmov.s @r0+,fr1
    fmov.s @r0+,fr2
    rts
    fmov.s @r0+,fr3

; r1: sixteen numbers
load_matrix:
    fmov.s @r1+,fr0
    fmov.s @r1+,fr1
    fmov.s @r1+,fr2
    fmov.s @r1+,fr3
    fmov.s @r1+,fr4
    fmov.s @r1+,fr5
    fmov.s @r1+,fr6
    fmov.s @r1+,fr7
    fmov.s @r1+,fr8
    fmov.s @r1+,fr9
    fmov.s @r1+,fr10
    fmov.s @r1+,fr11
    fmov.s @r1+,fr12
    fmov.s @r1+,fr13
    fmov.s @r1+,fr14
    rts
    fmov.s @r1+,fr15

; r6: store queue
end_list:
    mov #0,r0
    mov #8,r3
    mov r6,r2
end_list_word:
    mov.l r0,@r2
    dt r3
    bf/s end_list_word
    add #4,r2
    pref @r6
    rts
    add #32,r6

; Flat pictures that float over the screen: a head, their number, then for each of them
; place, size, depth and speed. r4: the table.
draw_sprites:
    sts.l pr,@-r15
    mov.l r8,@-r15
    mov.l r9,@-r15
    mov.l r10,@-r15
    mov.l r11,@-r15
    mov.l =frame_word,r0
    mov.l @r0,r11
    mov.l =0xE0000000,r6
    mov r6,r2
    mov #8,r3
sprite_head:
    mov.l @r4+,r0
    mov.l r0,@r2
    dt r3
    bf/s sprite_head
    add #4,r2
    pref @r6
    add #32,r6
    mov.l @r4+,r5
    mov.l =0xE0000000,r8
    mov.l =0xF0000000,r9
    mov.l =0x3F800000,r10
next_sprite:
    ; the place wanders 512 dots to the right and jumps back
    mov.l @r4+,r0
    mov.l @r4+,r1
    mul.l r11,r1
    sts macl,r1
    add r1,r0
    mov.l =0x1FFFF,r1
    and r1,r0
    lds r0,fpul
    float fpul,fr0
    mov.l =sprite_scale,r1
    fmov.s @r1,fr1
    fmul fr1,fr0                    ; left
    fmov.s @r4+,fr1                 ; top
    fmov.s @r4+,fr2                 ; size
    fmov.s @r4+,fr4                 ; depth
    mov.l @r4+,r7                   ; colour
    fmov fr0,fr5
    fadd fr2,fr5                    ; right
    fmov fr1,fr6
    fadd fr2,fr6                    ; bottom
    mov #0,r1
    mov #0,r2
    bsr sprite_corner
    mov r8,r3
    fmov fr0,fr3
    fmov fr5,fr0
    mov r10,r1
    bsr sprite_corner
    mov r8,r3
    fmov fr3,fr0
    fmov fr6,fr1
    mov #0,r1
    mov r10,r2
    bsr sprite_corner
    mov r8,r3
    fmov fr5,fr0
    mov r10,r1
    bsr sprite_corner
    mov r9,r3
    dt r5
    bf next_sprite
    bsr end_list
    nop
    mov.l @r15+,r11
    mov.l @r15+,r10
    mov.l @r15+,r9
    mov.l @r15+,r8
    lds.l @r15+,pr
    rts
    nop
    .pool

; fr0, fr1, fr4: place; r1, r2: in the texture; r7: colour; r3: control word
sprite_corner:
    add #28,r6
    mov #0,r0
    mov.l r0,@r6
    mov.l r7,@-r6
    mov.l r2,@-r6
    mov.l r1,@-r6
    fmov.s fr4,@-r6
    fmov.s fr1,@-r6
    fmov.s fr0,@-r6
    mov.l r3,@-r6
    pref @r6
    rts
    add #32,r6
