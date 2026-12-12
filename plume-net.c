#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
    GtkWidget *wifi_switch;
    GtkWidget *wifi_list;
    GtkWidget *pwd_box;
    GtkWidget *pwd_label;
    GtkWidget *pwd_entry;
    GtkWidget *bt_switch;
    GtkWidget *bt_list;
    GtkWidget *status;
    char *pending_ssid;
    gboolean loading;
} NetState;

static char *run_capture(const char *const argv[], gboolean *ok_out) {
    if (ok_out) *ok_out = FALSE;
    GError *err = NULL;
    GSubprocessLauncher *launcher = g_subprocess_launcher_new(
        G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE);
    g_subprocess_launcher_setenv(launcher, "LC_ALL", "C", TRUE);
    GSubprocess *proc = g_subprocess_launcher_spawnv(launcher, argv, &err);
    g_object_unref(launcher);
    if (!proc) {
        g_clear_error(&err);
        return NULL;
    }
    char *out = NULL, *stderr_s = NULL;
    gboolean ok = g_subprocess_communicate_utf8(proc, NULL, NULL, &out, &stderr_s, &err)
        && g_subprocess_get_successful(proc);
    if (ok_out) *ok_out = ok;
    g_free(stderr_s);
    g_clear_error(&err);
    g_object_unref(proc);
    return out;
}

static void clear_box(GtkWidget *box) {
    GtkWidget *c;
    while ((c = gtk_widget_get_first_child(box)) != NULL)
        gtk_box_remove(GTK_BOX(box), c);
}

static void refresh_all(NetState *st);

static gboolean on_key_pressed(GtkEventControllerKey *ctrl, guint keyval,
    guint keycode, GdkModifierType mods, gpointer data) {
    (void)ctrl; (void)keycode; (void)mods;
    NetState *st = data;
    if (keyval == GDK_KEY_Escape) {
        gtk_window_close(GTK_WINDOW(st->win));
        return TRUE;
    }
    return FALSE;
}

static void on_backdrop(GtkGestureClick *g, int n, double x, double y, gpointer data) {
    (void)g; (void)n;
    NetState *st = data;
    graphene_rect_t b;
    if (gtk_widget_compute_bounds(st->card, st->win, &b)) {
        if (x >= b.origin.x && x <= b.origin.x + b.size.width &&
            y >= b.origin.y && y <= b.origin.y + b.size.height)
            return;
    }
    gtk_window_close(GTK_WINDOW(st->win));
}

static void set_status(NetState *st, const char *msg) {
    if (!st->status) return;
    if (msg && *msg) {
        gtk_label_set_text(GTK_LABEL(st->status), msg);
        gtk_widget_set_visible(st->status, TRUE);
    } else {
        gtk_widget_set_visible(st->status, FALSE);
    }
}

static void on_wifi_connect_done(GObject *src, GAsyncResult *res, gpointer data) {
    NetState *st = data;
    char *out = NULL, *err = NULL;
    GError *error = NULL;
    gboolean ok = g_subprocess_communicate_utf8_finish(G_SUBPROCESS(src),
        res, &out, &err, &error);
    if (!ok || !g_subprocess_get_successful(G_SUBPROCESS(src))) {
        set_status(st, (err && *err) ? g_strstrip(err) : "Не удалось подключиться");
    } else {
        set_status(st, "Подключено к Wi-Fi");
    }
    g_clear_error(&error);
    g_free(out);
    g_free(err);
    refresh_all(st);
}

static void wifi_connect(NetState *st, const char *ssid, const char *pwd) {
    char *msg = g_strdup_printf("Подключение к %s…", ssid);
    set_status(st, msg);
    g_free(msg);
    GError *err = NULL;
    GSubprocess *proc = (pwd && *pwd)
        ? g_subprocess_new(G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE,
            &err, "nmcli", "dev", "wifi", "connect", ssid, "password", pwd, NULL)
        : g_subprocess_new(G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE,
            &err, "nmcli", "dev", "wifi", "connect", ssid, NULL);
    if (!proc) {
        g_clear_error(&err);
        set_status(st, "Ошибка запуска nmcli");
        return;
    }
    g_subprocess_communicate_utf8_async(proc, NULL, NULL, on_wifi_connect_done, st);
    g_object_unref(proc);
}

