#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
} ShotState;

static gboolean delayed_shot(gpointer data) {
    char *mode = data;
    char *cmd = g_strdup_printf("plume-screenshot %s", mode);
    char *argv[] = { "sh", "-c", cmd, NULL };
    g_spawn_async(NULL, argv, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, NULL, NULL);
    g_free(cmd);
    g_free(mode);
    return G_SOURCE_REMOVE;
}

static gboolean close_win_cb(gpointer data) {
    gtk_window_close(GTK_WINDOW(data));
    return G_SOURCE_REMOVE;
}

static void on_shot_btn(GtkButton *b, gpointer data) {
    ShotState *st = data;
    const char *mode = g_object_get_data(G_OBJECT(b), "mode");
    int delay = GPOINTER_TO_INT(g_object_get_data(G_OBJECT(b), "delay"));
    gtk_widget_set_visible(st->win, FALSE);
    if (delay > 0) {
        g_timeout_add_seconds((guint)delay, delayed_shot, g_strdup(mode));
        /* не закрываем сразу, пока не сработает таймер */
        g_timeout_add_seconds((guint)delay + 1, close_win_cb, st->win);
    } else {
        g_timeout_add(180, delayed_shot, g_strdup(mode));
        g_timeout_add(300, close_win_cb, st->win);
    }
}

static void on_open_dir(GtkButton *b, gpointer data) {
    (void)b;
    ShotState *st = data;
    char *argv[] = { "sh", "-c",
        "D=\"$(xdg-user-dir PICTURES 2>/dev/null || echo \"$HOME/Pictures\")/Screenshots\"; mkdir -p \"$D\"; exec plume-files \"$D\"",
        NULL };
    g_spawn_async(NULL, argv, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, NULL, NULL);
    gtk_window_close(GTK_WINDOW(st->win));
}

static gboolean on_key(GtkEventControllerKey *c, guint kv, guint kc,
    GdkModifierType m, gpointer data) {
    (void)c; (void)kc; (void)m;
    if (kv == GDK_KEY_Escape) {
        gtk_window_close(GTK_WINDOW(((ShotState *)data)->win));
        return TRUE;
    }
    return FALSE;
}

static void on_backdrop(GtkGestureClick *g, int n, double x, double y, gpointer data) {
    (void)g; (void)n;
    ShotState *st = data;
    graphene_rect_t b;
    if (gtk_widget_compute_bounds(st->card, st->win, &b)) {
        if (x >= b.origin.x && x <= b.origin.x + b.size.width &&
            y >= b.origin.y && y <= b.origin.y + b.size.height)
            return;
    }
    gtk_window_close(GTK_WINDOW(st->win));
}

static GtkWidget *make_btn(const char *label, const char *mode, int delay, ShotState *st) {
    GtkWidget *b = gtk_button_new_with_label(label);
    gtk_widget_add_css_class(b, "shot-btn");
    g_object_set_data(G_OBJECT(b), "mode", (gpointer)mode);
    g_object_set_data(G_OBJECT(b), "delay", GINT_TO_POINTER(delay));
    g_signal_connect(b, "clicked", G_CALLBACK(on_shot_btn), st);
    return b;
}

static void on_activate(GtkApplication *app, gpointer data) {
    ShotState *st = data;
    if (st->win) { gtk_window_present(GTK_WINDOW(st->win)); return; }

    gboolean light = FALSE;
    char accent[8] = "#2f7fe6";
    char *tp = g_build_filename(g_get_user_config_dir(), "plume", "theme.ini", NULL);
    char *tc = NULL;
    if (g_file_get_contents(tp, &tc, NULL, NULL)) {
        char **lines = g_strsplit(tc, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            if (g_str_equal(lines[i], "mode=light")) light = TRUE;
            if (g_str_has_prefix(lines[i], "accent=") &&
                strlen(lines[i] + 7) == 7 && lines[i][7] == '#')
                g_strlcpy(accent, lines[i] + 7, sizeof(accent));
        }
        g_strfreev(lines);
        g_free(tc);
    }
    g_free(tp);

    GtkCssProvider *css = gtk_css_provider_new();
    char *style = g_strdup_printf(
        "window.shot-win { background: transparent; }"
        "box.shot-card { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 12px; padding: 16px; min-width: 320px;"
        " font-family: 'Onest', 'Sora', sans-serif; }"
        "label.shot-title { font-size: 16px; font-weight: 700; }"
        "button.shot-btn { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 8px; padding: 10px 14px; background-image: none; box-shadow: none; }"
        "button.shot-btn:hover { border-color: %s; background: %s; }",
        light ? "#f3f5f9" : "#171a21",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#e8ecf3" : "#1c212b",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#252b37",
        accent,
        light ? "#dce2ec" : "#252b37");
    gtk_css_provider_load_from_string(css, style);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(),
        GTK_STYLE_PROVIDER(css), GTK_STYLE_PROVIDER_PRIORITY_USER);
    g_object_unref(css);
    g_free(style);

    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "shot-win");
    gtk_window_set_decorated(GTK_WINDOW(st->win), FALSE);
    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(GTK_WINDOW(st->win));
        gtk_layer_set_layer(GTK_WINDOW(st->win), GTK_LAYER_SHELL_LAYER_OVERLAY);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_TOP, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_LEFT, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_RIGHT, TRUE);
        gtk_layer_set_keyboard_mode(GTK_WINDOW(st->win), GTK_LAYER_SHELL_KEYBOARD_MODE_EXCLUSIVE);
    }

    GtkWidget *overlay = gtk_overlay_new();
    gtk_window_set_child(GTK_WINDOW(st->win), overlay);
    GtkWidget *bg = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_widget_set_hexpand(bg, TRUE);
    gtk_widget_set_vexpand(bg, TRUE);
    gtk_overlay_set_child(GTK_OVERLAY(overlay), bg);
    GtkGesture *outside = gtk_gesture_click_new();
    g_signal_connect(outside, "released", G_CALLBACK(on_backdrop), st);
    gtk_widget_add_controller(bg, GTK_EVENT_CONTROLLER(outside));

    st->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
    gtk_widget_add_css_class(st->card, "shot-card");
    gtk_widget_set_halign(st->card, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(st->card, GTK_ALIGN_CENTER);
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), st->card);

    GtkWidget *title = gtk_label_new("Снимок экрана");
    gtk_widget_add_css_class(title, "shot-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_box_append(GTK_BOX(st->card), title);

    gtk_box_append(GTK_BOX(st->card), make_btn("󰍹   Весь экран", "full", 0, st));
    gtk_box_append(GTK_BOX(st->card), make_btn("󰩭   Выбрать область", "area", 0, st));
    gtk_box_append(GTK_BOX(st->card), make_btn("󰔛   Весь экран (таймер 3 с)", "full", 3, st));
    gtk_box_append(GTK_BOX(st->card), make_btn("󰔛   Весь экран (таймер 5 с)", "full", 5, st));

    GtkWidget *folder = gtk_button_new_with_label("󰉋   Открыть папку Screenshots");
    gtk_widget_add_css_class(folder, "shot-btn");
    g_signal_connect(folder, "clicked", G_CALLBACK(on_open_dir), st);
    gtk_box_append(GTK_BOX(st->card), folder);

    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(on_key), st);
    gtk_widget_add_controller(st->win, keys);
    gtk_window_present(GTK_WINDOW(st->win));
}

int main(int argc, char **argv) {
    ShotState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.ScreenshotUI", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    g_object_unref(app);
    return res;
}
