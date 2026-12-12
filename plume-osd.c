#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    GtkWidget *win;
    GtkWidget *icon_lbl;
    GtkWidget *title_lbl;
    GtkWidget *bar;
    GtkWidget *val_lbl;
    guint hide_timer;
} OsdState;

static char *run_capture(const char *const argv[], gboolean *ok_out) {
    if (ok_out) *ok_out = FALSE;
    GError *err = NULL;
    GSubprocessLauncher *l = g_subprocess_launcher_new(
        G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE);
    g_subprocess_launcher_setenv(l, "LC_ALL", "C", TRUE);
    GSubprocess *p = g_subprocess_launcher_spawnv(l, argv, &err);
    g_object_unref(l);
    if (!p) {
        g_clear_error(&err);
        return NULL;
    }
    char *out = NULL, *err_s = NULL;
    gboolean ok = g_subprocess_communicate_utf8(p, NULL, NULL, &out, &err_s, &err)
        && g_subprocess_get_successful(p);
    if (ok_out) *ok_out = ok;
    g_free(err_s);
    g_clear_error(&err);
    g_object_unref(p);
    return out;
}

static int query_volume(gboolean *muted_out) {
    if (muted_out) *muted_out = FALSE;
    const char *const m_argv[] = { "pactl", "get-sink-mute", "@DEFAULT_SINK@", NULL };
    char *m = run_capture(m_argv, NULL);
    if (m && strstr(m, "yes")) {
        if (muted_out) *muted_out = TRUE;
    }
    g_free(m);

    const char *const v_argv[] = { "pactl", "get-sink-volume", "@DEFAULT_SINK@", NULL };
    char *v = run_capture(v_argv, NULL);
    int pct = 0;
    if (v) {
        char *p = strchr(v, '%');
        if (p) {
            while (p > v && g_ascii_isdigit(*(p - 1))) p--;
            pct = atoi(p);
        }
        g_free(v);
    }
    return CLAMP(pct, 0, 150);
}

static gboolean query_mic_muted(void) {
    const char *const argv[] = { "pactl", "get-source-mute", "@DEFAULT_SOURCE@", NULL };
    char *m = run_capture(argv, NULL);
    gboolean muted = m && strstr(m, "yes") != NULL;
    g_free(m);
    return muted;
}

static int query_brightness(gboolean *has_bl) {
    if (has_bl) *has_bl = FALSE;
    const char *const argv[] = { "brightnessctl", "-m", NULL };
    gboolean ok = FALSE;
    char *out = run_capture(argv, &ok);
    if (!ok || !out || !*out) {
        g_free(out);
        return 0;
    }
    if (has_bl) *has_bl = TRUE;
    int pct = 0;
    char **parts = g_strsplit(out, ",", -1);
    if (parts[0] && parts[1] && parts[2] && parts[3]) {
        pct = atoi(parts[3]);
    }
    g_strfreev(parts);
    g_free(out);
    return CLAMP(pct, 0, 100);
}

static gboolean hide_cb(gpointer data) {
    OsdState *st = data;
    st->hide_timer = 0;
    if (st->win) gtk_widget_set_visible(st->win, FALSE);
    return G_SOURCE_REMOVE;
}

static void show_osd(OsdState *st, const char *icon, const char *title,
    double frac, const char *val_text, gboolean show_bar) {
    gtk_label_set_text(GTK_LABEL(st->icon_lbl), icon);
    gtk_label_set_text(GTK_LABEL(st->title_lbl), title);
    gtk_label_set_text(GTK_LABEL(st->val_lbl), val_text ? val_text : "");
    gtk_widget_set_visible(st->bar, show_bar);
    if (show_bar) gtk_progress_bar_set_fraction(GTK_PROGRESS_BAR(st->bar), CLAMP(frac, 0.0, 1.0));

    gtk_widget_set_visible(st->win, TRUE);
    gtk_window_present(GTK_WINDOW(st->win));
    if (st->hide_timer) g_source_remove(st->hide_timer);
    st->hide_timer = g_timeout_add(1500, hide_cb, st);
}

