/* What the program is told and what it says. */
#pragma once

#define PAGES 1    /* Writes pages as flash does by itself. */
#define ERASES 2   /* Erases sectors of flash first. */
#define INFRARED 4 /* Shares its bus with an infrared port. */

struct chip {
    u8 name[4];
    u32 size;
    /* Bytes of an address. */
    u8 width;
    u8 unused;
    /* Bytes per write. */
    u16 page;
    u32 kind;
};

#define GO 0x4F47u

struct result {
    u32 go;
    /* 1: looked at the old save, 2: wrote a new one, 3: read it again. */
    u32 stage;
    /* Number of the old save, or 0. */
    u32 found;
    /* Bytes that were not as they should be. */
    u32 errors;
    u32 written;
};
#define RESULT ((volatile struct result *)0x023FF000)
