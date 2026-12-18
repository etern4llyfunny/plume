#pragma once

#include <gio/gdesktopappinfo.h>

typedef struct {
    char *filename;
    GDesktopAppInfo *app;
    gboolean system;
    gboolean enabled;
} PlumeStartup;

GPtrArray *plume_startup_entries(void);
gboolean plume_startup_create(const char *filename, const char *name, const char *command,
    gboolean terminal, GError **error);
gboolean plume_startup_toggle(const char *filename, gboolean system, gboolean enable, GError **error);
