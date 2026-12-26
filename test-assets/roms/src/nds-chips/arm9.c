/* Gives the chip to the ARM7, and shows how it goes: grey while it works, green if every
 * byte was right, red if not. */
#include "../nds-load/hardware.h"
#include "shared.h"

int main(void)
{
    REG16(0x04000304) = 0x8003;
    REG32(0x04000000) = 0x10000;
    REG32(0x04001000) = 0x10000;
    RESULT->stage = 0;
    RESULT->found = 0;
    RESULT->errors = 0;
    RESULT->written = 0;
    /* The bus of the card and its chip. */
    REG16(0x04000204) |= 1 << 11;
    RESULT->go = GO;
    for (;;) {
        u16 color = RESULT->errors != 0 ? 0x001F : RESULT->stage == 3 ? 0x03E0 : 0x318C;
        REG16(0x05000000) = color;
        REG16(0x05000400) = color;
    }
}
