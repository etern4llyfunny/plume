#pragma once
#include "plume-ui.h"

typedef enum {
    PLUME_MIXER_SETTINGS,
    PLUME_MIXER_POPUP,
    PLUME_MIXER_LEVEL
} PlumeMixerView;

GtkWidget *plume_mixer_new(PlumeMixerView view);
GtkWidget *plume_brightness_new(gboolean compact);
int plume_brightness_percent(const char *output);
