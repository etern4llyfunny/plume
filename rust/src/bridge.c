#include <signal.h>
#include <unistd.h>
#include <gdk/gdk.h>
#include <gtk4-layer-shell.h>
#include "plume-mixer.h"
#include "plume-sound.h"
#include "plume-startup.h"
#include "plume-transfer.h"
#include "plume-ui.h"

void plume_desktop_layer_init(GtkWidget *window, GdkMonitor *monitor) {
    GtkWindow *win = GTK_WINDOW(window);
    gtk_window_set_decorated(win, FALSE);
    if (!gtk_layer_is_supported()) return;
    gtk_layer_init_for_window(win);
    gtk_layer_set_monitor(win, monitor);
    gtk_layer_set_layer(win, GTK_LAYER_SHELL_LAYER_BACKGROUND);
    gtk_layer_set_namespace(win, "plume-desktop");
    gtk_layer_set_anchor(win, GTK_LAYER_SHELL_EDGE_TOP, TRUE);
    gtk_layer_set_anchor(win, GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
    gtk_layer_set_anchor(win, GTK_LAYER_SHELL_EDGE_LEFT, TRUE);
    gtk_layer_set_anchor(win, GTK_LAYER_SHELL_EDGE_RIGHT, TRUE);
    gtk_layer_set_exclusive_zone(win, -1);
    gtk_layer_set_keyboard_mode(win, GTK_LAYER_SHELL_KEYBOARD_MODE_ON_DEMAND);
}

static void osd_empty_input(GtkWidget *widget, gpointer data) {
    (void)data;
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(widget));
    cairo_region_t *empty = cairo_region_create();
    gdk_surface_set_input_region(surface, empty);
    cairo_region_destroy(empty);
}

