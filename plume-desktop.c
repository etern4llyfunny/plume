#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    GtkWidget *win;
    GtkWidget *pop;
    GtkCssProvider *css;
    GFileMonitor *mon;
} DesktopState;

static void apply_theme(DesktopState *st) {
    gboolean light = FALSE;
    char accent[8] = "#2f7fe6";
    char *path = g_build_filename(g_get_user_config_dir(), "plume", "theme.ini", NULL);
    char *content = NULL;
    if (g_file_get_contents(path, &content, NULL, NULL)) {
        char **lines = g_strsplit(content, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            if (g_str_equal(lines[i], "mode=light")) light = TRUE;
            if (g_str_has_prefix(lines[i], "accent=") &&
                strlen(lines[i] + 7) == 7 && lines[i][7] == '#')
                g_strlcpy(accent, lines[i] + 7, sizeof(accent));
        }
        g_strfreev(lines);
        g_free(content);
    }
    g_free(path);

    char *css = g_strdup_printf(
        "window.plume-desktop-bg, window.background.plume-desktop-bg {"
        "  background: transparent; background-color: transparent;"
        "}"
        "popover.plume-dmenu > contents {"
        "  background: %s; color: %s; border: 1px solid %s;"
        "  border-radius: 8px; padding: 6px; min-width: 210px;"
        "  font-family: 'Onest', 'Sora', sans-serif; font-size: 13px;"
        "}"
        "button.plume-dmenu-btn {"
        "  background: transparent; color: %s; border: 1px solid transparent;"
        "  border-radius: 6px; padding: 6px 10px; box-shadow: none;"
        "}"
        "button.plume-dmenu-btn:hover { background: %s; border-color: %s; }"
        "separator.plume-dmenu-sep { background: %s; margin: 4px 2px; min-height: 1px; }",
        light ? "#f3f5f9" : "#171a21",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#171c26" : "#edf0f5",
        light ? "#dce2ec" : "#1c212b",
        accent,
        light ? "#cdd5e2" : "#252b37");
    gtk_css_provider_load_from_string(st->css, css);
    g_free(css);
}

static void on_theme_changed(GFileMonitor *m, GFile *f, GFile *o,
    GFileMonitorEvent ev, gpointer data) {
    (void)m; (void)f; (void)o; (void)ev;
    apply_theme(data);
}

static void on_menu_cmd(GtkButton *btn, gpointer data) {
    DesktopState *st = data;
    const char *cmd = g_object_get_data(G_OBJECT(btn), "cmd");
    if (st->pop) gtk_popover_popdown(GTK_POPOVER(st->pop));
    if (cmd && *cmd) {
        char *argv[] = { "sh", "-c", (char *)cmd, NULL };
        g_spawn_async(NULL, argv, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, NULL, NULL);
    }
}

static GtkWidget *add_item(GtkWidget *box, const char *label, const char *cmd, DesktopState *st) {
    GtkWidget *b = gtk_button_new_with_label(label);
    gtk_widget_add_css_class(b, "plume-dmenu-btn");
    GtkWidget *lbl = gtk_button_get_child(GTK_BUTTON(b));
    if (GTK_IS_LABEL(lbl)) gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
    g_object_set_data(G_OBJECT(b), "cmd", (gpointer)cmd);
    g_signal_connect(b, "clicked", G_CALLBACK(on_menu_cmd), st);
    gtk_box_append(GTK_BOX(box), b);
    return b;
}

static void on_right_click(GtkGestureClick *g, int n, double x, double y, gpointer data) {
    (void)g; (void)n;
    DesktopState *st = data;
    if (!st->pop) {
        st->pop = gtk_popover_new();
        gtk_widget_add_css_class(st->pop, "plume-dmenu");
        gtk_widget_set_parent(st->pop, st->win);
        gtk_popover_set_has_arrow(GTK_POPOVER(st->pop), FALSE);

        GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 3);
        add_item(box, "󰉋   Открыть Файлы", "plume-files", st);
        add_item(box, "󰆍   Открыть терминал", "kitty", st);
        GtkWidget *sep1 = gtk_separator_new(GTK_ORIENTATION_HORIZONTAL);
        gtk_widget_add_css_class(sep1, "plume-dmenu-sep");
        gtk_box_append(GTK_BOX(box), sep1);
        add_item(box, "󰸉   Сменить обои", "plume-settings", st);
        add_item(box, "󰍹   Дисплеи", "command -v wdisplays >/dev/null && wdisplays || plume-settings", st);
        add_item(box, "󰒓   Настройки Plume", "plume-settings", st);
        GtkWidget *sep2 = gtk_separator_new(GTK_ORIENTATION_HORIZONTAL);
        gtk_widget_add_css_class(sep2, "plume-dmenu-sep");
        gtk_box_append(GTK_BOX(box), sep2);
        add_item(box, "󰹑   Снимок экрана", "plume-screenshot-ui", st);
        gtk_popover_set_child(GTK_POPOVER(st->pop), box);
    }
    GdkRectangle rect = { (int)x, (int)y, 1, 1 };
    gtk_popover_set_pointing_to(GTK_POPOVER(st->pop), &rect);
    gtk_popover_popup(GTK_POPOVER(st->pop));
}

static void on_activate(GtkApplication *app, gpointer data) {
    DesktopState *st = data;
    if (st->win) return;

    st->css = gtk_css_provider_new();
    apply_theme(st);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(),
        GTK_STYLE_PROVIDER(st->css), GTK_STYLE_PROVIDER_PRIORITY_USER);

    char *cfg = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    g_mkdir_with_parents(cfg, 0755);
    GFile *gf = g_file_new_for_path(cfg);
    st->mon = g_file_monitor_directory(gf, G_FILE_MONITOR_NONE, NULL, NULL);
    if (st->mon) g_signal_connect(st->mon, "changed", G_CALLBACK(on_theme_changed), st);
    g_object_unref(gf);
    g_free(cfg);

    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "plume-desktop-bg");
    gtk_window_set_decorated(GTK_WINDOW(st->win), FALSE);
    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(GTK_WINDOW(st->win));
        gtk_layer_set_layer(GTK_WINDOW(st->win), GTK_LAYER_SHELL_LAYER_BACKGROUND);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_TOP, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_LEFT, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_RIGHT, TRUE);
        gtk_layer_set_exclusive_zone(GTK_WINDOW(st->win), -1);
        gtk_layer_set_keyboard_mode(GTK_WINDOW(st->win), GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    }

    GtkWidget *area = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_widget_set_hexpand(area, TRUE);
    gtk_widget_set_vexpand(area, TRUE);
    gtk_window_set_child(GTK_WINDOW(st->win), area);

    GtkGesture *rclick = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(rclick), 3);
    g_signal_connect(rclick, "pressed", G_CALLBACK(on_right_click), st);
    gtk_widget_add_controller(area, GTK_EVENT_CONTROLLER(rclick));

    gtk_window_present(GTK_WINDOW(st->win));
}

int main(int argc, char **argv) {
    DesktopState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Desktop", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    if (st.mon) g_object_unref(st.mon);
    if (st.css) g_object_unref(st.css);
    g_object_unref(app);
    return res;
}
