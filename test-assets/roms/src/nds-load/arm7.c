/* The ARM7 of the load program: works like the sound driver of a game. A timer wakes it
 * about 190 times a second; it moves the envelopes, vibrato and pitch of 16 voices and
 * writes their registers. In between it answers messages and sleeps.
 *
 * Built with EFFECTS the voices are heard: samples of three formats, rectangles and noise,
 * and what the captures record comes back as an echo. */
#include "hardware.h"

#define VOICES 16
#define TRACKS 16

void halt(void);

struct voice {
    s32 envelope;
    s32 decay;
    u16 key;
    u16 bend;
    u16 phase;
    u8 volume;
    u8 pan;
    u8 stage;
    u8 track;
    u8 priority;
    /* 1 at the beginning of a note. */
    u8 is_new;
};

struct track {
    u32 at;
    s16 wait;
    s16 bend;
    u8 volume;
    u8 pan;
    u8 depth;
    u8 speed;
};

static struct voice voices[VOICES];
static struct track tracks[TRACKS];
static u16 pitches[192];
static u8 song[1024];
static volatile u32 ticks;
static u32 seed = 1;

static u32 random(void)
{
    seed = seed * 1664525 + 1013904223;
    return seed >> 16;
}

/* The BIOS jumps to it with an instruction that cannot change to Thumb code. */
__attribute__((target("arm"))) static void on_interrupt(void)
{
    u32 flags = IE & IF;
    if (flags & IRQ_TIMER0) {
        ticks++;
    }
    if (flags & IRQ_RECEIVED) {
        while (!(IPC_CONTROL & 1 << 8)) {
            u32 message = IPC_RECEIVE;
            tracks[message & 15].volume = message >> 8;
            SHARED->messages++;
            IPC_SEND = message + 1;
        }
    }
    IF = flags;
    REG32(0x0380FFF8) |= flags;
}

static void step_track(struct track *track, u32 index)
{
    while (--track->wait < 0) {
        u8 command = song[track->at++ & 1023];
        if (command < 128) {
            struct voice *best = &voices[0];
            for (u32 i = 1; i < VOICES; i++) {
                if (voices[i].priority < best->priority || voices[i].envelope < best->envelope) {
                    best = &voices[i];
                }
            }
            best->key = command;
            best->envelope = 0;
            best->stage = 0;
#ifdef EFFECTS
            best->is_new = 1;
#endif
            best->track = index;
            best->priority = command & 63;
            track->wait = (command & 7) + 2;
        } else if (command < 192) {
            track->bend = (s8)(command << 2);
        } else if (command < 224) {
            track->pan = (command & 31) << 2;
        } else {
            track->depth = command & 31;
            track->speed = song[track->at++ & 1023];
        }
    }
}

#ifdef EFFECTS
#define SAMPLES 0x02380000
#define ECHO 0x02390000
#define ECHO_WORDS 1024

static const s16 wave[16] = {0,      9000,  17000, 22000,  24000,  21000,  15000, 8000,
                             -1000, -9000, -16000, -20000, -23000, -21000, -14000, -7000};

/* The same tone as 8 bits, as 16 bits, and as steps up and down. */
static void make_samples(void)
{
    s8 *bytes = (s8 *)SAMPLES;
    s16 *halves = (s16 *)(SAMPLES + 0x100);
    u32 *steps = (u32 *)(SAMPLES + 0x200);
    for (u32 i = 0; i < 64; i++) {
        s32 value = (wave[i & 15] + wave[(i * 3 + 2) & 15]) >> 1;
        halves[i] = value;
        ((u16 *)bytes)[i >> 1] = i & 1 ? (((u16 *)bytes)[i >> 1] & 255) | (value & 0xFF00)
                                       : value >> 8 & 255;
    }
    steps[0] = 40 << 16;
    for (u32 i = 1; i < 17; i++) {
        steps[i] = i & 1 ? 0x12345432 : 0x9ABCDCBA;
    }
}

static u32 voice_format(u32 index)
{
    static const u8 formats[8] = {0, 0, 1, 0, 2, 0, 1, 2};
    u32 format = index >= 8 ? 3 : formats[index];
    u32 base = 0x04000400 + 16 * index;
    static const u16 places[3] = {0, 0x100, 0x200};
    if (format < 3) {
        REG32(base + 4) = SAMPLES + places[format];
        REG16(base + 10) = format == 2;
        REG32(base + 12) = format == 1 ? 32 : 16;
    }
    /* Repeats; rectangles of all widths. */
    return 1u << 31 | format << 29 | 1 << 27 | (index & 7) << 24 | 2 << 8;
}

