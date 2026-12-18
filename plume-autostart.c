#include "plume-startup.h"
#include <string.h>

static void start_entry(PlumeStartup *entry, gboolean dry_run) {
    if (!entry->enabled) return;
    const char *path = g_desktop_app_info_get_filename(entry->app);
    if (dry_run) {
        g_print("%s\n", path);
        return;
    }

    g_autoptr(GError) error = NULL;
    if (!g_app_info_launch(G_APP_INFO(entry->app), NULL, NULL, &error))
        g_warning("Автозапуск %s: %s", path, error->message);
}

int main(int argc, char **argv) {
    gboolean dry_run = argc == 2 && strcmp(argv[1], "--dry-run") == 0;
    if (argc > 1 && !dry_run) return 2;
    if (!dry_run && g_strcmp0(g_getenv("PLUME_NESTED"), "1") == 0) return 0;
    g_autoptr(GPtrArray) apps = plume_startup_entries();
    for (guint i = 0; i < apps->len; i++)
        start_entry(g_ptr_array_index(apps, i), dry_run);
    return 0;
}
