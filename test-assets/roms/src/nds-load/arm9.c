/* The ARM9 of the load program: works like the main loop of a game at 60 pictures a second.
 * Each picture it moves figures of several parts, puts their matrices and prepared meshes
 * into one list of geometry commands, sends that with a DMA, and spends the rest of its time
 * on what games do besides (see work.c). Every 512 pictures the next scene begins:
 *
 *   0  a usual game: about 700 polygons, a third of the time asleep
 *   1  a heavy one: about 1700 polygons, much of the screen drawn three times, hardly asleep
 *   2  at the limits: about as many polygons as the hardware takes, translucent layers over all
 *
 * The picture depends on the number of the frame only, so that emulators can be compared.
 *
 * Built with EFFECTS it is another program: the scene changes every 256 pictures, there is
 * sound (see arm7.c), and some scenes use the rest of what the 3D hardware can do. The first
 * four show the same as the scenes 1 and 2 above, so that the price of each part can be told:
 *
 *   0  heavy with sound           1  the same with shadows, fog, coloured and smooth edges
 *   2  at the limits with sound   3  the same with all that
 *   4  a usual game with all that, and figures of wire
 *   5  the same in front of a picture in texture memory instead of a sky */
#include "commands.h"
#include "work.h"

#define FAST __attribute__((section(".fast"), target("arm")))
#define ONE 4096

void wait_for_interrupt(u32 discards, u32 flags);
void flush_data(const void *from, u32 size);

struct matrix {
    s32 m[12];
};

struct mesh {
    u32 *words;
    u32 count;
};

static u32 lists[2][48 * 1024] __attribute__((aligned(32)));
static u32 mesh_memory[24 * 1024] __attribute__((aligned(32)));
static u32 *mesh_next = mesh_memory;
static struct mesh spheres[3], box, terrain[2];
static s16 sines[1024];
static u16 upload[4096] __attribute__((aligned(32)));
static volatile u32 answers;

static u32 divide(u32 a, u32 b)
{
    REG16(0x04000280) = 0;
    REG32(0x04000290) = a;
    REG32(0x04000298) = b;
    while (REG16(0x04000280) & 0x8000) {
    }
    return REG32(0x040002A0);
}

/* For divisions that the compiler makes up. */
u32 __aeabi_uidiv(u32 a, u32 b)
{
    return divide(a, b);
}

static s32 sine(u32 angle)
{
    return sines[angle & 1023];
}

static s32 cosine(u32 angle)
{
    return sines[(angle + 256) & 1023];
}

static void make_sines(void)
{
    for (u32 i = 0; i < 512; i++) {
        u32 p = i * (512 - i);
        s32 value = divide(p << 10, (5 * 512 * 512 - 4 * p) >> 6);
        sines[i] = value;
        sines[i + 512] = -value;
    }
}

/* result = a, then b */
FAST static void multiply(struct matrix *result, const struct matrix *a, const struct matrix *b)
{
    for (u32 row = 0; row < 4; row++) {
        for (u32 column = 0; column < 3; column++) {
            s64 sum = (s64)a->m[3 * row] * b->m[column];
            sum += (s64)a->m[3 * row + 1] * b->m[3 + column];
            sum += (s64)a->m[3 * row + 2] * b->m[6 + column];
            result->m[3 * row + column] = (s32)(sum >> 12) + (row == 3 ? b->m[9 + column] : 0);
        }
    }
}

FAST static void copy_words(u32 *to, const u32 *from, u32 count)
{
    for (; count >= 8; count -= 8) {
        __asm__ volatile("ldmia %0!, {r2-r5, r8, r9, r12, lr}\n"
                         "stmia %1!, {r2-r5, r8, r9, r12, lr}"
                         : "+r"(from), "+r"(to)::"r2", "r3", "r4", "r5", "r8", "r9", "r12", "lr",
                           "memory");
    }
    while (count--) {
        *to++ = *from++;
    }
}