static void begin_echo(void)
{
    REG32(0x04000500) = 0x807F;
    for (u32 unit = 0; unit < 2; unit++) {
        u32 base = 0x04000410 + 32 * unit, place = ECHO + 4 * ECHO_WORDS * unit;
        REG32(base + 4) = place;
        REG16(base + 8) = 0x10000 - 512;
        REG32(base + 12) = ECHO_WORDS;
        REG32(0x04000510 + 8 * unit) = place;
        REG32(0x04000514 + 8 * unit) = ECHO_WORDS;
        REG32(base) = 1u << 31 | 1 << 29 | 1 << 27 | (unit ? 0 : 127) << 16 | 50;
    }
    REG16(0x04000508) = 0x8080;
}
#endif

static void step_voice(struct voice *voice, u32 index)
{
    struct track *track = &tracks[voice->track];
    switch (voice->stage) {
    case 0:
        voice->envelope += (0x8000 - voice->envelope) >> 1;
        if (voice->envelope > 0x7F00) {
            voice->stage = 1;
        }
        break;
    case 1:
        voice->envelope -= voice->decay;
        if (voice->envelope < 0x4000) {
            voice->stage = 2;
        }
        break;
    default:
        voice->envelope -= voice->envelope >> 6;
        break;
    }
    voice->phase += track->speed << 4;
    s32 swing = (s16)voice->phase;
    if (swing < 0) {
        swing = -swing;
    }
    s32 pitch = (voice->key << 6) + track->bend + ((swing - 0x4000) * track->depth >> 13);
    s32 octave = 0;
    while (pitch >= 768) {
        pitch -= 768;
        octave++;
        /* Keeps the compiler from making a division of this, which nobody here has. */
        __asm__("" : "+r"(pitch));
    }
    u32 timer = pitches[(pitch >> 2) & 191] >> (octave & 7);
    u32 volume = (u32)voice->envelope * track->volume >> 15;
    volume = volume * voice->volume >> 7;
    u32 pan = (track->pan + voice->pan) >> 1;
    u32 base = 0x04000400 + 16 * index;
#ifdef EFFECTS
    /* These two play the echo. */
    if (index == 1 || index == 3) {
        return;
    }
    REG16(base + 8) = 0x10000 - ((index >= 8 ? timer >> 3 : timer >> 4) | 256);
    if (voice->is_new) {
        voice->is_new = 0;
        REG32(base) = 0;
    }
    REG32(base) = voice_format(index) | (volume & 127) | (pan & 127) << 16;
#else
    REG32(base) = (volume & 127) | (pan & 127) << 16;
    REG16(base + 8) = 0x10000 - (timer | 256);
#endif
}

int main(void)
{
    for (u32 i = 0; i < 192; i++) {
        pitches[i] = 0x8000 - i * 85;
    }
    for (u32 i = 0; i < 1024; i++) {
        song[i] = random();
    }
    for (u32 i = 0; i < VOICES; i++) {
        voices[i].volume = 100;
        voices[i].pan = 8 * i;
        voices[i].decay = 0x40 + i;
        tracks[i].at = 61 * i;
        tracks[i].volume = 100;
    }
#ifdef EFFECTS
    make_samples();
    begin_echo();
#endif
    REG32(0x0380FFFC) = (u32)on_interrupt;
    IPC_CONTROL = 0xC408;
    TIMER_COUNT(0) = 0x10000 - 2728;
    TIMER_CONTROL(0) = 0xC1;
    IE = IRQ_TIMER0 | IRQ_RECEIVED;
    IF = 0xFFFFFFFF;
    IME = 1;

    u32 done = 0;
    for (;;) {
        while (done == ticks) {
            halt();
        }
        done++;
        /* Some drivers mix or fade in several small steps. */
        u32 rounds = SHARED->scene == 0 ? 6 : 12;
        for (u32 round = 0; round < rounds; round++) {
            for (u32 i = 0; i < TRACKS; i++) {
                step_track(&tracks[i], i);
            }
            for (u32 i = 0; i < VOICES; i++) {
                step_voice(&voices[i], i);
            }
        }
    }
}