static gboolean has_saved_wifi(const char *ssid) {
    const char *const argv[] = { "nmcli", "-t", "-f", "NAME", "connection", "show", NULL };
    char *out = run_capture(argv, NULL);
    gboolean found = FALSE;
    if (out) {
        char **lines = g_strsplit(out, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            if (g_strcmp0(lines[i], ssid) == 0) {
                found = TRUE;
                break;
            }
        }
        g_strfreev(lines);
        g_free(out);
    }
    return found;
}

static void on_pwd_submit(GtkButton *btn, gpointer data) {
    (void)btn;
    NetState *st = data;
    if (!st->pending_ssid) return;
    const char *pwd = gtk_editable_get_text(GTK_EDITABLE(st->pwd_entry));
    char *ssid = g_strdup(st->pending_ssid);
    gtk_widget_set_visible(st->pwd_box, FALSE);
    gtk_editable_set_text(GTK_EDITABLE(st->pwd_entry), "");
    g_clear_pointer(&st->pending_ssid, g_free);
    wifi_connect(st, ssid, pwd);
    g_free(ssid);
}

static void on_pwd_cancel(GtkButton *btn, gpointer data) {
    (void)btn;
    NetState *st = data;
    gtk_widget_set_visible(st->pwd_box, FALSE);
    gtk_editable_set_text(GTK_EDITABLE(st->pwd_entry), "");
    g_clear_pointer(&st->pending_ssid, g_free);
}

static void on_pwd_activate(GtkEntry *e, gpointer data) {
    (void)e;
    on_pwd_submit(NULL, data);
}

static void on_wifi_item_clicked(GtkButton *btn, gpointer data) {
    NetState *st = data;
    const char *ssid = g_object_get_data(G_OBJECT(btn), "ssid");
    gboolean active = GPOINTER_TO_INT(g_object_get_data(G_OBJECT(btn), "active"));
    gboolean is_open = GPOINTER_TO_INT(g_object_get_data(G_OBJECT(btn), "open"));
    if (!ssid || !*ssid) return;
    if (active) {
        const char *const argv[] = { "nmcli", "connection", "down", "id", ssid, NULL };
        g_free(run_capture(argv, NULL));
        refresh_all(st);
        return;
    }
    if (is_open || has_saved_wifi(ssid)) {
        wifi_connect(st, ssid, NULL);
        return;
    }
    g_free(st->pending_ssid);
    st->pending_ssid = g_strdup(ssid);
    char *lbl = g_strdup_printf("Пароль для «%s»:", ssid);
    gtk_label_set_text(GTK_LABEL(st->pwd_label), lbl);
    g_free(lbl);
    gtk_editable_set_text(GTK_EDITABLE(st->pwd_entry), "");
    gtk_widget_set_visible(st->pwd_box, TRUE);
    gtk_widget_grab_focus(st->pwd_entry);
}

static gboolean on_wifi_switch(GtkSwitch *sw, gboolean state, gpointer data) {
    (void)sw;
    NetState *st = data;
    if (st->loading) return FALSE;
    const char *const argv[] = { "nmcli", "radio", "wifi", state ? "on" : "off", NULL };
    g_free(run_capture(argv, NULL));
    refresh_all(st);
    return FALSE;
}

static void on_bt_item_clicked(GtkButton *btn, gpointer data) {
    NetState *st = data;
    const char *mac = g_object_get_data(G_OBJECT(btn), "mac");
    gboolean connected = GPOINTER_TO_INT(g_object_get_data(G_OBJECT(btn), "connected"));
    if (!mac) return;
    const char *const argv[] = { "bluetoothctl", connected ? "disconnect" : "connect", mac, NULL };
    gboolean ok = FALSE;
    g_free(run_capture(argv, &ok));
    set_status(st, ok ? (connected ? "Bluetooth отключён" : "Устройство подключено")
                      : "Не удалось переключить Bluetooth-устройство");
    refresh_all(st);
}