static void turn(struct matrix *result, u32 x, u32 y, s32 size)
{
    s32 sx = sine(x), cx = cosine(x), sy = sine(y), cy = cosine(y);
    s32 *m = result->m;
    m[0] = cy * size >> 12;
    m[1] = 0;
    m[2] = -sy * size >> 12;
    m[3] = (sx * sy >> 12) * size >> 12;
    m[4] = cx * size >> 12;
    m[5] = (sx * cy >> 12) * size >> 12;
    m[6] = (cx * sy >> 12) * size >> 12;
    m[7] = -sx * size >> 12;
    m[8] = (cx * cy >> 12) * size >> 12;
    m[9] = m[10] = m[11] = 0;
}

static struct list mesh_begin(void)
{
    struct list list;
    list_begin(&list, mesh_next);
    return list;
}

static struct mesh mesh_end(struct list *list)
{
    struct mesh mesh = {list->first, list->next - list->first};
    mesh_next = list->next;
    return mesh;
}

/* A ball of quad strips with normals and texture. */
static struct mesh make_sphere(u32 rings, u32 around)
{
    struct list list = mesh_begin();
    u32 ring_step = divide(512, rings), step = divide(1024, around);
    for (u32 ring = 0; ring < rings; ring++) {
        add(&list, BEGIN_VTXS, QUAD_STRIP);
        for (u32 i = 0; i <= around; i++) {
            for (u32 k = 0; k < 2; k++) {
                u32 up = (ring + k) * ring_step, side = i * step;
                s32 radius = sine(up);
                s32 x = radius * cosine(side) >> 15, z = -radius * sine(side) >> 15;
                s32 y = cosine(up) >> 3;
                s32 limit = 511;
                add(&list, TEXCOORD, pair(side * 2, up * 2));
                add(&list, NORMAL,
                    triple(x > limit ? limit : x, y > limit ? limit : y, z > limit ? limit : z));
                add(&list, VTX_10, triple(x >> 3, y >> 3, z >> 3));
            }
        }
    }
    return mesh_end(&list);
}

static struct mesh make_box(void)
{
    static const s8 sides[6][3][3] = {
        {{0, 0, 1}, {1, 0, 0}, {0, 1, 0}},  {{0, 0, -1}, {-1, 0, 0}, {0, 1, 0}},
        {{1, 0, 0}, {0, 0, -1}, {0, 1, 0}}, {{-1, 0, 0}, {0, 0, 1}, {0, 1, 0}},
        {{0, 1, 0}, {1, 0, 0}, {0, 0, -1}}, {{0, -1, 0}, {1, 0, 0}, {0, 0, 1}},
    };
    static const s8 corners[4][2] = {{-1, -1}, {1, -1}, {1, 1}, {-1, 1}};
    struct list list = mesh_begin();
    add(&list, BEGIN_VTXS, QUADS);
    for (u32 side = 0; side < 6; side++) {
        const s8 *n = sides[side][0], *u = sides[side][1], *v = sides[side][2];
        add(&list, NORMAL, triple(n[0] * 511, n[1] * 511, n[2] * 511));
        for (u32 i = 0; i < 4; i++) {
            s32 a = corners[i][0], b = corners[i][1];
            s32 at[3];
            for (u32 k = 0; k < 3; k++) {
                at[k] = (n[k] + u[k] * a + v[k] * b) * 40;
            }
            add(&list, TEXCOORD, pair((a + 1) * 512, (1 - b) * 512));
            add(&list, VTX_10, triple(at[0], at[1], at[2]));
        }
    }
    return mesh_end(&list);
}

static s32 height(u32 x, u32 z)
{
    return (sine(x * 70 + 40) >> 4) + (cosine(z * 90 + x * 20) >> 4) - 1200;
}

/* Hills from -7 to 7 with a colour at each corner. */
static struct mesh make_terrain(u32 across, u32 along)
{
    struct list list = mesh_begin();
    s32 dx = divide(14 * ONE, across), dz = divide(14 * ONE, along);
    for (u32 z = 0; z < along; z++) {
        add(&list, BEGIN_VTXS, QUAD_STRIP);
        for (u32 x = 0; x <= across; x++) {
            for (u32 k = 0; k < 2; k++) {
                s32 y = height(x, z + k);
                u32 light = 14 + ((y + 1800) >> 6);
                light = light > 31 ? 31 : light;
                add(&list, COLOR, rgb(light, light, light - 4));
                add(&list, TEXCOORD, pair(x * 640, (z + k) * 640));
                add_command(&list, VTX_16);
                add_value(&list, pair(-7 * ONE + (s32)x * dx, y));
                add_value(&list, (u16)(-7 * ONE + (s32)(z + k) * dz));
            }
        }
    }
    return mesh_end(&list);
}

