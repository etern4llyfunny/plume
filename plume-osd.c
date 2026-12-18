#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include "plume-ui.h"
#include "plume-mixer.h"
#include "plume-sound.h"

typedef enum {
    VOLUME = 1, LOUDER, QUIETER, MUTE, MIC, MIC_MUTE,
    BRIGHTNESS, LIGHTER, DARKER, CAPS_ON, CAPS_OFF
} Command;

typedef enum { IDLE, READING, SETTING, BACKLIGHT } Phase;

typedef struct {
    GtkWidget *win, *icon, *title_lbl, *bar, *val_lbl;
    PlumeSound *sound;
    Phase phase;
    Command command;
    GQueue pending;
    guint hide_timer, watchdog, next;
} OsdState;

static gboolean next_command(gpointer data);

static gboolean hide_cb(gpointer data) {
    OsdState *st = data;
    st->hide_timer = 0;
    if (st->win) {
        gtk_window_destroy(GTK_WINDOW(st->win));
        st->win = NULL;
    }
    return G_SOURCE_REMOVE;
}

static void show_osd(OsdState *st, const char *icon, const char *title, int percent,
    const char *state) {
    g_clear_handle_id(&st->watchdog, g_source_remove);
    st->phase = IDLE;
    gtk_image_set_from_icon_name(GTK_IMAGE(st->icon), icon);
    gtk_label_set_text(GTK_LABEL(st->title_lbl), title);
    char text[16];
    g_snprintf(text, sizeof(text), "%d%%", percent);
    gtk_label_set_text(GTK_LABEL(st->val_lbl), state ? state : text);
    gtk_widget_set_visible(st->val_lbl, !state || *state);
    gtk_widget_set_visible(st->bar, percent >= 0);
    if (percent >= 0)
        gtk_progress_bar_set_fraction(GTK_PROGRESS_BAR(st->bar), MIN(percent / 100.0, 1.0));
    gtk_widget_set_visible(st->win, TRUE);
    if (g_queue_is_empty(&st->pending))
        st->hide_timer = g_timeout_add(1450, hide_cb, st);
    else
        st->next = g_idle_add(next_command, st);
}

static void transparent_input(GtkWidget *widget, gpointer data) {
    (void)data;
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(widget));
    cairo_region_t *empty = cairo_region_create();
    gdk_surface_set_input_region(surface, empty);
    cairo_region_destroy(empty);
}

static void build_window(GtkApplication *app, OsdState *st) {
    if (st->win) return;

    plume_style_install(app);
    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "plume-overlay");
    g_signal_connect(st->win, "realize", G_CALLBACK(transparent_input), NULL);
    gtk_window_set_decorated(GTK_WINDOW(st->win), FALSE);
    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(GTK_WINDOW(st->win));
        gtk_layer_set_namespace(GTK_WINDOW(st->win), "plume-osd");
        gtk_layer_set_layer(GTK_WINDOW(st->win), GTK_LAYER_SHELL_LAYER_OVERLAY);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_margin(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_BOTTOM, 46);
        gtk_layer_set_keyboard_mode(GTK_WINDOW(st->win), GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    }

    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(card, "plume-surface");
    gtk_widget_add_css_class(card, "osd-card");
    GtkWidget *top = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    st->icon = gtk_image_new();
    gtk_image_set_pixel_size(GTK_IMAGE(st->icon), 22);
    st->title_lbl = plume_label(NULL, "plume-title");
    gtk_widget_set_hexpand(st->title_lbl, TRUE);
    st->val_lbl = gtk_label_new(NULL);
    gtk_widget_add_css_class(st->val_lbl, "osd-val");
    gtk_label_set_xalign(GTK_LABEL(st->val_lbl), 1.0f);
    gtk_box_append(GTK_BOX(top), st->icon);
    gtk_box_append(GTK_BOX(top), st->title_lbl);
    gtk_box_append(GTK_BOX(top), st->val_lbl);

    st->bar = gtk_progress_bar_new();
    gtk_widget_add_css_class(st->bar, "osd-bar");
    gtk_box_append(GTK_BOX(card), top);
    gtk_box_append(GTK_BOX(card), st->bar);
    gtk_window_set_child(GTK_WINDOW(st->win), card);
}

static void brightness(const char *output, gpointer data) {
    OsdState *st = data;
    int percent = plume_brightness_percent(output);
    if (percent < 0)
        show_osd(st, "display-brightness-symbolic", "Подсветка недоступна", -1, "");
    else
        show_osd(st, "display-brightness-symbolic", "Яркость экрана", percent, NULL);
}

static gboolean audio_timeout(gpointer data) {
    OsdState *st = data;
    st->watchdog = 0;
    show_osd(st, "audio-volume-muted-symbolic", "Служба звука не отвечает", -1, "");
    return G_SOURCE_REMOVE;
}