static gboolean on_bt_switch(GtkSwitch *sw, gboolean state, gpointer data) {
    (void)sw;
    NetState *st = data;
    if (st->loading) return FALSE;
    const char *const argv[] = { "bluetoothctl", "power", state ? "on" : "off", NULL };
    g_free(run_capture(argv, NULL));
    refresh_all(st);
    return FALSE;
}

static void refresh_wifi_list(NetState *st) {
    clear_box(st->wifi_list);
    const char *const r_argv[] = { "nmcli", "radio", "wifi", NULL };
    char *radio = run_capture(r_argv, NULL);
    gboolean enabled = radio && g_str_has_prefix(g_strstrip(radio), "enabled");
    g_free(radio);

    st->loading = TRUE;
    gtk_switch_set_active(GTK_SWITCH(st->wifi_switch), enabled);
    st->loading = FALSE;

    if (!enabled) {
        GtkWidget *lbl = gtk_label_new("Wi-Fi выключен");
        gtk_widget_add_css_class(lbl, "net-muted");
        gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
        gtk_box_append(GTK_BOX(st->wifi_list), lbl);
        return;
    }

    const char *const argv[] = {
        "nmcli", "-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY",
        "device", "wifi", "list", "--rescan", "no", NULL
    };
    char *out = run_capture(argv, NULL);
    if (!out) return;
    char **lines = g_strsplit(out, "\n", -1);
    guint count = 0;
    for (guint i = 0; lines[i] && count < 8; i++) {
        if (!lines[i][0]) continue;
        char **f = g_strsplit(lines[i], ":", 4);
        if (!f[0] || !f[1] || !f[1][0]) {
            g_strfreev(f);
            continue;
        }
        gboolean active = g_strcmp0(f[0], "*") == 0;
        gboolean is_open = !(f[3] && f[3][0]);
        GtkWidget *btn = gtk_button_new();
        gtk_widget_add_css_class(btn, active ? "net-row-active" : "net-row");
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
        GtkWidget *ico = gtk_label_new(active ? "󰤨" : "󰤯");
        GtkWidget *ssid_lbl = gtk_label_new(f[1]);
        gtk_label_set_xalign(GTK_LABEL(ssid_lbl), 0.0f);
        gtk_label_set_ellipsize(GTK_LABEL(ssid_lbl), PANGO_ELLIPSIZE_END);
        gtk_widget_set_hexpand(ssid_lbl, TRUE);
        char *sig = g_strdup_printf("%s%%%s", f[2] ? f[2] : "?", is_open ? "" : " 󰌾");
        GtkWidget *sig_lbl = gtk_label_new(sig);
        g_free(sig);
        gtk_widget_add_css_class(sig_lbl, "net-muted");
        gtk_box_append(GTK_BOX(row), ico);
        gtk_box_append(GTK_BOX(row), ssid_lbl);
        gtk_box_append(GTK_BOX(row), sig_lbl);
        gtk_button_set_child(GTK_BUTTON(btn), row);
        g_object_set_data_full(G_OBJECT(btn), "ssid", g_strdup(f[1]), g_free);
        g_object_set_data(G_OBJECT(btn), "active", GINT_TO_POINTER(active ? 1 : 0));
        g_object_set_data(G_OBJECT(btn), "open", GINT_TO_POINTER(is_open ? 1 : 0));
        g_signal_connect(btn, "clicked", G_CALLBACK(on_wifi_item_clicked), st);
        gtk_box_append(GTK_BOX(st->wifi_list), btn);
        g_strfreev(f);
        count++;
    }
    if (!count) {
        GtkWidget *lbl = gtk_label_new("Сети не найдены");
        gtk_widget_add_css_class(lbl, "net-muted");
        gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
        gtk_box_append(GTK_BOX(st->wifi_list), lbl);
    }
    g_strfreev(lines);
    g_free(out);
}