void plume_osd_layer_init(GtkWidget *window) {
    GtkWindow *win = GTK_WINDOW(window);
    g_signal_connect(window, "realize", G_CALLBACK(osd_empty_input), NULL);
    gtk_window_set_decorated(win, FALSE);
    if (!gtk_layer_is_supported()) return;
    gtk_layer_init_for_window(win);
    gtk_layer_set_namespace(win, "plume-osd");
    gtk_layer_set_layer(win, GTK_LAYER_SHELL_LAYER_OVERLAY);
    gtk_layer_set_anchor(win, GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
    gtk_layer_set_margin(win, GTK_LAYER_SHELL_EDGE_BOTTOM, 46);
    gtk_layer_set_keyboard_mode(win, GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
}

gboolean plume_sound_default_state(PlumeSound *sound, gboolean input,
                                   int *percent, gboolean *muted) {
    const PlumeDevice *device = plume_sound_default(sound, input);
    if (!device) return FALSE;
    *percent = device->percent;
    *muted = device->muted;
    return TRUE;
}

gboolean plume_sound_set_default_volume(PlumeSound *sound, gboolean input, int percent) {
    const PlumeDevice *device = plume_sound_default(sound, input);
    return device && plume_sound_volume(sound, device, percent);
}

gboolean plume_sound_set_default_mute(PlumeSound *sound, gboolean input, gboolean muted) {
    const PlumeDevice *device = plume_sound_default(sound, input);
    return device && plume_sound_mute(sound, device, muted);
}

GdkTexture *plume_thumbnail_texture(const char *path, int size) {
    g_autoptr(GdkPixbuf) raw = gdk_pixbuf_new_from_file_at_scale(path, size, size, TRUE, NULL);
    if (!raw) return NULL;
    g_autoptr(GdkPixbuf) oriented = gdk_pixbuf_apply_embedded_orientation(raw);
    return plume_texture_from_pixbuf(oriented ? oriented : raw);
}

typedef struct {
    void (*callback)(void *, goffset, goffset);
    void *data;
} TransferProgress;

static void transfer_progress_trampoline(goffset bytes, goffset total, gpointer data) {
    TransferProgress *ctx = data;
    ctx->callback(ctx->data, bytes, total);
}

gboolean plume_file_transfer_bridge(GFile *source, GFile *destination, gboolean move,
                                    GCancellable *cancel,
                                    void (*callback)(void *, goffset, goffset),
                                    void *data, GError **error) {
    TransferProgress ctx = { callback, data };
    return plume_file_transfer(source, destination, move, cancel,
                               callback ? transfer_progress_trampoline : NULL,
                               &ctx, error);
}

static void decode_texture_task(GTask *task, gpointer source, gpointer data, GCancellable *cancel) {
    (void)source;
    (void)cancel;
    GError *error = NULL;
    g_autoptr(GdkPixbuf) image = plume_load_image(data, &error);
    GdkTexture *texture = plume_texture_from_pixbuf(image);
    if (texture) {
        g_task_return_pointer(task, texture, g_object_unref);
    } else {
        if (!error) {
            error = g_error_new_literal(G_IO_ERROR, G_IO_ERROR_FAILED,
                "Не удалось декодировать изображение");
        }
        g_task_return_error(task, error);
    }
}

void plume_load_texture_async(const char *path, GObject *source,
                              GAsyncReadyCallback callback, gpointer user_data) {
    g_autoptr(GTask) task = g_task_new(source, NULL, callback, user_data);
    g_task_set_task_data(task, g_strdup(path), g_free);
    g_task_run_in_thread(task, decode_texture_task);
}

GdkTexture *plume_load_texture_finish(GAsyncResult *result, GError **error) {
    return g_task_propagate_pointer(G_TASK(result), error);
}

void plume_cmdline_printerr(GApplicationCommandLine *cmdline, const char *message) {
    g_application_command_line_printerr(cmdline, "%s", message);
}

void plume_startup_for_each(void (*visitor)(void *data, GAppInfo *app,
                                            const char *path, gboolean enabled),
                            void *data) {
    g_autoptr(GPtrArray) apps = plume_startup_entries();
    for (guint i = 0; i < apps->len; i++) {
        const PlumeStartup *entry = g_ptr_array_index(apps, i);
        visitor(data, G_APP_INFO(entry->app),
                g_desktop_app_info_get_filename(entry->app), entry->enabled);
    }
}

void plume_startup_list_for_each(void (*visitor)(void *data, const char *filename,
                                                 GAppInfo *app, gboolean system,
                                                 gboolean enabled),
                                 void *data) {
    g_autoptr(GPtrArray) apps = plume_startup_entries();
    for (guint i = 0; i < apps->len; i++) {
        const PlumeStartup *entry = g_ptr_array_index(apps, i);
        visitor(data, entry->filename, G_APP_INFO(entry->app),
                entry->system, entry->enabled);
    }
}

static void spawn_group_setup(gpointer data) {
    (void)data;
    setsid();
}

GSubprocess *plume_spawn_group(const char *const argv[], GError **error) {
    g_autoptr(GSubprocessLauncher) launcher = g_subprocess_launcher_new(
        G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE);
    g_subprocess_launcher_set_child_setup(launcher, spawn_group_setup, NULL, NULL);
    return g_subprocess_launcher_spawnv(launcher, argv, error);
}

void plume_kill_group(GSubprocess *process) {
    if (!process) return;
    const char *identifier = g_subprocess_get_identifier(process);
    if (identifier) {
        pid_t pid = (pid_t)g_ascii_strtoll(identifier, NULL, 10);
        if (pid > 1 && kill(-pid, SIGTERM) != 0)
            g_subprocess_send_signal(process, SIGTERM);
    }
}

void plume_list_box_tab_item(GtkWidget *list) {
#if GTK_CHECK_VERSION(4, 18, 0)
    gtk_list_box_set_tab_behavior(GTK_LIST_BOX(list), GTK_LIST_TAB_ITEM);
#else
    (void)list;
#endif
}