enum texture { GROUND, SKIN, CLOTH, METAL, GLOW, SMOKE, SKY, BLOCKS };

static u32 images[8], palettes[8];

/* Paints textures of all formats with patterns. */
static void make_textures(void)
{
    REG8(0x04000240) = 0x80;
    REG8(0x04000241) = 0x80;
    REG8(0x04000242) = 0x80;
    REG8(0x04000244) = 0x80;
    u16 *a = (u16 *)0x06800000, *slot1 = (u16 *)0x06820000, *colors = (u16 *)0x06880000;

    /* Palettes: 256 colours, then 8 ramps of 32. */
    for (u32 i = 0; i < 256; i++) {
        colors[i] = rgb(8 + (i >> 4), 14 + (i & 15), 4 + (i >> 5));
    }
    for (u32 ramp = 0; ramp < 8; ramp++) {
        for (u32 i = 0; i < 32; i++) {
            u32 r = ramp & 1 ? i : i >> 1, g = ramp & 2 ? i : i >> 1, b = ramp & 4 ? i : i >> 1;
            colors[256 + 32 * ramp + i] = rgb(r, g, b);
        }
    }
    u32 at = 0;
#define IMAGE(which, format, size, extra)                                                         \
    images[which] = at >> 2 | (extra) | (size) << 20 | (size) << 23 | (format) << 26
#define PALETTE(which, offset) palettes[which] = (offset) >> 3

    /* 256 colours, 128 by 128, repeated. */
    IMAGE(GROUND, 4, 4, 3 << 16);
    PALETTE(GROUND, 0);
    for (u32 y = 0; y < 128; y++) {
        for (u32 x = 0; x < 128; x += 2) {
            u32 p = (x * y >> 3 ^ x + 3 * y) & 255, q = ((x + 1) * y >> 3 ^ x + 1 + 3 * y) & 255;
            a[at + y * 64 + x / 2] = p | q << 8;
        }
    }
    at += 8192;
    /* 16 colours, 128 by 128, mirrored. */
    for (u32 which = SKIN; which <= METAL; which++) {
        IMAGE(which, 3, 4, 15 << 16);
        PALETTE(which, 256 + 32 * which);
        for (u32 y = 0; y < 128; y++) {
            for (u32 x = 0; x < 128; x += 4) {
                u32 texels = 0;
                for (u32 i = 0; i < 4; i++) {
                    texels |= (6 + ((x + i) * which >> 3 & 7) + ((y ^ x) >> 5 & 1)) << (4 * i);
                }
                a[at + y * 32 + x / 4] = texels;
            }
        }
        at += 4096;
    }
    /* Translucent spots of 64 by 64: many colours, then many shades. */
    for (u32 which = GLOW; which <= SMOKE; which++) {
        IMAGE(which, which == GLOW ? 1 : 6, 3, 0);
        PALETTE(which, 256 + 32 * (which == GLOW ? 3 : 7));
        for (s32 y = 0; y < 64; y++) {
            for (s32 x = 0; x < 64; x += 2) {
                u32 texels = 0;
                for (s32 i = 0; i < 2; i++) {
                    s32 dx = x + i - 32, dy = y - 32;
                    s32 near = 1024 - dx * dx - dy * dy;
                    near = near < 0 ? 0 : near;
                    u32 texel = which == GLOW ? near >> 7 << 5 | (near >> 5 & 31)
                                              : near >> 5 << 3 | (y >> 3 & 7);
                    texels |= (texel > 255 ? 255 : texel) << (8 * i);
                }
                a[at + y * 32 + x / 2] = texels;
            }
        }
        at += 2048;
    }
    /* Direct colours, 256 by 128; a part of it is new in every picture. */
    images[SKY] = at >> 2 | 5 << 20 | 4 << 23 | 7u << 26 | 3 << 16;
    for (u32 y = 0; y < 128; y++) {
        for (u32 x = 0; x < 256; x++) {
            a[at + y * 256 + x] = 0x8000 | rgb(4 + (y >> 4), 8 + (y >> 3), 20 + ((x ^ y) >> 5));
        }
    }
    at += 32768;
    /* Blocks of 4 by 4 texels, 128 by 128. */
    IMAGE(BLOCKS, 5, 4, 3 << 16);
    PALETTE(BLOCKS, 256);
    for (u32 i = 0; i < 1024; i++) {
        a[at + 2 * i] = 0xE4E4 ^ i * 0x1111;
        a[at + 2 * i + 1] = 0x1B1B ^ i;
        slot1[at / 2 + i] = (i & 3) << 14 | (i * 2 & 126);
    }
    REG8(0x04000240) = 0x83;
    REG8(0x04000241) = 0x8B;
    REG8(0x04000244) = 0x83;
}