static void refresh_bt_list(NetState *st) {
    clear_box(st->bt_list);
    const char *const show_argv[] = { "bluetoothctl", "show", NULL };
    char *show = run_capture(show_argv, NULL);
    gboolean powered = show && strstr(show, "Powered: yes") != NULL;
    g_free(show);

    st->loading = TRUE;
    gtk_switch_set_active(GTK_SWITCH(st->bt_switch), powered);
    st->loading = FALSE;

    if (!powered) {
        GtkWidget *lbl = gtk_label_new("Bluetooth выключен");
        gtk_widget_add_css_class(lbl, "net-muted");
        gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
        gtk_box_append(GTK_BOX(st->bt_list), lbl);
        return;
    }

    const char *const dev_argv[] = { "bluetoothctl", "devices", "Paired", NULL };
    char *devs = run_capture(dev_argv, NULL);
    if (!devs) return;
    char **lines = g_strsplit(devs, "\n", -1);
    guint count = 0;
    for (guint i = 0; lines[i] && count < 6; i++) {
        if (!g_str_has_prefix(lines[i], "Device ")) continue;
        char *rest = lines[i] + 7;
        char *space = strchr(rest, ' ');
        if (!space) continue;
        *space = '\0';
        const char *mac = rest;
        const char *name = space + 1;

        const char *const info_argv[] = { "bluetoothctl", "info", mac, NULL };
        char *info = run_capture(info_argv, NULL);
        gboolean connected = info && strstr(info, "Connected: yes") != NULL;
        g_free(info);

        GtkWidget *btn = gtk_button_new();
        gtk_widget_add_css_class(btn, connected ? "net-row-active" : "net-row");
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
        GtkWidget *ico = gtk_label_new("󰂯");
        GtkWidget *lbl = gtk_label_new(name);
        gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
        gtk_label_set_ellipsize(GTK_LABEL(lbl), PANGO_ELLIPSIZE_END);
        gtk_widget_set_hexpand(lbl, TRUE);
        GtkWidget *state = gtk_label_new(connected ? "Подкл." : "Откл.");
        gtk_widget_add_css_class(state, "net-muted");
        gtk_box_append(GTK_BOX(row), ico);
        gtk_box_append(GTK_BOX(row), lbl);
        gtk_box_append(GTK_BOX(row), state);
        gtk_button_set_child(GTK_BUTTON(btn), row);
        g_object_set_data_full(G_OBJECT(btn), "mac", g_strdup(mac), g_free);
        g_object_set_data(G_OBJECT(btn), "connected", GINT_TO_POINTER(connected ? 1 : 0));
        g_signal_connect(btn, "clicked", G_CALLBACK(on_bt_item_clicked), st);
        gtk_box_append(GTK_BOX(st->bt_list), btn);
        count++;
    }
    if (!count) {
        GtkWidget *lbl = gtk_label_new("Нет сопряжённых устройств");
        gtk_widget_add_css_class(lbl, "net-muted");
        gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
        gtk_box_append(GTK_BOX(st->bt_list), lbl);
    }
    g_strfreev(lines);
    g_free(devs);
}

static void refresh_all(NetState *st) {
    refresh_wifi_list(st);
    refresh_bt_list(st);
}

static void on_refresh_clicked(GtkButton *btn, gpointer data) {
    (void)btn;
    NetState *st = data;
    const char *const rescan[] = { "nmcli", "device", "wifi", "rescan", NULL };
    g_free(run_capture(rescan, NULL));
    refresh_all(st);
}

static void on_open_settings(GtkButton *btn, gpointer data) {
    (void)btn;
    NetState *st = data;
    const char *cmd = g_object_get_data(G_OBJECT(btn), "cmd");
    if (cmd) {
        char *argv[] = { (char *)cmd, NULL };
        g_spawn_async(NULL, argv, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, NULL, NULL);
    }
    gtk_window_close(GTK_WINDOW(st->win));
}