static void build_window(GtkApplication *app, OsdState *st) {
    if (st->win) return;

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
        "window.osd-win { background: transparent; }"
        "box.osd-card { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 12px; padding: 12px 18px; min-width: 260px;"
        " font-family: 'Onest', 'JetBrainsMono Nerd Font', 'Symbols Nerd Font', sans-serif; }"
        "label.osd-icon { font-size: 20px; color: %s; min-width: 24px; }"
        "label.osd-title { font-size: 13px; font-weight: 600; }"
        "label.osd-val { font-size: 13px; font-weight: 700; min-width: 40px; }"
        "progressbar.osd-bar trough { min-height: 6px; border-radius: 4px; background: %s; }"
        "progressbar.osd-bar progress { min-height: 6px; border-radius: 4px; background: %s; }",
        light ? "#f3f5f9ee" : "#171a21ee",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        accent,
        light ? "#cdd5e2" : "#252b37",
        accent);
    gtk_css_provider_load_from_string(css, style);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(),
        GTK_STYLE_PROVIDER(css), GTK_STYLE_PROVIDER_PRIORITY_USER);
    g_object_unref(css);
    g_free(style);

    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "osd-win");
    gtk_window_set_decorated(GTK_WINDOW(st->win), FALSE);
    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(GTK_WINDOW(st->win));
        gtk_layer_set_layer(GTK_WINDOW(st->win), GTK_LAYER_SHELL_LAYER_OVERLAY);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_margin(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_BOTTOM, 68);
        gtk_layer_set_keyboard_mode(GTK_WINDOW(st->win), GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    }

    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(card, "osd-card");
    GtkWidget *top = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    st->icon_lbl = gtk_label_new("󰕾");
    gtk_widget_add_css_class(st->icon_lbl, "osd-icon");
    st->title_lbl = gtk_label_new("Громкость");
    gtk_widget_add_css_class(st->title_lbl, "osd-title");
    gtk_label_set_xalign(GTK_LABEL(st->title_lbl), 0.0f);
    gtk_widget_set_hexpand(st->title_lbl, TRUE);
    st->val_lbl = gtk_label_new("50%");
    gtk_widget_add_css_class(st->val_lbl, "osd-val");
    gtk_label_set_xalign(GTK_LABEL(st->val_lbl), 1.0f);
    gtk_box_append(GTK_BOX(top), st->icon_lbl);
    gtk_box_append(GTK_BOX(top), st->title_lbl);
    gtk_box_append(GTK_BOX(top), st->val_lbl);

    st->bar = gtk_progress_bar_new();
    gtk_widget_add_css_class(st->bar, "osd-bar");
    gtk_box_append(GTK_BOX(card), top);
    gtk_box_append(GTK_BOX(card), st->bar);
    gtk_window_set_child(GTK_WINDOW(st->win), card);
}

static int on_command_line(GApplication *app, GApplicationCommandLine *cmdline,
    gpointer data) {
    OsdState *st = data;
    build_window(GTK_APPLICATION(app), st);

    int argc = 0;
    char **argv = g_application_command_line_get_arguments(cmdline, &argc);
    const char *kind = argc > 1 ? argv[1] : "volume";
    const char *action = argc > 2 ? argv[2] : "";

    if (g_strcmp0(kind, "volume") == 0) {
        if (g_strcmp0(action, "up") == 0) {
            const char *const c[] = { "pactl", "set-sink-volume", "@DEFAULT_SINK@", "+5%", NULL };
            g_free(run_capture(c, NULL));
        } else if (g_strcmp0(action, "down") == 0) {
            const char *const c[] = { "pactl", "set-sink-volume", "@DEFAULT_SINK@", "-5%", NULL };
            g_free(run_capture(c, NULL));
        } else if (g_strcmp0(action, "mute") == 0) {
            const char *const c[] = { "pactl", "set-sink-mute", "@DEFAULT_SINK@", "toggle", NULL };
            g_free(run_capture(c, NULL));
        }
        gboolean muted = FALSE;
        int pct = query_volume(&muted);
        char buf[16];
        g_snprintf(buf, sizeof(buf), muted ? "Выкл" : "%d%%", pct);
        const char *ico = muted ? "󰖁" : (pct < 35 ? "󰕿" : (pct < 70 ? "󰖀" : "󰕾"));
        show_osd(st, ico, muted ? "Звук выключен" : "Громкость",
            muted ? 0.0 : (double)pct / 100.0, buf, TRUE);
    } else if (g_strcmp0(kind, "brightness") == 0) {
        if (g_strcmp0(action, "up") == 0) {
            const char *const c[] = { "brightnessctl", "set", "+5%", NULL };
            g_free(run_capture(c, NULL));
        } else if (g_strcmp0(action, "down") == 0) {
            const char *const c[] = { "brightnessctl", "set", "5%-", NULL };
            g_free(run_capture(c, NULL));
        }
        gboolean has_bl = FALSE;
        int pct = query_brightness(&has_bl);
        if (has_bl) {
            char buf[16];
            g_snprintf(buf, sizeof(buf), "%d%%", pct);
            show_osd(st, "󰃠", "Яркость экрана", (double)pct / 100.0, buf, TRUE);
        }
    } else if (g_strcmp0(kind, "mic") == 0) {
        if (g_strcmp0(action, "toggle") == 0) {
            const char *const c[] = { "pactl", "set-source-mute", "@DEFAULT_SOURCE@", "toggle", NULL };
            g_free(run_capture(c, NULL));
        }
        gboolean muted = query_mic_muted();
        show_osd(st, muted ? "󰍭" : "󰍬",
            muted ? "Микрофон выключен" : "Микрофон включён",
            muted ? 0.0 : 1.0, muted ? "Выкл" : "Вкл", FALSE);
    } else if (g_strcmp0(kind, "caps") == 0) {
        gboolean on = g_strcmp0(action, "on") == 0;
        show_osd(st, "󰘲", "Caps Lock", on ? 1.0 : 0.0, on ? "ВКЛ" : "ВЫКЛ", FALSE);
    }

    g_strfreev(argv);
    return 0;
}

int main(int argc, char **argv) {
    OsdState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Osd",
        G_APPLICATION_HANDLES_COMMAND_LINE);
    g_application_set_inactivity_timeout(G_APPLICATION(app), 3000);
    g_signal_connect(app, "command-line", G_CALLBACK(on_command_line), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    if (st.hide_timer) g_source_remove(st.hide_timer);
    g_object_unref(app);
    return res;
}
