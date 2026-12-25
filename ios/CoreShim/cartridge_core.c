#include "cartridge_core.h"

#include <mgba/flags.h>

#include <mgba-util/configuration.h>
#include <mgba-util/vfs.h>
#include <mgba/core/blip_buf.h>
#include <mgba/core/config.h>
#include <mgba/core/core.h>
#include <mgba/core/log.h>
#include <mgba/internal/gba/gba.h>
#include <mgba/internal/gba/savedata.h>
#include <mgba/internal/gba/serialize.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>

enum { WIDTH = 240, HEIGHT = 160, SOUND_PAIRS = 4096, SMALLEST_GAME = 0xC0, DEFAULT_SAMPLE_RATE = 44100 };

struct cc_core {
  struct mCore *mgba;
  uint32_t sample_rate;
  bool loaded;
  color_t video[WIDTH * HEIGHT];
  uint8_t pixels[WIDTH * HEIGHT * 4];
  // mGBA uses a state as a struct, and a caller's bytes may not be aligned for one.
  _Alignas(16) uint8_t state[sizeof(struct GBASerializedState)];
};

static void ignore_log(struct mLogger *logger, int category, enum mLogLevel level, const char *format, va_list args) {
  (void)logger, (void)category, (void)level, (void)format, (void)args;
}

static struct mLogger silent_logger = {.log = ignore_log};

static void silence_mgba(void) { mLogSetDefaultLogger(&silent_logger); }

static void copy_picture(cc_core *core) {
  for (size_t i = 0; i < WIDTH * HEIGHT; ++i) {
    // mGBA leaves junk in the fourth byte.
    const uint32_t solid = core->video[i] | 0xFF000000u;
    memcpy(&core->pixels[i * 4], &solid, sizeof(solid));
  }
}

cc_core *cc_create(uint32_t sample_rate) {
  // Without a logger set first, mGBA prints thousands of lines.
  static pthread_once_t once = PTHREAD_ONCE_INIT;
  pthread_once(&once, silence_mgba);

  cc_core *core = calloc(1, sizeof(*core));
  struct mCore *mgba = core ? mCoreCreate(mPLATFORM_GBA) : NULL;
  if (!mgba || !mgba->init(mgba)) {
    free(mgba);
    free(core);
    return NULL;
  }
  core->mgba = mgba;
  core->sample_rate = sample_rate ? sample_rate : DEFAULT_SAMPLE_RATE;
  copy_picture(core);

  // Keep the same as MgbaCore::new in src-tauri/src/emulator/mgba_ffi.rs: volume changes state bytes.
  mgba->setVideoBuffer(mgba, core->video, WIDTH);
  mCoreInitConfig(mgba, NULL);
  mCoreConfigSetDefaultIntValue(&mgba->config, "useBios", 0);
  mCoreConfigSetDefaultIntValue(&mgba->config, "skipBios", 1);
  mCoreConfigSetDefaultIntValue(&mgba->config, "logLevel", 0);
  mCoreConfigSetDefaultIntValue(&mgba->config, "volume", 0x100);
  mCoreLoadForeignConfig(mgba, &mgba->config);
  mgba->setAudioBufferSize(mgba, SOUND_PAIRS);
  return core;
}

void cc_destroy(cc_core *core) {
  if (!core) return;
  mCoreConfigDeinit(&core->mgba->config);
  core->mgba->deinit(core->mgba);
  free(core);
}

bool cc_load_game(cc_core *core, const uint8_t *bytes, size_t len) {
  struct mCore *mgba = core->mgba;
  // mGBA leaves too much of the last game behind, such as pointers into its freed bytes.
  struct VFile *file = core->loaded || len < SMALLEST_GAME ? NULL : VFileMemChunk(bytes, len);
  if (!file) return false;
  if (!mgba->isROM(file)) {
    file->close(file);
    return false;
  }
  core->loaded = mgba->loadROM(mgba, file);
  if (!core->loaded) file->close(file);
  cc_reset(core);
  return core->loaded;
}

