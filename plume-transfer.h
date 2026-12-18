#pragma once

#include <gio/gio.h>

/* The destination must be a new path. Progress is for the current file and
 * runs in the caller's thread. */
gboolean plume_file_transfer(GFile *source, GFile *destination, gboolean move,
    GCancellable *cancel, GFileProgressCallback progress, gpointer data, GError **error);
