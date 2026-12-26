/* What games do besides drawing: figures that watch each other, scripts, finding ways,
 * unpacking, lists. Thumb code in cached main memory with its data next to it. */
#include "work.h"

#define ACTORS 40
#define SIDE 32

struct actor {
    s32 x, y, z;
    s32 dx, dy, dz;
    u16 angle, health;
    u8 kind, state, timer, target;
    struct actor *next;
    s32 best;
    u8 rest[80];
};

static struct actor actors[ACTORS];
static u8 script[512];
static s32 variables[16];
static u8 map[SIDE * SIDE], distance[SIDE * SIDE];
static u16 queue[SIDE * SIDE];
static u8 packed[1024], unpacked[4096];
static u32 packed_size;
static u32 seed = 1234;
volatile u32 work_result;

static u32 random(void)
{
    seed = seed * 1664525 + 1013904223;
    return seed >> 16;
}

/* Thumb code has no long multiplication. */
__attribute__((target("arm"), noinline)) static s32 slow_down(s32 speed)
{
    return (s64)speed * 3900 >> 12;
}

/* Every second time the other half. */
static void move_actors(u32 second)
{
    for (u32 i = second ? ACTORS / 2 : 0; i < ACTORS; i += 2) {
        struct actor *actor = &actors[i];
        actor->best = 0x7FFFFFFF;
        for (u32 k = 0; k < ACTORS; k++) {
            const struct actor *other = &actors[k];
            if (k == i || other->kind == actor->kind) {
                continue;
            }
            s32 dx = (other->x - actor->x) >> 6, dz = (other->z - actor->z) >> 6;
            s32 far = dx * dx + dz * dz;
            if (far < actor->best) {
                actor->best = far;
                actor->target = k;
            }
        }
        const struct actor *target = &actors[actor->target];
        switch (actor->state) {
        case 0:
            actor->dx += target->x > actor->x ? 16 : -16;
            actor->dz += target->z > actor->z ? 16 : -16;
            if (actor->best < 4000) {
                actor->state = 1;
            }
            break;
        case 1:
            actor->health -= 1;
            actor->state = actor->timer++ & 16 ? 2 : 1;
            break;
        default:
            actor->dx = -actor->dx;
            actor->dz = -actor->dz;
            actor->state = 0;
            break;
        }
        actor->x += slow_down(actor->dx);
        actor->z += slow_down(actor->dz);
        if (actor->x > 0x40000 || actor->x < -0x40000) {
            actor->dx = -actor->dx >> 1;
        }
        if (actor->z > 0x40000 || actor->z < -0x40000) {
            actor->dz = -actor->dz >> 1;
        }
    }
}

static void run_script(u32 steps)
{
    u32 at = 0;
    while (steps--) {
        u8 command = script[at & 511], value = script[(at + 1) & 511];
        s32 *a = &variables[value & 15], *b = &variables[value >> 4];
        at += 2;
        switch (command & 15) {
        case 0: *a += *b; break;
        case 1: *a -= *b; break;
        case 2: *a = *b; break;
        case 3: *a ^= *b; break;
        case 4: *a = value; break;
        case 5: if (*a > *b) at += command >> 4; break;
        case 6: if (*a == *b) at += command >> 3; break;
        case 7: *a = *a >> 1; break;
        case 8: *a = actors[value % ACTORS].x; break;
        case 9: *a = actors[value % ACTORS].health; break;
        case 10: *a *= 3; break;
        case 11: *a &= 0xFFFF; break;
        case 12: at -= command >> 5; break;
        case 13: *a |= command; break;
        case 14: *a = -*a; break;
        default: (*a)++; break;
        }
    }
}

static void find_way(u32 start)
{
    for (u32 i = 0; i < SIDE * SIDE; i++) {
        distance[i] = 255;
    }
    static const s8 ways[4] = {1, -1, SIDE, -SIDE};
    u32 first = 0, last = 0;
    queue[last++] = start;
    distance[start] = 0;
    while (first != last) {
        u32 at = queue[first++];
        for (u32 i = 0; i < 4; i++) {
            u32 next = (at + ways[i]) & (SIDE * SIDE - 1);
            if (map[next] == 0 && distance[next] == 255) {
                distance[next] = distance[at] + 1;
                queue[last++] = next;
            }
        }
    }
}

/* Flags, single bytes, and pairs of length and distance, as BIOS function 0x11 knows them. */
static void unpack(void)
{
    const u8 *from = packed, *end = packed + packed_size;
    u8 *to = unpacked;
    while (from < end && to < unpacked + 4000) {
        u32 flags = *from++;
        for (u32 i = 0; i < 8; i++, flags <<= 1) {
            if (flags & 0x80) {
                u32 count = (from[0] >> 4) + 3;
                u32 back = ((from[0] & 15) << 8 | from[1]) + 1;
                from += 2;
                while (count--) {
                    *to = to[-(s32)back];
                    to++;
                }
            } else {
                *to++ = *from++;
            }
        }
    }
}

static u32 sort_actors(void)
{
    struct actor *sorted = 0;
    for (u32 i = 0; i < ACTORS; i++) {
        struct actor **place = &sorted;
        while (*place && (*place)->best < actors[i].best) {
            place = &(*place)->next;
        }
        actors[i].next = *place;
        *place = &actors[i];
    }
    u32 sum = 0;
    for (struct actor *actor = sorted; actor; actor = actor->next) {
        sum = sum * 31 + actor->health;
    }
    return sum;
}

void work_begin(void)
{
    for (u32 i = 0; i < ACTORS; i++) {
        actors[i].x = (s32)(random() << 2) - 0x20000;
        actors[i].z = (s32)(random() << 2) - 0x20000;
        actors[i].kind = i & 3;
        actors[i].health = 1000;
    }
    for (u32 i = 0; i < sizeof script; i++) {
        script[i] = random();
    }
    for (u32 i = 0; i < SIDE * SIDE; i++) {
        map[i] = (random() & 7) < 2;
    }
    u32 made = 0;
    while (packed_size < sizeof packed - 20) {
        u32 flags = made < 16 ? 0 : random() & 255;
        packed[packed_size++] = flags;
        for (u32 i = 0; i < 8; i++, flags <<= 1) {
            if (flags & 0x80) {
                u32 count = random() & 15;
                packed[packed_size++] = count << 4;
                packed[packed_size++] = random() & 15;
                made += count + 3;
            } else {
                packed[packed_size++] = random();
                made++;
            }
        }
    }
}

void work(u32 step)
{
    switch (step & 3) {
    case 0:
        move_actors(step & 4);
        break;
    case 1:
        run_script(400);
        work_result += sort_actors();
        break;
    case 2:
        find_way(step * 37 & (SIDE * SIDE - 1));
        break;
    default:
        unpack();
        break;
    }
}

/* The compiler may ask for these. */
void *memset(void *to, int value, unsigned long size)
{
    volatile u8 *at = to;
    while (size--) {
        *at++ = value;
    }
    return to;
}

void __aeabi_memclr4(void *to, unsigned long size)
{
    memset(to, 0, size);
}

void *memcpy(void *to, const void *from, unsigned long size)
{
    volatile u8 *at = to;
    const u8 *source = from;
    while (size--) {
        *at++ = *source++;
    }
    return to;
}