static u32 sky_place(void)
{
    return (images[SKY] & 0xFFFF) << 3;
}

/* New texels while the picture is not drawn, as for water or films. */
static void stream_texture(u32 frame)
{
    u32 row = frame & 7;
    for (u32 i = 0; i < 256; i++) {
        upload[i] = 0x8000 | rgb((i + frame) >> 4 & 31, 12 + (frame >> 3 & 7), 24);
    }
    flush_data(upload, 512);
    REG8(0x04000240) = 0x80;
    for (u32 i = 0; i < 4; i++) {
        DMA_SOURCE(0) = (u32)upload;
        DMA_TARGET(0) = 0x06800000 + sky_place() + ((row * 16 + i) << 9);
        DMA_CONTROL(0) = 0x84000000 | 128;
        while (DMA_CONTROL(0) >> 31) {
        }
    }
    REG8(0x04000240) = 0x83;
}

static void add_matrix(struct list *list, const struct matrix *matrix)
{
    add_command(list, MTX_LOAD_4x3);
    list_align(list);
    copy_words(list->next, (const u32 *)matrix->m, 12);
    list->next += 12;
}

static void add_mesh(struct list *list, const struct mesh *mesh)
{
    list_align(list);
    copy_words(list->next, mesh->words, mesh->count);
    list->next += mesh->count;
}

static void use_texture(struct list *list, u32 which)
{
    add(list, TEXIMAGE_PARAM, images[which]);
    add(list, PLTT_BASE, palettes[which]);
}

#define SHOWS(alpha, number, sides, lights) ((alpha) << 16 | (number) << 24 | (sides) << 6 | (lights))

#ifdef EFFECTS
static const struct {
    u8 base, effects, picture;
} shows[8] = {{1, 0, 0}, {1, 1, 0}, {2, 0, 0}, {2, 1, 0}, {0, 1, 0}, {0, 1, 1}, {0, 1, 0}, {0, 1, 1}};

/* Whether the polygons that are being added have fog and the like. */
static u32 effects, picture;

/* Colours with holes, and depths with stripes that have fog. */
static void make_rear_picture(void)
{
    REG8(0x04000242) = 0x80;
    REG8(0x04000243) = 0x80;
    u16 *colors = (u16 *)0x06840000, *depths = (u16 *)0x06860000;
    for (u32 y = 0; y < 256; y++) {
        for (u32 x = 0; x < 256; x++) {
            u32 hole = ((x ^ y) & 48) == 48;
            colors[y * 256 + x] = (hole ? 0 : 0x8000) | rgb(x >> 3, y >> 3, 20);
            depths[y * 256 + x] = (x & 64 ? 0x8000 : 0) | (y & 32 ? 0x7D80 : 0x7FFF);
        }
    }
    /* Texture memory from 256 KiB on. */
    REG8(0x04000242) = 0x93;
    REG8(0x04000243) = 0x9B;
}

static void set_effects(u32 frame)
{
    static const u16 edges[8] = {0x1842, 0x109F, 0x13E4, 0, 0, 0x0180, 0, 0};
    for (u32 i = 0; i < 8; i++) {
        REG16(0x04000330 + 2 * i) = edges[i];
    }
    for (u32 i = 0; i < 32; i++) {
        REG8(0x04000360 + i) = i * 3 + 4;
    }
    REG32(0x04000358) = rgb(18, 22, 28) | 31 << 16;
    REG16(0x0400035C) = 0x7A00;
    REG16(0x04000356) = (frame & 255) | (frame >> 1 & 255) << 8;
    REG16(0x04000060) = !effects ? 0x0009 : picture ? 0x45B9 : 0x05B9;
}

