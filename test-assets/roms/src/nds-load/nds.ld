/* Both programs: code that runs in fast memory is copied there by the start-up code. */
ENTRY(_start)
SECTIONS
{
    . = ORIGIN_ADDRESS;
    .text : { KEEP(*(.start)) *(.text .text.*) *(.rodata .rodata.*) . = ALIGN(4); }
    .data : { *(.data .data.*) . = ALIGN(4); }
    __fast_load = .;
    .fast FAST_ADDRESS : AT(__fast_load) {
        __fast_start = .;
        *(.fast .fast.*)
        . = ALIGN(4);
        __fast_end = .;
    }
    .bss (ALIGN(__fast_load + SIZEOF(.fast), 32)) (NOLOAD) : {
        __bss_start = .;
        *(.bss .bss.* COMMON)
        . = ALIGN(4);
        __bss_end = .;
    }
    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.attributes) *(.comment) *(.note*) }
}
