#pragma once

#include <glib.h>

typedef struct {
    gboolean is_image;
    char *data; /* UTF-8 text or a managed image path. */
} ClipItem;

gboolean plume_history_enabled(void);
GPtrArray *plume_history_read(void);
gboolean plume_history_store(gboolean image);
gboolean plume_history_remove(const ClipItem *item);
GBytes *plume_history_bytes(const ClipItem *item);
