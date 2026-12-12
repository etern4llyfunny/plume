#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
    GtkWidget *dnd_switch;
    GtkWidget *dnd_status;
    gboolean loading;
} CalState;

static char *run_capture(const char *const argv[]) {
    GError *err = NULL;
    GSubprocess *proc = g_subprocess_newv(argv,
        G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE, &err);
    if (!proc) {
        g_clear_error(&err);
        return g_strdup("");
    }
    char *out = NULL, *err_s = NULL;
    g_subprocess_communicate_utf8(proc, NULL, NULL, &out, &err_s, &err);
    g_clear_error(&err);
    g_free(err_s);
    g_object_unref(proc);
    return out ? out : g_strdup("");
}

static void ensure_dnd_config(void) {
    const char *rt = getenv("PLUME_RUNTIME");
    if (!rt || !*rt) return;
    char *path = g_build_filename(rt, "mako", "config", NULL);
    char *content = NULL;
    if (g_file_get_contents(path, &content, NULL, NULL) &&
        !strstr(content, "[mode=do-not-disturb]")) {
        char *updated = g_strconcat(content, "\n[mode=do-not-disturb]\ninvisible=1\n", NULL);
        g_file_set_contents(path, updated, -1, NULL);
        g_free(updated);
    }
    g_free(content);
    g_free(path);
    const char *const argv[] = { "makoctl", "reload", NULL };
    g_free(run_capture(argv));
}

static void refresh_dnd(CalState *st) {
    const char *const argv[] = { "makoctl", "mode", NULL };
    char *out = run_capture(argv);
    gboolean dnd = strstr(out, "do-not-disturb") != NULL;
    g_free(out);
    st->loading = TRUE;
    gtk_switch_set_active(GTK_SWITCH(st->dnd_switch), dnd);
    st->loading = FALSE;
    gtk_label_set_text(GTK_LABEL(st->dnd_status),
        dnd ? "Уведомления скрыты" : "Уведомления показываются");
}

static gboolean on_dnd_state_set(GtkSwitch *sw, gboolean state, gpointer data) {
    (void)sw;
    CalState *st = data;
    if (st->loading) return FALSE;
    ensure_dnd_config();
    const char *const argv[] = { "makoctl", "mode", state ? "-a" : "-r", "do-not-disturb", NULL };
    g_free(run_capture(argv));
    refresh_dnd(st);
    return FALSE;
}

static void on_dismiss_all(GtkButton *b, gpointer data) {
    (void)b; (void)data;
    const char *const argv[] = { "makoctl", "dismiss", "-a", NULL };
    g_free(run_capture(argv));
}

static void on_restore_last(GtkButton *b, gpointer data) {
    (void)b; (void)data;
    const char *const argv[] = { "makoctl", "restore", NULL };
    g_free(run_capture(argv));
}

static gboolean on_key_pressed(GtkEventControllerKey *ctrl, guint keyval,
    guint keycode, GdkModifierType mods, gpointer data) {
    (void)ctrl; (void)keycode; (void)mods;
    CalState *st = data;
    if (keyval == GDK_KEY_Escape) {
        gtk_window_close(GTK_WINDOW(st->win));
        return TRUE;
    }
    return FALSE;
}

static void on_backdrop(GtkGestureClick *g, int n, double x, double y, gpointer data) {
    (void)g; (void)n;
    CalState *st = data;
    graphene_rect_t b;
    if (gtk_widget_compute_bounds(st->card, st->win, &b)) {
        if (x >= b.origin.x && x <= b.origin.x + b.size.width &&
            y >= b.origin.y && y <= b.origin.y + b.size.height)
            return;
    }
    gtk_window_close(GTK_WINDOW(st->win));
}

