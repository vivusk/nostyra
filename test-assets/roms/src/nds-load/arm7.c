/* The ARM7 of the load program: works like the sound driver of a game. A timer wakes it
 * about 190 times a second; it moves the envelopes, vibrato and pitch of 16 voices and
 * writes their registers. In between it answers messages and sleeps. */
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
    u8 unused;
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
    REG32(base) = (volume & 127) | (pan & 127) << 16;
    REG16(base + 8) = 0x10000 - (timer | 256);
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
