#pragma once
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>

// Use one emulation thread. Close even after a failed open.
// Paths are borrowed UTF-8. Free each returned string once with nostyra_string_free.
// Pixel and stereo sample buffers expire on the next frame, state change or close.
// Read errors with nostyra_game_take_error. A null notice means no message.
bool nostyra_game_open(const char * core, const char * rom, const char * system, const char * save, const char * journal, const char * states);
char * nostyra_game_take_error(void);
void nostyra_string_free(char * value);
bool nostyra_game_frame(uint32_t buttons, bool video, bool audio);
const uint32_t * nostyra_game_pixels(uint32_t * width, uint32_t * height);
const int16_t * nostyra_game_audio(size_t * len);
double nostyra_game_fps(void);
double nostyra_game_sample_rate(void);
bool nostyra_game_recovered(void);
bool nostyra_game_flush(void);
void nostyra_game_close(int64_t started_at, int64_t duration_s);
char * nostyra_game_achievement_notice(void);
void nostyra_game_achievement_idle(void);
int32_t nostyra_game_state_slots(void);
int32_t nostyra_game_state(int32_t slot, bool load);
int32_t nostyra_game_state_slot_range(void);
char * nostyra_game_state_notice(void);
// Picture file of a slot beside its .state file. Slot -1: resume point. Null: no such slot.
char * nostyra_game_state_thumbnail(int32_t slot);
bool nostyra_game_rewind_enable(int32_t megabytes);
bool nostyra_game_rewind_capture(void);
int32_t nostyra_game_rewind_step(void);
bool nostyra_game_analog_pad(bool enabled);
void nostyra_game_sticks(int32_t lx, int32_t ly, int32_t rx, int32_t ry);
// The pen on a pixel of the touch screen; below zero: off it. False: no such screen.
bool nostyra_game_pen(int32_t x, int32_t y);
// Folds the console or unfolds it. False: it has no lid.
bool nostyra_game_lid(bool closed);
// How a Wii Remote is held: 0 with a Nunchuk, 1 alone, 2 sideways, 3 a GameCube controller
// instead. False: this core has no such choice.
bool nostyra_game_grip(uint32_t index);
// Motors of the first pad: strong in the high 16 bits, weak in the low 16 bits.
uint32_t nostyra_game_rumble(void);

typedef struct NostyraFrameTiming {
    uint64_t count;
    double mean_us;
    uint64_t p50_us;
    uint64_t p95_us;
    uint64_t p99_us;
    uint64_t max_us;
    uint64_t over_budget_count;
    uint64_t budget_us;
} NostyraFrameTiming;

bool nostyra_game_bench_available(void);
bool nostyra_game_frame_timing(NostyraFrameTiming * out);
void nostyra_app_will_enter_foreground(void);
void nostyra_background_work_expired(uint64_t task_id);

#if DEBUG
char * nostyra_game_take_core_messages(void);
const uint8_t * nostyra_game_system_ram(size_t * len);
char * nostyra_test_achievement_run(const char * core, const char * rom, const char * fixtures, const char * root, const char * system);
#endif