/* A column of shade below a figure: first its far side, which says where there is none. */
static void add_shadow(struct list *list, const struct matrix *view, u32 index, u32 frame)
{
    struct matrix place, world;
    u32 angle = index * 173 + (index & 1 ? frame : -frame);
    s32 far = ONE + (index & 7) * 2600;
    turn(&place, 0, frame * 3 + index * 97, 9 * ONE / 4);
    place.m[4] = 2 * ONE;
    place.m[9] = far * cosine(angle) >> 12;
    place.m[10] = -ONE;
    place.m[11] = far * sine(angle) >> 12;
    multiply(&world, &place, view);
    add_matrix(list, &world);
    add(list, POLYGON_ATTR, 14 << 16 | 0 << 24 | 1 << 6 | 3 << 4);
    add_mesh(list, &box);
    add(list, POLYGON_ATTR, 14 << 16 | 50 << 24 | 3 << 6 | 3 << 4);
    add_mesh(list, &box);
}
#define FOGGY (effects ? 1 << 15 : 0)
#define IS_WIRE(index) (effects && ((index) & 3) == 2)
#else
#define FOGGY 0
#define IS_WIRE(index) 0
#endif

/* A figure of `parts` balls and boxes that move around each other. */
static void add_figure(struct list *list, const struct matrix *view, u32 index, u32 parts,
                       const struct mesh *ball, u32 frame)
{
    struct matrix place, body;
    turn(&place, 0, frame * 3 + index * 97, 3 * ONE / 2);
    u32 angle = index * 173 + (index & 1 ? frame : -frame);
    s32 far = ONE + (index & 7) * 2600;
    place.m[9] = far * cosine(angle) >> 12;
    place.m[10] = (sine(frame * 9 + index * 40) >> 4) - 300;
    place.m[11] = far * sine(angle) >> 12;
    multiply(&body, &place, view);
    add(list, POLYGON_ATTR, SHOWS(IS_WIRE(index) ? 0 : 31, 1 + index, 2, 15) | FOGGY);
    static const u8 skins[4] = {SKIN, CLOTH, METAL, CLOTH};
    use_texture(list, skins[index & 3]);
    add(list, DIF_AMB, rgb(24, 20 + (index & 7), 28) | rgb(9, 9, 9) << 16);
    add(list, SPE_EMI, rgb(12, 12, 12) | rgb(1, 1, 1) << 16);
    for (u32 part = 0; part < parts; part++) {
        struct matrix joint, world;
        turn(&joint, sine(frame * 8 + part * 160) >> 5, part * 170 + frame * 2, ONE * 3 / 4);
        joint.m[9] = part == 0 ? 0 : cosine(part * 205 + frame) * 3 >> 3;
        joint.m[10] = (s32)part * 420;
        joint.m[11] = part == 0 ? 0 : sine(part * 205 + frame) * 3 >> 3;
        multiply(&world, &joint, &body);
        add_matrix(list, &world);
        add_mesh(list, (part & 3) == 2 ? &box : ball);
    }
}

/* Squares that face the viewer: smoke, light, effects. */
static void add_squares(struct list *list, u32 count, u32 frame, s32 size)
{
    struct matrix unit = {{ONE, 0, 0, 0, ONE, 0, 0, 0, ONE, 0, 0, 0}};
    add_matrix(list, &unit);
    for (u32 i = 0; i < count; i++) {
        if ((i & 7) == 0) {
            u32 which = i >> 3 & 1 ? GLOW : SMOKE;
            add(list, POLYGON_ATTR, SHOWS(18 + (i & 7), 32 + (i >> 3 & 15), 3, 0));
            use_texture(list, which);
            add(list, BEGIN_VTXS, QUADS);
        }
        u32 angle = i * 377 + frame * (1 + (i & 3));
        s32 x = cosine(angle) * (s32)(i & 15) >> 3, y = sine(angle * 3) >> 1;
        s32 z = -4 * ONE - (s32)(i * 700 & 0x3FFF);
        add(list, COLOR, rgb(31, 16 + (i & 15), 31 - (i & 15)));
        static const s8 corners[4][2] = {{-1, -1}, {1, -1}, {1, 1}, {-1, 1}};
        for (u32 k = 0; k < 4; k++) {
            s32 a = corners[k][0], b = corners[k][1];
            add(list, TEXCOORD, pair((a + 1) * 512, (1 - b) * 512));
            add_command(list, VTX_16);
            add_value(list, pair(x + a * size, y + b * size));
            add_value(list, (u16)z);
        }
    }
}