static void position_popup(CalState *st) {
    char *path = g_build_filename(g_get_user_config_dir(), "plume", "panel.ini", NULL);
    char *content = NULL;
    char *pos = g_strdup("top");
    if (g_file_get_contents(path, &content, NULL, NULL)) {
        char **lines = g_strsplit(content, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            if (g_str_has_prefix(lines[i], "position=")) {
                const char *v = lines[i] + 9;
                if (g_str_equal(v, "top") || g_str_equal(v, "bottom") ||
                    g_str_equal(v, "left") || g_str_equal(v, "right")) {
                    g_free(pos);
                    pos = g_strdup(v);
                }
            }
        }
        g_strfreev(lines);
    }
    gboolean bottom = g_str_equal(pos, "bottom") || g_str_equal(pos, "left") || g_str_equal(pos, "right");
    gboolean left = g_str_equal(pos, "left");
    gtk_widget_set_halign(st->card, left ? GTK_ALIGN_START : GTK_ALIGN_END);
    gtk_widget_set_valign(st->card, bottom ? GTK_ALIGN_END : GTK_ALIGN_START);
    gtk_widget_set_margin_top(st->card, bottom ? 0 : 8);
    gtk_widget_set_margin_bottom(st->card, bottom ? 8 : 0);
    gtk_widget_set_margin_start(st->card, left ? 8 : 0);
    gtk_widget_set_margin_end(st->card, left ? 0 : 8);
    g_free(pos);
    g_free(content);
    g_free(path);
}

