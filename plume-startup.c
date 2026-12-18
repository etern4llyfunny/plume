#include "plume-startup.h"
#include <errno.h>
#include <string.h>

#define GROUP G_KEY_FILE_DESKTOP_GROUP
#define ENABLED "X-GNOME-Autostart-enabled"
#define MASK "[Desktop Entry]\nType=Application\nHidden=true\n"

static void free_entry(gpointer data) {
    PlumeStartup *entry = data;
    g_free(entry->filename);
    g_object_unref(entry->app);
    g_free(entry);
}

static int compare_entries(gconstpointer a, gconstpointer b) {
    const PlumeStartup *left = *(PlumeStartup *const *)a;
    const PlumeStartup *right = *(PlumeStartup *const *)b;
    return g_utf8_collate(g_app_info_get_display_name(G_APP_INFO(left->app)),
        g_app_info_get_display_name(G_APP_INFO(right->app)));
}

static gboolean is_enabled(GDesktopAppInfo *app) {
    if (g_desktop_app_info_get_is_hidden(app)) return FALSE;
    return !g_desktop_app_info_has_key(app, ENABLED) ||
        g_desktop_app_info_get_boolean(app, ENABLED);
}

static void collect(GHashTable *entries, GHashTable *seen, const char *base, gboolean system) {
    g_autofree char *dir = g_build_filename(base, "autostart", NULL);
    g_autoptr(GDir) directory = g_dir_open(dir, 0, NULL);
    if (!directory) return;
    const char *filename;
    while ((filename = g_dir_read_name(directory))) {
        if (!g_str_has_suffix(filename, ".desktop")) continue;
        g_autofree char *path = g_build_filename(dir, filename, NULL);
        if (!g_file_test(path, G_FILE_TEST_IS_REGULAR)) continue;
        if (system && !g_hash_table_add(seen, g_strdup(filename))) continue;

        /* A user entry masks the system file even if invalid or not for Plume.
         * A minimal Hidden override can be restored from the system entry. */
        if (!system) {
            PlumeStartup *existing = g_hash_table_lookup(entries, filename);
            if (existing) {
                g_autofree char *contents = NULL;
                if (g_file_get_contents(path, &contents, NULL, NULL) &&
                    g_str_equal(contents, MASK)) {
                    existing->enabled = FALSE;
                    continue;
                }
                g_hash_table_remove(entries, filename);
            }
        }
        g_autoptr(GDesktopAppInfo) app = g_desktop_app_info_new_from_filename(path);
        if (!app || !g_desktop_app_info_get_show_in(app, NULL)) continue;
        gboolean enabled = is_enabled(app);
        if (system && !enabled) continue;
        const char *exec = g_app_info_get_executable(G_APP_INFO(app));
        if (exec && g_str_has_suffix(exec, "polkit-gnome-authentication-agent-1")) continue;
        PlumeStartup *entry = g_new0(PlumeStartup, 1);
        entry->filename = g_strdup(filename);
        entry->app = g_steal_pointer(&app);
        entry->system = system;
        entry->enabled = enabled;
        g_hash_table_insert(entries, entry->filename, entry);
    }
}

GPtrArray *plume_startup_entries(void) {
    g_autoptr(GHashTable) entries = g_hash_table_new_full(g_str_hash, g_str_equal, NULL, free_entry);
    g_autoptr(GHashTable) seen = g_hash_table_new_full(g_str_hash, g_str_equal, g_free, NULL);
    for (const char *const *base = g_get_system_config_dirs(); *base; base++)
        collect(entries, seen, *base, TRUE);
    collect(entries, NULL, g_get_user_config_dir(), FALSE);

    GPtrArray *list = g_ptr_array_new_with_free_func(free_entry);
    GHashTableIter iter;
    gpointer value;
    g_hash_table_iter_init(&iter, entries);
    while (g_hash_table_iter_next(&iter, NULL, &value)) {
        g_ptr_array_add(list, value);
        g_hash_table_iter_steal(&iter);
    }
    g_ptr_array_sort(list, compare_entries);
    return list;
}

static GFile *user_file(const char *filename, GError **error) {
    if (!g_str_has_suffix(filename, ".desktop") || strchr(filename, '/')) {
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_INVALID_FILENAME, "Некорректное имя файла");
        return NULL;
    }
    g_autofree char *dir = g_build_filename(g_get_user_config_dir(), "autostart", NULL);
    if (g_mkdir_with_parents(dir, 0700) < 0) {
        g_set_error_literal(error, G_FILE_ERROR, g_file_error_from_errno(errno), g_strerror(errno));
        return NULL;
    }
    return g_file_new_build_filename(dir, filename, NULL);
}

static gboolean create_new(GFile *file, const char *body, GError **error) {
    g_autoptr(GFileOutputStream) stream = g_file_create(file, G_FILE_CREATE_PRIVATE, NULL, error);
    if (!stream) return FALSE;
    if (!g_output_stream_write_all(G_OUTPUT_STREAM(stream), body, strlen(body), NULL, NULL, error) ||
        !g_output_stream_close(G_OUTPUT_STREAM(stream), NULL, error)) {
        g_file_delete(file, NULL, NULL);
        return FALSE;
    }
    return TRUE;
}

gboolean plume_startup_create(const char *filename, const char *name, const char *command,
    gboolean terminal, GError **error) {
    g_autoptr(GFile) file = user_file(filename, error);
    if (!file) return FALSE;
    g_autoptr(GKeyFile) key = g_key_file_new();
    g_key_file_set_string(key, GROUP, "Type", "Application");
    g_key_file_set_string(key, GROUP, "Name", name);
    g_key_file_set_string(key, GROUP, "Exec", command);
    g_key_file_set_string(key, GROUP, "OnlyShowIn", "Plume;");
    g_key_file_set_boolean(key, GROUP, "Terminal", terminal);
    g_autoptr(GDesktopAppInfo) info = g_desktop_app_info_new_from_keyfile(key);
    if (!info) {
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_INVALID_ARGUMENT,
            "Проверь команду и путь к приложению.");
        return FALSE;
    }
    g_autofree char *body = g_key_file_to_data(key, NULL, NULL);
    return create_new(file, body, error);
}

gboolean plume_startup_toggle(const char *filename, gboolean system, gboolean enable, GError **error) {
    g_autoptr(GFile) file = user_file(filename, error);
    if (!file) return FALSE;
    if (system && !enable) return create_new(file, MASK, error);

    g_autofree char *contents = NULL;
    g_autofree char *etag = NULL;
    gsize size = 0;
    if (!g_file_load_contents(file, NULL, &contents, &size, &etag, error)) return FALSE;
    if (system) {
        if (size == strlen(MASK) && g_str_equal(contents, MASK))
            return g_file_delete(file, NULL, error);
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_WRONG_ETAG,
            "Настройки автозапуска уже изменились.");
        return FALSE;
    }
    g_autoptr(GKeyFile) key = g_key_file_new();
    if (!g_key_file_load_from_data(key, contents, size,
            G_KEY_FILE_KEEP_COMMENTS | G_KEY_FILE_KEEP_TRANSLATIONS, error)) return FALSE;
    g_key_file_set_boolean(key, GROUP, "Hidden", !enable);
    if (g_key_file_has_key(key, GROUP, ENABLED, NULL))
        g_key_file_set_boolean(key, GROUP, ENABLED, enable);
    g_autofree char *body = g_key_file_to_data(key, &size, NULL);
    return g_file_replace_contents(file, body, size, etag, FALSE,
        G_FILE_CREATE_PRIVATE | G_FILE_CREATE_REPLACE_DESTINATION, NULL, NULL, error);
}
