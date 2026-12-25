/* Registers that the load program uses. */
#pragma once

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef signed char s8;
typedef short s16;
typedef int s32;
typedef long long s64;

#define REG8(address) (*(volatile u8 *)(address))
#define REG16(address) (*(volatile u16 *)(address))
#define REG32(address) (*(volatile u32 *)(address))

#define DISPSTAT REG16(0x04000004)
#define VCOUNT REG16(0x04000006)
#define DMA_SOURCE(n) REG32(0x040000B0 + 12 * (n))
#define DMA_TARGET(n) REG32(0x040000B4 + 12 * (n))
#define DMA_CONTROL(n) REG32(0x040000B8 + 12 * (n))
#define TIMER_COUNT(n) REG16(0x04000100 + 4 * (n))
#define TIMER_CONTROL(n) REG16(0x04000102 + 4 * (n))
#define IPC_CONTROL REG16(0x04000184)
#define IPC_SEND REG32(0x04000188)
#define IPC_RECEIVE REG32(0x04100000)
#define IME REG32(0x04000208)
#define IE REG32(0x04000210)
#define IF REG32(0x04000214)

#define IRQ_VBLANK (1u << 0)
#define IRQ_TIMER0 (1u << 3)
#define IRQ_RECEIVED (1u << 18)

/* What both processors know of each other, in uncached main memory. */
struct shared {
    u32 frame;
    u32 scene;
    u32 messages;
    /* Pictures the screen has shown: more than `frame` if the program was too slow. */
    u32 shown;
    /* Of the last picture: rounds of work, polygons and vertices (from bit 16). */
    u32 works;
    u32 polygons;
    /* The line at which the engine had everything. */
    u32 sent;
};
#define SHARED ((volatile struct shared *)0x023FF000)