static void add_sky(struct list *list, u32 frame)
{
    struct matrix unit = {{ONE, 0, 0, 0, ONE, 0, 0, 0, ONE, 0, 0, 0}};
    add_matrix(list, &unit);
    add(list, POLYGON_ATTR, SHOWS(31, 63, 3, 0));
    use_texture(list, SKY);
    add(list, COLOR, rgb(31, 31, 31));
    add(list, BEGIN_VTXS, QUADS);
    static const s8 corners[4][2] = {{-1, -1}, {1, -1}, {1, 1}, {-1, 1}};
    for (u32 k = 0; k < 4; k++) {
        s32 a = corners[k][0], b = corners[k][1];
        add(list, TEXCOORD, pair((a + 1) * 2048 + frame * 4, (1 - b) * 1008));
        add_command(list, VTX_16);
        /* Behind everything: 1.5 units wide where the depth is almost the largest. */
        add_value(list, pair(a * 0x7800, b * 0x5A00));
        add_value(list, (u16)(-0x5000));
    }
}

static const struct {
    u8 figures, parts, ball, terrain, squares;
    /* Until which line the program works. */
    u8 busy;
    u16 size;
} scenes[3] = {
    {6, 6, 0, 0, 16, 110, 1200},
    {12, 6, 1, 1, 64, 160, 1600},
    {14, 6, 1, 1, 120, 160, 3000},
};

static u32 *build_picture(u32 frame, u32 scene, u32 *words)
{
    struct list list;
    list_begin(&list, words);
    static const u32 projection[16] = {
        /* 60 degrees high, from 0.25 to 24 units. */
        5321, 0, 0, 0, 0, 7094, 0, 0, 0, 0, (u32)-4182, (u32)-4096, 0, 0, (u32)-2069, 0,
    };
    add(&list, MTX_MODE, 0);
    add_command(&list, MTX_LOAD_4x4);
    for (u32 i = 0; i < 16; i++) {
        add_value(&list, projection[i]);
    }
    add(&list, VIEWPORT, 0xBFFF0000);
    add(&list, MTX_MODE, 2);

    struct matrix view;
    turn(&view, 0, frame, ONE);
    struct matrix down;
    turn(&down, 70, 0, ONE);
    struct matrix camera;
    multiply(&camera, &view, &down);
    camera.m[10] -= 800;
    camera.m[11] -= 7 * ONE;

    /* Lights stay with the viewer. */
    struct matrix unit = {{ONE, 0, 0, 0, ONE, 0, 0, 0, ONE, 0, 0, 0}};
    add_matrix(&list, &unit);
    add(&list, LIGHT_VECTOR, triple(-300, -300, -280));
    add(&list, LIGHT_COLOR, rgb(28, 28, 26));
    add(&list, LIGHT_VECTOR, triple(400, -100, -280) | 1u << 30);
    add(&list, LIGHT_COLOR, rgb(6, 8, 20) | 1u << 30);
    add(&list, LIGHT_VECTOR, triple(0, 500, -80) | 2u << 30);
    add(&list, LIGHT_COLOR, rgb(8, 4, 2) | 2u << 30);
    add(&list, LIGHT_VECTOR, triple(sine(frame * 4) >> 4, 0, -400) | 3u << 30);
    add(&list, LIGHT_COLOR, rgb(6, 6, 6) | 3u << 30);

#ifdef EFFECTS
    if (!picture) {
        add_sky(&list, frame);
    }
#else
    add_sky(&list, frame);
#endif
    add_matrix(&list, &camera);
    add(&list, POLYGON_ATTR, SHOWS(31, 40, 3, 0) | FOGGY);
    use_texture(&list, scene == 0 ? BLOCKS : GROUND);
    add_mesh(&list, &terrain[scenes[scene].terrain]);
    for (u32 i = 0; i < scenes[scene].figures; i++) {
        add_figure(&list, &camera, i, scenes[scene].parts, &spheres[scenes[scene].ball], frame);
    }
#ifdef EFFECTS
    if (effects) {
        add_matrix(&list, &unit);
        add(&list, POLYGON_ATTR, 31 << 16);
        add(&list, TEXIMAGE_PARAM, 0);
        add(&list, DIF_AMB, 0);
        add(&list, SPE_EMI, 0);
        for (u32 i = 0; i < 6; i++) {
            add_shadow(&list, &camera, i, frame);
        }
    }
    add_squares(&list, scenes[scene].squares, frame, scenes[scene].size);
    add(&list, SWAP_BUFFERS, effects);
#else
    add_squares(&list, scenes[scene].squares, frame, scenes[scene].size);
    add(&list, SWAP_BUFFERS, 0);
#endif
    return list.next;
}