static void position_popup(NetState *st) {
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
    NetState *st = data;
    if (st->win) {
        refresh_all(st);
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
        "window.net-popup { background: transparent; }"
        "box.net-card { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 10px; padding: 14px; min-width: 340px;"
        " font-family: 'Onest', 'Sora', sans-serif; }"
        "label.net-heading { font-size: 16px; font-weight: 700; }"
        "box.net-section { background: %s; border: 1px solid %s;"
        " border-radius: 8px; padding: 10px 12px; }"
        "label.net-title { font-weight: 700; }"
        "label.net-muted { color: %s; font-size: 12px; }"
        "button.net-row, button.net-row-active, button.net-btn {"
        " background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 6px; padding: 6px 10px; background-image: none; box-shadow: none; }"
        "button.net-row:hover, button.net-btn:hover { border-color: %s; }"
        "button.net-row-active { border-color: %s; }"
        "button.net-primary { background: %s; color: #ffffff; border: 1px solid %s;"
        " border-radius: 6px; padding: 6px 10px; background-image: none; box-shadow: none; }"
        "entry.net-entry { background: %s; color: %s; border: 1px solid %s; border-radius: 6px; padding: 5px 8px; }",
        light ? "#f3f5f9" : "#171a21",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#e8ecf3" : "#1c212b",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#667185" : "#8b96a8",
        light ? "#f3f5f9" : "#252b37",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        accent, accent, accent, accent,
        light ? "#ffffff" : "#13161c",
        light ? "#171c26" : "#edf0f5",
        light ? "#b8c3d4" : "#2b3342");
    gtk_css_provider_load_from_string(css, style);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(),
        GTK_STYLE_PROVIDER(css), GTK_STYLE_PROVIDER_PRIORITY_USER);
    g_object_unref(css);
    g_free(style);

    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "net-popup");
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
    gtk_widget_add_css_class(st->card, "net-card");
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), st->card);
    position_popup(st);

    GtkWidget *header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *title = gtk_label_new("Сеть и Bluetooth");
    gtk_widget_add_css_class(title, "net-heading");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_widget_set_hexpand(title, TRUE);
    GtkWidget *refresh = gtk_button_new_with_label("Обновить");
    gtk_widget_add_css_class(refresh, "net-btn");
    g_signal_connect(refresh, "clicked", G_CALLBACK(on_refresh_clicked), st);
    gtk_box_append(GTK_BOX(header), title);
    gtk_box_append(GTK_BOX(header), refresh);
    gtk_box_append(GTK_BOX(st->card), header);

    /* Wi-Fi секция */
    GtkWidget *wifi_sec = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(wifi_sec, "net-section");
    GtkWidget *wifi_head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *wifi_lbl = gtk_label_new("Wi-Fi");
    gtk_widget_add_css_class(wifi_lbl, "net-title");
    gtk_label_set_xalign(GTK_LABEL(wifi_lbl), 0.0f);
    gtk_widget_set_hexpand(wifi_lbl, TRUE);
    st->wifi_switch = gtk_switch_new();
    g_signal_connect(st->wifi_switch, "state-set", G_CALLBACK(on_wifi_switch), st);
    gtk_box_append(GTK_BOX(wifi_head), wifi_lbl);
    gtk_box_append(GTK_BOX(wifi_head), st->wifi_switch);
    gtk_box_append(GTK_BOX(wifi_sec), wifi_head);

    st->pwd_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 6);
    gtk_widget_set_visible(st->pwd_box, FALSE);
    st->pwd_label = gtk_label_new("Пароль:");
    gtk_widget_add_css_class(st->pwd_label, "net-muted");
    gtk_label_set_xalign(GTK_LABEL(st->pwd_label), 0.0f);
    st->pwd_entry = gtk_password_entry_new();
    gtk_password_entry_set_show_peek_icon(GTK_PASSWORD_ENTRY(st->pwd_entry), TRUE);
    gtk_widget_add_css_class(st->pwd_entry, "net-entry");
    g_signal_connect(st->pwd_entry, "activate", G_CALLBACK(on_pwd_activate), st);
    GtkWidget *pwd_btns = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    gtk_widget_set_halign(pwd_btns, GTK_ALIGN_END);
    GtkWidget *pwd_cancel = gtk_button_new_with_label("Отмена");
    gtk_widget_add_css_class(pwd_cancel, "net-btn");
    GtkWidget *pwd_ok = gtk_button_new_with_label("Подключить");
    gtk_widget_add_css_class(pwd_ok, "net-primary");
    g_signal_connect(pwd_cancel, "clicked", G_CALLBACK(on_pwd_cancel), st);
    g_signal_connect(pwd_ok, "clicked", G_CALLBACK(on_pwd_submit), st);
    gtk_box_append(GTK_BOX(pwd_btns), pwd_cancel);
    gtk_box_append(GTK_BOX(pwd_btns), pwd_ok);
    gtk_box_append(GTK_BOX(st->pwd_box), st->pwd_label);
    gtk_box_append(GTK_BOX(st->pwd_box), st->pwd_entry);
    gtk_box_append(GTK_BOX(st->pwd_box), pwd_btns);
    gtk_box_append(GTK_BOX(wifi_sec), st->pwd_box);

    st->wifi_list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_box_append(GTK_BOX(wifi_sec), st->wifi_list);
    gtk_box_append(GTK_BOX(st->card), wifi_sec);

    /* Bluetooth секция */
    GtkWidget *bt_sec = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(bt_sec, "net-section");
    GtkWidget *bt_head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *bt_lbl = gtk_label_new("Bluetooth");
    gtk_widget_add_css_class(bt_lbl, "net-title");
    gtk_label_set_xalign(GTK_LABEL(bt_lbl), 0.0f);
    gtk_widget_set_hexpand(bt_lbl, TRUE);
    st->bt_switch = gtk_switch_new();
    g_signal_connect(st->bt_switch, "state-set", G_CALLBACK(on_bt_switch), st);
    gtk_box_append(GTK_BOX(bt_head), bt_lbl);
    gtk_box_append(GTK_BOX(bt_head), st->bt_switch);
    gtk_box_append(GTK_BOX(bt_sec), bt_head);
    st->bt_list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_box_append(GTK_BOX(bt_sec), st->bt_list);
    gtk_box_append(GTK_BOX(st->card), bt_sec);

    st->status = gtk_label_new(NULL);
    gtk_widget_add_css_class(st->status, "net-muted");
    gtk_label_set_xalign(GTK_LABEL(st->status), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(st->status), TRUE);
    gtk_widget_set_visible(st->status, FALSE);
    gtk_box_append(GTK_BOX(st->card), st->status);

    GtkWidget *footer = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    GtkWidget *settings_btn = gtk_button_new_with_label("Настройки сети");
    gtk_widget_add_css_class(settings_btn, "net-btn");
    gtk_widget_set_hexpand(settings_btn, TRUE);
    g_object_set_data(G_OBJECT(settings_btn), "cmd", "plume-settings");
    g_signal_connect(settings_btn, "clicked", G_CALLBACK(on_open_settings), st);
    GtkWidget *nm_btn = gtk_button_new_with_label("Профили");
    gtk_widget_add_css_class(nm_btn, "net-btn");
    g_object_set_data(G_OBJECT(nm_btn), "cmd", "nm-connection-editor");
    g_signal_connect(nm_btn, "clicked", G_CALLBACK(on_open_settings), st);
    gtk_box_append(GTK_BOX(footer), settings_btn);
    gtk_box_append(GTK_BOX(footer), nm_btn);
    gtk_box_append(GTK_BOX(st->card), footer);

    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(on_key_pressed), st);
    gtk_widget_add_controller(st->win, keys);

    refresh_all(st);
    gtk_window_present(GTK_WINDOW(st->win));
}

int main(int argc, char **argv) {
    NetState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Net", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    g_free(st.pending_ssid);
    g_object_unref(app);
    return res;
}
