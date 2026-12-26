/* Builds lists of packed geometry commands in memory. */
#pragma once
#include "hardware.h"

enum {
    NOP = 0,
    MTX_MODE = 0x10,
    MTX_LOAD_4x4 = 0x16,
    MTX_LOAD_4x3 = 0x17,
    COLOR = 0x20,
    NORMAL = 0x21,
    TEXCOORD = 0x22,
    VTX_16 = 0x23,
    VTX_10 = 0x24,
    POLYGON_ATTR = 0x29,
    TEXIMAGE_PARAM = 0x2A,
    PLTT_BASE = 0x2B,
    DIF_AMB = 0x30,
    SPE_EMI = 0x31,
    LIGHT_VECTOR = 0x32,
    LIGHT_COLOR = 0x33,
    BEGIN_VTXS = 0x40,
    SWAP_BUFFERS = 0x50,
    VIEWPORT = 0x60,
};

enum { TRIANGLES, QUADS, TRIANGLE_STRIP, QUAD_STRIP };

struct list {
    u32 *first;
    u32 *next;
    /* The word with four commands that is being filled. */
    u32 *commands;
    u32 used;
};

static inline void list_begin(struct list *list, u32 *memory)
{
    list->first = list->next = memory;
    list->used = 4;
}

static inline void add_command(struct list *list, u32 command)
{
    if (list->used == 4) {
        list->commands = list->next++;
        *list->commands = 0;
        list->used = 0;
    }
    *list->commands |= command << (8 * list->used++);
}

static inline void add_value(struct list *list, u32 value)
{
    *list->next++ = value;
}

static inline void add(struct list *list, u32 command, u32 value)
{
    add_command(list, command);
    add_value(list, value);
}

/* Something else than add_command goes on after this. */
static inline void list_align(struct list *list)
{
    list->used = 4;
}

static inline u32 pair(s32 low, s32 high)
{
    return (u16)low | (u32)high << 16;
}

static inline u32 triple(s32 x, s32 y, s32 z)
{
    return (x & 1023) | (y & 1023) << 10 | (z & 1023) << 20;
}

static inline u32 rgb(u32 r, u32 g, u32 b)
{
    return r | g << 5 | b << 10;
}