static void on_interrupt(void)
{
    u32 flags = IE & IF;
    if (flags & IRQ_VBLANK) {
        SHARED->shown++;
    }
    if (flags & IRQ_RECEIVED) {
        while (!(IPC_CONTROL & 1 << 8)) {
            (void)IPC_RECEIVE;
            answers++;
        }
    }
    IF = flags;
    REG32(0x027E3FF8) |= flags;
}

int main(void)
{
    REG16(0x04000304) = 0x820F;
    make_sines();
    make_textures();
    spheres[0] = make_sphere(5, 8);
    spheres[1] = make_sphere(6, 8);
    box = make_box();
    terrain[0] = make_terrain(10, 10);
    terrain[1] = make_terrain(20, 16);
#ifdef EFFECTS
    make_rear_picture();
#endif
    work_begin();

    REG32(0x04000000) = 0x00010108;
    REG32(0x04001000) = 0x00010000;
    REG16(0x05000400) = 0x1084;
    REG16(0x04000060) = 0x0009;
    REG32(0x04000350) = 0x3F1F0000;
    REG16(0x04000354) = 0x7FFF;
    REG32(0x04000600) = 0;

    REG32(0x027E3FFC) = (u32)on_interrupt;
    IPC_CONTROL = 0xC408;
    DISPSTAT = 8;
    IE = IRQ_VBLANK | IRQ_RECEIVED;
    IF = 0xFFFFFFFF;
    IME = 1;

    for (u32 frame = 0;; frame++) {
#ifdef EFFECTS
        u32 count = frame, show = count >> 8 & 7;
        SHARED->frame = count;
        u32 scene = shows[show].base;
        frame = (count & 255) + 512 * scene;
#else
        u32 scene = divide(frame, 512) & 3;
        scene = scene == 3 ? 1 : scene;
        SHARED->frame = frame;
#endif
        SHARED->scene = scene;
        wait_for_interrupt(1, IRQ_VBLANK);
        u32 shown = SHARED->shown;
#ifdef EFFECTS
        effects = shows[show].effects;
        picture = shows[show].picture;
        set_effects(frame);
#endif
        if (scene != 0) {
            stream_texture(frame);
        }
        for (u32 i = 0; i < 4 + 4 * scene; i++) {
            IPC_SEND = (frame + i) & 15 | 100 << 8;
        }
        u32 *words = lists[frame & 1];
        u32 *end = build_picture(frame, scene, words);
        flush_data(words, (end - words) * 4);
        while (DMA_CONTROL(1) >> 31) {
        }
        DMA_SOURCE(1) = (u32)words;
        DMA_TARGET(1) = 0x04000400;
        DMA_CONTROL(1) = 0xBC400000 | (end - words);
        u32 busy = scenes[scene].busy, works = 0;
        do {
            work(frame + works++);
        } while (SHARED->shown == shown && (VCOUNT < busy || VCOUNT >= 192));
        while (DMA_CONTROL(1) >> 31) {
        }
        SHARED->sent = VCOUNT;
        SHARED->works = works;
        SHARED->polygons = REG32(0x04000604);
#ifdef EFFECTS
        frame = count;
#endif
    }
}