static void audio_updated(PlumeSound *sound, PlumeSoundStatus status, gpointer data) {
    OsdState *st = data;
    if (st->phase != READING && st->phase != SETTING) return;
    gboolean mic = st->command == MIC || st->command == MIC_MUTE;
    const PlumeDevice *device = plume_sound_default(sound, mic);
    if (status != PLUME_SOUND_READY || !device) {
        show_osd(st, plume_sound_icon(mic, TRUE, 0),
            mic ? "Микрофон недоступен" : "Звук недоступен", -1, "");
        return;
    }
    if (st->phase == READING && st->command != VOLUME && st->command != MIC) {
        st->phase = SETTING;
        gboolean ok;
        if (st->command == MUTE || st->command == MIC_MUTE) {
            ok = plume_sound_mute(sound, device, !device->muted);
        } else {
            /* Hardware keys never enable software amplification. */
            int value = st->command == LOUDER ? MIN(100, device->percent + 5) : MAX(0, device->percent - 5);
            if (st->command == LOUDER && device->percent > 100) value = device->percent;
            ok = plume_sound_volume(sound, device, value);
        }
        if (!ok) show_osd(st, "dialog-error-symbolic", "Не удалось изменить звук", -1, "");
        return;
    }
    const char *icon = plume_sound_icon(mic, device->muted, device->percent);
    if (mic) show_osd(st, icon, "Микрофон", -1, device->muted ? "Выключен" : "Включён");
    else show_osd(st, icon, device->muted ? "Звук выключен" : "Громкость", device->percent, NULL);
}

static gboolean next_command(gpointer data) {
    OsdState *st = data;
    st->next = 0;
    st->command = GPOINTER_TO_INT(g_queue_pop_head(&st->pending));
    if (st->command == CAPS_ON || st->command == CAPS_OFF) {
        show_osd(st, "input-keyboard-symbolic", "Caps Lock", -1,
            st->command == CAPS_ON ? "Включён" : "Выключен");
    } else if (st->command >= BRIGHTNESS) {
        st->phase = BACKLIGHT;
        const char *delta = st->command == LIGHTER ? "+5%" : "5%-";
        const char *argv[] = { "brightnessctl", "-c", "backlight", "-m",
            st->command == BRIGHTNESS ? NULL : "set", delta, NULL };
        plume_query(st->win, argv, brightness, st);
    } else {
        st->phase = READING;
        st->watchdog = g_timeout_add_seconds(5, audio_timeout, st);
        if (!st->sound) st->sound = plume_sound_new(audio_updated, st);
        plume_sound_connect(st->sound);
    }
    return G_SOURCE_REMOVE;
}

static Command parse_command(const char *kind, const char *action) {
    static const struct { const char *kind, *action; Command command; } commands[] = {
        { "volume", "", VOLUME }, { "volume", "up", LOUDER },
        { "volume", "down", QUIETER }, { "volume", "mute", MUTE },
        { "mic", "", MIC }, { "mic", "toggle", MIC_MUTE },
        { "brightness", "", BRIGHTNESS }, { "brightness", "up", LIGHTER },
        { "brightness", "down", DARKER },
        { "caps", "on", CAPS_ON }, { "caps", "off", CAPS_OFF }
    };
    for (guint i = 0; i < G_N_ELEMENTS(commands); i++)
        if (g_str_equal(kind, commands[i].kind) && g_str_equal(action, commands[i].action))
            return commands[i].command;
    return 0;
}

static int on_command_line(GApplication *app, GApplicationCommandLine *cmdline,
    gpointer data) {
    OsdState *st = data;
    int argc = 0;
    char **argv = g_application_command_line_get_arguments(cmdline, &argc);
    const char *kind = argc > 1 ? argv[1] : "volume";
    const char *action = argc > 2 ? argv[2] : "";

    Command command = argc <= 3 ? parse_command(kind, action) : 0;
    g_strfreev(argv);
    if (!command) {
        g_application_command_line_printerr(cmdline,
            "plume-osd volume [up|down|mute] | mic [toggle] | brightness [up|down] | caps on|off\n");
        return 2;
    }
    build_window(GTK_APPLICATION(app), st);
    g_clear_handle_id(&st->hide_timer, g_source_remove);
    if (g_queue_get_length(&st->pending) < 24)
        g_queue_push_tail(&st->pending, GINT_TO_POINTER(command));
    if (st->phase == IDLE && !st->next) next_command(st);
    return 0;
}

int main(int argc, char **argv) {
    OsdState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Osd",
        G_APPLICATION_HANDLES_COMMAND_LINE);
    g_application_set_inactivity_timeout(G_APPLICATION(app), 3000);
    g_signal_connect(app, "command-line", G_CALLBACK(on_command_line), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    g_clear_handle_id(&st.hide_timer, g_source_remove);
    g_clear_handle_id(&st.watchdog, g_source_remove);
    g_clear_handle_id(&st.next, g_source_remove);
    g_queue_clear(&st.pending);
    plume_sound_free(st.sound);
    g_object_unref(app);
    return res;
}
