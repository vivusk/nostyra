/* The BIOS functions that fetch their input through functions of the game (SWI 12h, 13h
 * and 15h). The game's functions can only be called by a program on the console itself, so
 * this is one. `build.py` makes `callbacks.bin` from it, which `src/bios.rs` puts where the
 * console has its BIOS. It must not use any address of its own. */

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;

struct callbacks {
    int (*open)(const u8 *source, u16 *target, void *parameter);
    int (*close)(const u8 *source);
    u8 (*get_8)(const u8 *source);
    u16 (*get_16)(const u8 *source);
    u32 (*get_32)(const u8 *source);
};

/* Collects bytes for memory that takes only 16 bits at a time. */
struct output {
    u16 *target;
    u32 half;
    int is_odd;
};

static inline void put(struct output *output, u32 byte)
{
    if (output->is_odd) {
        *output->target++ = output->half | byte << 8;
    } else {
        output->half = byte;
    }
    output->is_odd ^= 1;
}

static int finish(const u8 *source, struct callbacks *game, int size)
{
    int result = game->close ? game->close(source) : 0;
    return result < 0 ? result : size;
}

int
unpack_lz(const u8 *source, u16 *target, void *parameter, struct callbacks *game)
{
    int header = game->open(source, target, parameter);
    int size, left;
    struct output output = {target, 0, 0};
    if (header < 0) {
        return header;
    }
    source += 4;
    size = left = (u32)header >> 8;
    while (left > 0) {
        u32 flags = game->get_8(source++);
        int i;
        for (i = 0; i < 8 && left > 0; i++, flags <<= 1) {
            if (flags & 0x80) {
                u32 first = game->get_8(source++);
                u32 back = ((first & 15) << 8 | game->get_8(source++)) + 1;
                int count = (first >> 4) + 3;
                for (; count > 0 && left > 0; count--, left--) {
                    /* From the start of the current half. */
                    u32 distance = back - output.is_odd;
                    u16 *from = output.target - ((distance + 1) >> 1);
                    u32 half = distance ? *from : output.half;
                    put(&output, distance & 1 ? half >> 8 : half & 0xFF);
                }
            } else {
                put(&output, game->get_8(source++));
                left--;
            }
        }
    }
    return finish(source, game, size);
}

int
unpack_runs(const u8 *source, u16 *target, void *parameter, struct callbacks *game)
{
    int header = game->open(source, target, parameter);
    int size, left;
    struct output output = {target, 0, 0};
    if (header < 0) {
        return header;
    }
    source += 4;
    size = left = (u32)header >> 8;
    while (left > 0) {
        u32 flag = game->get_8(source++);
        int count = (flag & 0x7F) + (flag & 0x80 ? 3 : 1);
        u32 byte = flag & 0x80 ? game->get_8(source++) : 0;
        for (; count > 0 && left > 0; count--, left--) {
            put(&output, flag & 0x80 ? byte : game->get_8(source++));
        }
    }
    return finish(source, game, size);
}

/* The parameter is room for the tree. */
int
unpack_huffman(const u8 *source, u32 *target, u8 *tree, struct callbacks *game)
{
    int header = game->open(source, (u16 *)target, tree);
    int size, left, count, i;
    u32 bits, node, word = 0;
    int have = 0;
    if (header < 0) {
        return header;
    }
    source += 4;
    size = left = (u32)header >> 8;
    bits = header & 15;
    count = (game->get_8(source) + 1) * 2;
    for (i = 0; i < count; i++) {
        tree[i] = game->get_8(source++);
    }
    node = 1;
    while (left > 0) {
        u32 stream = game->get_32(source);
        source += 4;
        for (i = 0; i < 32 && left > 0; i++, stream <<= 1) {
            u32 bit = stream >> 31;
            u32 here = tree[node];
            u32 next = (node & ~1u) + (here & 0x3F) * 2 + 2 + bit;
            if (here << bit & 0x80) {
                word |= (u32)tree[next] << have;
                have += bits;
                if (have >= 32) {
                    *target++ = word;
                    word = 0;
                    have = 0;
                    left -= 4;
                }
                node = 1;
            } else {
                node = next;
            }
        }
    }
    return finish(source, game, size);
}