static void on_activate(GtkApplication *app, gpointer data) {
    CalState *st = data;
    if (st->win) {
        refresh_dnd(st);
        gtk_window_present(GTK_WINDOW(st->win));
        return;
    }

    gboolean light = FALSE;
    char accent[8] = "#2f7fe6";
    char *theme_path = g_build_filename(g_get_user_config_dir(), "plume", "theme.ini", NULL);
    char *theme = NULL;
    if (g_file_get_contents(theme_path, &theme, NULL, NULL)) {
        char **lines = g_strsplit(theme, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            if (g_str_equal(lines[i], "mode=light")) light = TRUE;
            if (g_str_has_prefix(lines[i], "accent=") &&
                strlen(lines[i] + 7) == 7 && lines[i][7] == '#')
                g_strlcpy(accent, lines[i] + 7, sizeof(accent));
        }
        g_strfreev(lines);
    }
    g_free(theme);
    g_free(theme_path);

    GtkCssProvider *css = gtk_css_provider_new();
    char *style = g_strdup_printf(
        "window.cal-popup { background: transparent; }"
        "box.cal-card { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 10px; padding: 14px; min-width: 310px;"
        " font-family: 'Onest', 'Sora', sans-serif; }"
        "label.cal-time { font-size: 24px; font-weight: 700; }"
        "label.cal-date { color: %s; font-size: 13px; }"
        "box.cal-section { background: %s; border: 1px solid %s;"
        " border-radius: 8px; padding: 10px 12px; }"
        "label.cal-title { font-weight: 700; }"
        "label.cal-muted { color: %s; font-size: 12px; }"
        "calendar { background: transparent; color: %s; border: none; }"
        "calendar grid label.day-number:selected { background: %s; color: #ffffff; border-radius: 6px; }"
        "button.cal-btn { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 6px; padding: 6px 10px; background-image: none; box-shadow: none; }"
        "button.cal-btn:hover { border-color: %s; }",
        light ? "#f3f5f9" : "#171a21",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#667185" : "#8b96a8",
        light ? "#e8ecf3" : "#1c212b",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#667185" : "#8b96a8",
        light ? "#171c26" : "#edf0f5",
        accent,
        light ? "#f3f5f9" : "#252b37",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        accent);
    gtk_css_provider_load_from_string(css, style);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(),
        GTK_STYLE_PROVIDER(css), GTK_STYLE_PROVIDER_PRIORITY_USER);
    g_object_unref(css);
    g_free(style);

    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "cal-popup");
    gtk_window_set_decorated(GTK_WINDOW(st->win), FALSE);
    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(GTK_WINDOW(st->win));
        gtk_layer_set_layer(GTK_WINDOW(st->win), GTK_LAYER_SHELL_LAYER_OVERLAY);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_TOP, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_LEFT, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_RIGHT, TRUE);
        gtk_layer_set_keyboard_mode(GTK_WINDOW(st->win),
            GTK_LAYER_SHELL_KEYBOARD_MODE_EXCLUSIVE);
    }

    GtkWidget *overlay = gtk_overlay_new();
    gtk_window_set_child(GTK_WINDOW(st->win), overlay);
    GtkWidget *backdrop = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_widget_set_hexpand(backdrop, TRUE);
    gtk_widget_set_vexpand(backdrop, TRUE);
    gtk_overlay_set_child(GTK_OVERLAY(overlay), backdrop);
    GtkGesture *outside = gtk_gesture_click_new();
    g_signal_connect(outside, "released", G_CALLBACK(on_backdrop), st);
    gtk_widget_add_controller(backdrop, GTK_EVENT_CONTROLLER(outside));

    st->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
    gtk_widget_add_css_class(st->card, "cal-card");
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), st->card);
    position_popup(st);

    GDateTime *now = g_date_time_new_now_local();
    char *time_s = g_date_time_format(now, "%H:%M");
    char *date_s = g_date_time_format(now, "%A, %e %B %Y");
    g_date_time_unref(now);

    GtkWidget *time_lbl = gtk_label_new(time_s);
    gtk_widget_add_css_class(time_lbl, "cal-time");
    gtk_label_set_xalign(GTK_LABEL(time_lbl), 0.0f);
    GtkWidget *date_lbl = gtk_label_new(date_s);
    gtk_widget_add_css_class(date_lbl, "cal-date");
    gtk_label_set_xalign(GTK_LABEL(date_lbl), 0.0f);
    g_free(time_s);
    g_free(date_s);
    gtk_box_append(GTK_BOX(st->card), time_lbl);
    gtk_box_append(GTK_BOX(st->card), date_lbl);

    GtkWidget *cal_sec = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_add_css_class(cal_sec, "cal-section");
    GtkWidget *cal = gtk_calendar_new();
    gtk_box_append(GTK_BOX(cal_sec), cal);
    gtk_box_append(GTK_BOX(st->card), cal_sec);

    GtkWidget *dnd_sec = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(dnd_sec, "cal-section");
    GtkWidget *dnd_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *dnd_txt = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_widget_set_hexpand(dnd_txt, TRUE);
    GtkWidget *dnd_title = gtk_label_new("Не беспокоить");
    gtk_widget_add_css_class(dnd_title, "cal-title");
    gtk_label_set_xalign(GTK_LABEL(dnd_title), 0.0f);
    st->dnd_status = gtk_label_new("Проверка…");
    gtk_widget_add_css_class(st->dnd_status, "cal-muted");
    gtk_label_set_xalign(GTK_LABEL(st->dnd_status), 0.0f);
    st->dnd_switch = gtk_switch_new();
    gtk_widget_set_valign(st->dnd_switch, GTK_ALIGN_CENTER);
    g_signal_connect(st->dnd_switch, "state-set", G_CALLBACK(on_dnd_state_set), st);
    gtk_box_append(GTK_BOX(dnd_txt), dnd_title);
    gtk_box_append(GTK_BOX(dnd_txt), st->dnd_status);
    gtk_box_append(GTK_BOX(dnd_row), dnd_txt);
    gtk_box_append(GTK_BOX(dnd_row), st->dnd_switch);
    gtk_box_append(GTK_BOX(dnd_sec), dnd_row);

    GtkWidget *notif_btns = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    GtkWidget *dismiss = gtk_button_new_with_label("Закрыть все");
    gtk_widget_add_css_class(dismiss, "cal-btn");
    gtk_widget_set_hexpand(dismiss, TRUE);
    g_signal_connect(dismiss, "clicked", G_CALLBACK(on_dismiss_all), st);
    GtkWidget *restore = gtk_button_new_with_label("Вернуть");
    gtk_widget_add_css_class(restore, "cal-btn");
    gtk_widget_set_hexpand(restore, TRUE);
    g_signal_connect(restore, "clicked", G_CALLBACK(on_restore_last), st);
    gtk_box_append(GTK_BOX(notif_btns), dismiss);
    gtk_box_append(GTK_BOX(notif_btns), restore);
    gtk_box_append(GTK_BOX(dnd_sec), notif_btns);
    gtk_box_append(GTK_BOX(st->card), dnd_sec);

    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(on_key_pressed), st);
    gtk_widget_add_controller(st->win, keys);

    refresh_dnd(st);
    gtk_window_present(GTK_WINDOW(st->win));
}

int main(int argc, char **argv) {
    CalState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Calendar", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    g_object_unref(app);
    return res;
}
