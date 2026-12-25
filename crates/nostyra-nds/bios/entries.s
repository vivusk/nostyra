@ The beginning of callbacks.bin: src/bios.rs jumps to these places.
    .arm
    .section .text.entries, "ax"
    b unpack_lz
    b unpack_runs
    b unpack_huffman
    @ The functions return to here: back to the game, and its link register as it was.
    ldmfd sp!, {r12, lr}
    bx r12
