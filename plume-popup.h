#pragma once

#include "plume-ui.h"

typedef enum {
    PLUME_APPS, PLUME_CLOCK, PLUME_STATUS, PLUME_CENTER
} PlumeAnchor;

void plume_popup_init(GtkWidget *window, GtkWidget *card, const char *name);
void plume_popup_place(GtkWidget *card, PlumeAnchor anchor);
