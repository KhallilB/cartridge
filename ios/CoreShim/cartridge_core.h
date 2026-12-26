#ifndef CARTRIDGE_CORE_H
#define CARTRIDGE_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// One game running in mGBA, set up as the desktop sets it up. Use each core from one thread at a time.
// Before a game is loaded, calls that need one return false or 0, or do nothing.
typedef struct cc_core cc_core;

// NULL when out of memory. A sample rate of 0 means 44,100, as on the desktop.
cc_core *cc_create(uint32_t sample_rate);
void cc_destroy(cc_core *core);

// Copies the bytes, then resets. Refuses a file that is not a game; the core may then try another.
// One game for each core: once a game is loaded, any other is refused and the first plays on.
bool cc_load_game(cc_core *core, const uint8_t *bytes, size_t len);
void cc_reset(cc_core *core);

// Bits from 0: A, B, Select, Start, Right, Left, Up, Down, R, L. A set bit is a held key.
void cc_set_keys(cc_core *core, uint16_t keys);
void cc_run_frame(cc_core *core);

// 240 * 160 pixels of red, green, blue and a solid 255. Good until cc_destroy; each frame redraws it.
const uint8_t *cc_pixels(const cc_core *core);

// Takes up to max_frames pairs of left and right samples, and returns how many it wrote.
// Read after every frame: mGBA keeps only 4,096 pairs.
size_t cc_read_sound(cc_core *core, int16_t *stereo, size_t max_frames);

// States from another version or commit may not load, so compare both before cc_load_state.
size_t cc_state_size(const cc_core *core);
uint32_t cc_state_version(void);
const char *cc_commit(void);

// Both refuse any len but cc_state_size.
bool cc_save_state(cc_core *core, uint8_t *out, size_t len);
// A state from before mGBA found the chip can empty it, so the caller puts the save back, as MgbaCore::load_state does.
bool cc_load_state(cc_core *core, const uint8_t *in, size_t len);
// Whether the game in a state had a save chip that mGBA knew of. False for any other len.
bool cc_state_has_save_chip(const uint8_t *in, size_t len);

// Returns the size mGBA knows: the chip's or, until it finds the chip, the loaded save's (0 if none).
// A chip found small hides the rest of a longer save, so the caller keeps that, as MgbaCore::battery_save does.
// Writes nothing when max is smaller than that, so a save is never cut short.
// SIZE_MAX when memory ran out while copying, which is not the same as having no save.
size_t cc_copy_save(cc_core *core, uint8_t *out, size_t max);
// Copies the bytes and does not reset. An empty save is refused.
bool cc_load_save(cc_core *core, const uint8_t *bytes, size_t len);
// Leaves the game with a blank save chip. Does not reset.
void cc_remove_save(cc_core *core);

// For made-up games only, never a real one. Every reset starts the game's clock at this moment.
void cc_pin_clock(cc_core *core, int64_t unix_seconds);

// For made-up games only, never a real one. Call before cc_load_game: mGBA doesn't know their
// header codes, so this gives the code a 1 Mbit flash chip and a clock.
void cc_fit_save_chip_and_clock(cc_core *core, const char code[4]);

#endif