void cc_reset(cc_core *core) {
  struct mCore *mgba = core->mgba;
  if (!core->loaded) return;
  mgba->reset(mgba);
  // A reset puts mGBA's own sound rates back.
  const double clock_rate = mgba->frequency(mgba);
  blip_set_rates(mgba->getAudioChannel(mgba, 0), clock_rate, core->sample_rate);
  blip_set_rates(mgba->getAudioChannel(mgba, 1), clock_rate, core->sample_rate);
}

void cc_set_keys(cc_core *core, uint16_t keys) { core->mgba->setKeys(core->mgba, keys); }

void cc_run_frame(cc_core *core) {
  if (!core->loaded) return;
  core->mgba->runFrame(core->mgba);
  copy_picture(core);
}

const uint8_t *cc_pixels(const cc_core *core) { return core->pixels; }

size_t cc_read_sound(cc_core *core, int16_t *stereo, size_t max_frames) {
  if (!core->loaded || !max_frames) return 0;
  blip_t *left = core->mgba->getAudioChannel(core->mgba, 0);
  blip_t *right = core->mgba->getAudioChannel(core->mgba, 1);
  // Both channels are filled together, so one count serves for both.
  size_t frames = (size_t)blip_samples_avail(left);
  if (frames > max_frames) frames = max_frames;
  blip_read_samples(left, stereo, (int)frames, 1);
  blip_read_samples(right, stereo + 1, (int)frames, 1);
  return frames;
}

size_t cc_state_size(const cc_core *core) { return core->loaded ? sizeof(core->state) : 0; }

uint32_t cc_state_version(void) { return GBASavestateVersion; }

const char *cc_commit(void) { return CC_COMMIT; }

bool cc_save_state(cc_core *core, uint8_t *out, size_t len) {
  if (!core->loaded || len != sizeof(core->state)) return false;
  // mGBA leaves unused fields unwritten, and two states of one moment must be equal.
  memset(core->state, 0, sizeof(core->state));
  if (!core->mgba->saveState(core->mgba, core->state)) return false;
  memcpy(out, core->state, len);
  return true;
}

bool cc_load_state(cc_core *core, const uint8_t *in, size_t len) {
  if (!core->loaded || len != sizeof(core->state)) return false;
  memcpy(core->state, in, len);
  return core->mgba->loadState(core->mgba, core->state);
}

bool cc_state_has_save_chip(const uint8_t *in, size_t len) {
  if (len != sizeof(struct GBASerializedState)) return false;
  // One byte in the state, where autodetect is -1.
  const uint8_t type = in[offsetof(struct GBASerializedState, savedata.type)];
  return type != (uint8_t)SAVEDATA_AUTODETECT && type != SAVEDATA_FORCE_NONE;
}

size_t cc_copy_save(cc_core *core, uint8_t *out, size_t max) {
  if (!core->loaded) return 0;
  const struct GBA *gba = core->mgba->board;
  // savedataClone answers 0 both for no save and for no memory, so ask for the size first.
  const size_t size = GBASavedataSize(&gba->memory.savedata);
  if (!size || size > max) return size;
  void *save = NULL;
  core->mgba->savedataClone(core->mgba, &save);
  if (!save) return SIZE_MAX;
  memcpy(out, save, size);
  free(save);
  return size;
}

bool cc_load_save(cc_core *core, const uint8_t *bytes, size_t len) {
  struct VFile *file = core->loaded && len ? VFileMemChunk(bytes, len) : NULL;
  return file && core->mgba->loadSave(core->mgba, file);
}

void cc_remove_save(cc_core *core) {
  // mGBA always answers false when there is no file to load.
  if (core->loaded) core->mgba->loadSave(core->mgba, NULL);
}

void cc_pin_clock(cc_core *core, int64_t unix_seconds) {
  core->mgba->rtc.override = RTC_FAKE_EPOCH;
  core->mgba->rtc.value = unix_seconds * 1000;
}

void cc_fit_save_chip_and_clock(cc_core *core, const char code[4]) {
  char section[] = "override.CODE";
  memcpy(section + sizeof("override.") - 1, code, 4);
  // This is the table mGBA reads. mCoreConfigSetOverrideValue writes to another one.
  struct Configuration *overrides = mCoreConfigGetOverrides(&core->mgba->config);
  ConfigurationSetValue(overrides, section, "savetype", "FLASH1M");
  ConfigurationSetValue(overrides, section, "hardware", "1");
}
