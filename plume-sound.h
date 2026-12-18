#pragma once
#include <glib.h>
#include <pulse/volume.h>

typedef struct PlumeSound PlumeSound;

typedef enum {
    PLUME_SOUND_READY,
    PLUME_SOUND_OFFLINE,
    PLUME_SOUND_FAILED
} PlumeSoundStatus;

typedef struct {
    char *name, *description;
    uint32_t index;
    pa_cvolume channels;
    int percent;
    gboolean muted, input;
} PlumeDevice;

typedef void (*PlumeSoundChanged)(PlumeSound *sound, PlumeSoundStatus state, gpointer data);

PlumeSound *plume_sound_new(PlumeSoundChanged changed, gpointer data);
void plume_sound_connect(PlumeSound *sound);
void plume_sound_free(PlumeSound *sound);
/* The device list and its entries are borrowed until the next status callback. */
const GPtrArray *plume_sound_devices(PlumeSound *sound, gboolean input);
const PlumeDevice *plume_sound_default(PlumeSound *sound, gboolean input);
gboolean plume_sound_select(PlumeSound *sound, const PlumeDevice *device);
gboolean plume_sound_volume(PlumeSound *sound, const PlumeDevice *device, int percent);
gboolean plume_sound_mute(PlumeSound *sound, const PlumeDevice *device, gboolean muted);
const char *plume_sound_icon(gboolean input, gboolean muted, int percent);
