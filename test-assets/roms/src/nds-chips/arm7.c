/* Uses a chip for saved games like a game does: looks at what is there, writes all of it
 * anew, and reads it back. Which chip, `chip` says: the ROM for another one differs only
 * there. */
#include "../nds-load/hardware.h"
#include "shared.h"

#define SPI_CONTROL REG16(0x040001A0)
#define SPI_DATA REG8(0x040001A2)

enum { WRITE_STATUS = 1, WRITE = 2, READ = 3, READ_STATUS = 5, ENABLE = 6, WRITE_PAGE = 10,
       ERASE_SECTOR = 0xD8 };

/* After its name: found by the tests, which fill in the rest. */
__attribute__((used)) volatile struct chip chip = {
    { 'C', 'H', 'I', 'P' }, 0x2000, 2, 0, 32, 0
};

void halt(void);

static u32 size;
static u32 width;
static u32 page;
static u32 kind;
static u8 buffer[256];

static void begin(void)
{
    SPI_CONTROL = 0xA040;
}

static u8 exchange(u8 value)
{
    SPI_DATA = value;
    while (SPI_CONTROL & 1 << 7) {
    }
    return SPI_DATA;
}

/* The last byte lets the chip go. */
static void send(const u8 *bytes, u32 count, int ends)
{
    for (; count != 0; count--) {
        if (count == 1 && ends) {
            SPI_CONTROL = 0xA000;
        }
        exchange(*bytes++);
    }
}

static void receive(u8 *bytes, u32 count)
{
    for (; count != 0; count--) {
        if (count == 1) {
            SPI_CONTROL = 0xA000;
        }
        *bytes++ = exchange(0);
    }
}

static void command(u8 number, u32 address, u32 count, int ends)
{
    u8 bytes[5];
    u32 used = 0;
    if (kind & INFRARED) {
        /* For the memory, not for the port. */
        bytes[used++] = 0;
    }
    if (width == 1 && address & 0x100) {
        number |= 8;
    }
    bytes[used++] = number;
    for (u32 i = count; i != 0; i--) {
        bytes[used++] = address >> 8 * (i - 1);
    }
    begin();
    send(bytes, used, ends);
}

static void wait_for_chip(void)
{
    u8 status;
    do {
        command(READ_STATUS, 0, 0, 0);
        receive(&status, 1);
    } while (status & 1);
}

static void read(u32 address, u8 *bytes, u32 count)
{
    command(READ, address, width, 0);
    receive(bytes, count);
}

static void write(u32 address, const u8 *bytes, u32 count)
{
    if (kind & ERASES && address % 0x10000 == 0) {
        command(ENABLE, 0, 0, 1);
        command(ERASE_SECTOR, address, width, 1);
        wait_for_chip();
    }
    command(ENABLE, 0, 0, 1);
    command(kind & PAGES ? WRITE_PAGE : WRITE, address, width, 0);
    send(bytes, count, 1);
    wait_for_chip();
}

/* What belongs there in the n-th save. */
static u8 pattern(u32 address, u32 n)
{
    u32 mixed = (address ^ n << 24) * 0x9E3779B1u;
    return (mixed ^ mixed >> 15) >> 8;
}

static u32 count_errors(u32 n)
{
    u32 errors = 0;
    for (u32 at = 0; at < size; at += sizeof(buffer)) {
        read(at, buffer, sizeof(buffer));
        for (u32 i = at == 0 ? 8 : 0; i < sizeof(buffer); i++) {
            errors += buffer[i] != pattern(at + i, n);
        }
    }
    return errors;
}

/* The first bytes say which save it is. */
static u32 number_of_save(void)
{
    u8 first[8];
    read(0, first, 8);
    for (int i = 0; i < 4; i++) {
        if (first[i] != "SAVE"[i] || first[4 + i] != (i == 0 ? first[4] : 0)) {
            return 0;
        }
    }
    return first[4];
}

static void write_all(u32 n)
{
    static u8 bytes[0x1000];
    /* The beginning comes last, unless erasing it takes others along. */
    int is_last = !(kind & ERASES);
    for (u32 done = 0; done < size; done += page) {
        u32 at = (done + (is_last ? page : 0)) & (size - 1);
        for (u32 i = 0; i < page; i++) {
            bytes[i] = at + i < 8 ? (at + i < 4 ? "SAVE"[at + i] : at + i == 4 ? n : 0)
                                  : pattern(at + i, n);
        }
        write(at, bytes, page);
        RESULT->written = done + page;
    }
}

int main(void)
{
    size = chip.size;
    width = chip.width;
    page = chip.page;
    kind = chip.kind;
    while (RESULT->go != GO) {
    }
    u32 n = number_of_save();
    RESULT->found = n;
    RESULT->errors = n != 0 ? count_errors(n) : 0;
    RESULT->stage = 1;
    write_all(n + 1);
    RESULT->stage = 2;
    RESULT->errors += count_errors(n + 1);
    RESULT->errors += number_of_save() != n + 1;
    RESULT->stage = 3;
    for (;;) {
        halt();
    }
}
