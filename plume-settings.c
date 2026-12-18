#define _GNU_SOURCE
#include "plume-ui.h"
#include "plume-display-settings.h"
#include "plume-notifications.h"
#include "plume-startup.h"
#include "plume-network.h"
#include "plume-mixer.h"
#include <gio/gio.h>
#include <glib/gstdio.h>
#include <sys/utsname.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <signal.h>
#include <unistd.h>

typedef struct {
    const char *code;
    const char *name;
} LayoutDef;

static const struct {
    const char *title;
    const char *types[8];
} default_apps[] = {
    { "Веб-браузер", { "x-scheme-handler/https", "x-scheme-handler/http", "text/html" } },
    { "Почта", { "x-scheme-handler/mailto" } },
    { "Папки", { "inode/directory" } },
    { "Текстовые файлы", { "text/plain" } },
    { "Изображения", { "image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp" } },
    { "Документы PDF", { "application/pdf" } }
};

static const LayoutDef ALL_LAYOUTS[] = {
    { "us", "Английская (US)" },
    { "ru", "Русская (RU)" },
    { "de", "Немецкая (DE)" },
    { "fr", "Французская (FR)" },
    { "es", "Испанская (ES)" },
    { "it", "Итальянская (IT)" },
    { "pl", "Польская (PL)" },
    { "ee", "Эстонская (EE)" },
    { "fi", "Финская (FI)" },
    { "by", "Белорусская (BY)" },
    { "kz", "Казахская (KZ)" },
    { "tr", "Турецкая (TR)" },
    { "gb", "Английская (UK)" },
    { NULL, NULL }
};

static const char *const TOGGLE_IDS[] = {
    "grp:alt_shift_toggle",
    "grp:win_space_toggle",
    "grp:ctrl_shift_toggle",
    "grp:caps_toggle",
    NULL
};
static const char *const TOGGLE_LABELS[] = {
    "Alt + Shift",
    "Super + Пробел",
    "Ctrl + Shift",
    "Caps Lock",
    NULL
};

static const char *const ACCENT_PRESETS[] = {
    "#2f7fe6", "#5a8dee", "#22b573", "#e59a24", "#e04f3e", "#8b5cf6"
};
#define N_ACCENTS 6

typedef struct {
    const char *name;
    const char *mode;
    const char *accent;
} BuiltinProfile;

static const BuiltinProfile BUILTIN_PROFILES[] = {
    { "Plume Graphite", "dark",  "#2f7fe6" },
    { "Plume Light",    "light", "#2f7fe6" },
    { "Midnight",       "dark",  "#5a8dee" },
    { "Emerald",        "dark",  "#22b573" },
};
#define N_BUILTINS 4

typedef struct {
    GtkWidget *win;
    GtkWidget *stack;
    GtkWidget *nav, *search, *sidebar, *nav_menu;
    gboolean compact;
    guint initial_page;
    char **words;

    /* Внешний вид */
    char mode[16];
    char accent[16];
    char *cur_wall;
    GtkWidget *btn_dark;
    GtkWidget *btn_light;
    GtkWidget *swatch_btns[N_ACCENTS];
    GtkWidget *custom_swatch;
    GtkWidget *apply_panel;
    GtkWidget *wall_pic;
    GtkWidget *wall_path_lbl;
    GtkWidget *profiles_flow;
    GtkWidget *profile_entry;
    GtkWidget *panel_position;
    GtkWidget *panel_scale;
    GtkWidget *panel_opacity;
    GtkWidget *panel_memory;
    GtkWidget *dock_opacity;
    GtkWidget *panel_status_label;

    /* Клавиатура */
    GPtrArray *layouts;
    GPtrArray *addable_codes;
    GtkWidget *kbd_list;
    GtkWidget *dd_add_layout;
    GtkWidget *btn_add_layout;
    GtkWidget *dd_toggle;
    GtkWidget *kbd_status_lbl;
    gboolean loading;

    /* Дисплеи */
    GtkWidget *displays;

    /* Питание */
    GtkWidget *power_status_label;
    GtkWidget *power_profile_label;
    GtkWidget *power_profile_buttons[3];
    gboolean power_pending;

    /* Многозадачность */
    GtkWidget *workspace_buttons[5];
    GtkWidget *workspace_status_label;
    gboolean workspace_pending;

    /* Приложения */
    GtkWidget *default_app_labels[G_N_ELEMENTS(default_apps)];
    GtkWidget *autostart_status_label;
    GtkWidget *autostart_list;

    /* Поиск */
    GtkWidget *search_descriptions_switch;
    GtkWidget *search_commands_switch;
    gboolean search_loading;

    /* Благополучие */
    GtkWidget *wellbeing_switch;
    GtkWidget *wellbeing_interval;
    GtkWidget *wellbeing_status_label;
    gboolean wellbeing_loading;

    /* Мышь и сенсорная панель */
    GtkWidget *mouse_speed_scale;
    GtkWidget *mouse_scroll_scale;
    GtkWidget *touchpad_speed_scale;
    GtkWidget *touchpad_scroll_scale;
    GtkWidget *natural_scroll_switch;
    GtkWidget *tap_to_click_switch;
    GtkWidget *disable_while_typing_switch;
    GtkWidget *mouse_status_label;
    gboolean mouse_loading;

    /* Управление цветом */
    GtkWidget *color_warm_switch;
    GtkWidget *color_temperature_scale;
    GtkWidget *color_status_label;
    gboolean color_loading;

    /* Принтеры */
    GtkWidget *printers_list;
    GtkWidget *printers_status_label;
    GtkWidget *printers_enable_button;
    GtkWidget *printers_add_button;

    /* Специальные возможности */
    GtkWidget *access_large_text_switch;
    GtkWidget *access_reduce_motion_switch;
    GtkWidget *access_cursor_size_scale;
    GtkWidget *access_status_label;
    gboolean access_loading;

    /* Конфиденциальность и безопасность */
    GtkWidget *privacy_lock_switch;
    GtkWidget *privacy_lock_delay;
    GtkWidget *privacy_lock_sleep;
    GtkWidget *privacy_microphone_switch;
    GtkWidget *privacy_clipboard_switch;
    GtkWidget *privacy_status_label;
    gboolean privacy_loading;

    /* Система */
    GtkWidget *system_updates_label;
    GtkWidget *system_updates_list;
    GtkWidget *system_updates_button;
    GtkWidget *system_install_button;
    GtkWidget *system_cancel_button;
    GtkWidget *system_install_revealer;
    GtkWidget *system_results_revealer;
    GSubprocess *system_process;
    gboolean system_updates_running;
    gboolean system_updates_cancelled;
    gboolean system_updates_timed_out;
    guint system_check_timeout;
    guint input_timeout;
    GtkWidget *input_status;
    gboolean system_installing;
} State;

static char *get_default_wallpaper_for_mode(const char *mode) {
    return plume_default_wallpaper(g_strcmp0(mode, "light") == 0);
}

static char *get_config_dir(void) {
    char *dir = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    g_mkdir_with_parents(dir, 0755);
    return dir;
}

static char *get_themes_dir(void) {
    char *cfg = get_config_dir();
    char *dir = g_build_filename(cfg, "themes", NULL);
    g_free(cfg);
    g_mkdir_with_parents(dir, 0755);
    return dir;
}

static const char *layout_display_name(const char *code) {
    for (int i = 0; ALL_LAYOUTS[i].code; i++) {
        if (strcmp(ALL_LAYOUTS[i].code, code) == 0)
            return ALL_LAYOUTS[i].name;
    }
    return code;
}

static int clamp_byte(int v) {
    if (v < 0) return 0;
    if (v > 255) return 255;
    return v;
}

static void apply_window_css(State *st) {
    gboolean light = g_str_equal(st->mode, "light");
    if (st->btn_dark && st->btn_light)
        gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(light ? st->btn_light : st->btn_dark), TRUE);
    gboolean custom = TRUE;
    for (int i = 0; i < N_ACCENTS; i++) {
        GtkWidget *swatch = st->swatch_btns[i];
        if (!swatch) continue;
        gboolean active = g_ascii_strcasecmp(st->accent, ACCENT_PRESETS[i]) == 0;
        if (active) {
            custom = FALSE;
            gtk_widget_add_css_class(swatch, "ps-swatch-active");
        } else {
            gtk_widget_remove_css_class(swatch, "ps-swatch-active");
        }
        gtk_widget_set_opacity(gtk_button_get_child(GTK_BUTTON(swatch)), active ? 1 : 0);
        gtk_accessible_update_state(GTK_ACCESSIBLE(swatch), GTK_ACCESSIBLE_STATE_PRESSED,
            active ? GTK_ACCESSIBLE_TRISTATE_TRUE : GTK_ACCESSIBLE_TRISTATE_FALSE, -1);
    }
    if (st->custom_swatch) {
        if (custom)
            gtk_widget_add_css_class(st->custom_swatch, "ps-swatch-active");
        else
            gtk_widget_remove_css_class(st->custom_swatch, "ps-swatch-active");
    }
}

static void show_error(State *st, const char *message);
static void load_theme_prefs(State *st);

static gboolean save_and_apply_theme(State *st) {
    g_autofree char *dir = get_config_dir();
    g_autofree char *ini = g_build_filename(dir, "theme.ini", NULL);
    g_autofree char *body = g_strdup_printf("mode=%s\naccent=%s\n", st->mode, st->accent);
    g_autoptr(GError) error = NULL;
    if (!g_file_set_contents(ini, body, -1, &error)) {
        load_theme_prefs(st);
        apply_window_css(st);
        show_error(st, error->message);
        return FALSE;
    }

    apply_window_css(st);
    if (g_getenv("PLUME_RUNTIME") && !plume_start("plume-apply-theme", NULL))
        show_error(st, "Не удалось обновить оформление сеанса");
    return TRUE;
}

static void load_theme_prefs(State *st) {
    PlumeTheme theme = plume_theme();
    g_strlcpy(st->mode, theme.light ? "light" : "dark", sizeof(st->mode));
    g_strlcpy(st->accent, theme.accent, sizeof(st->accent));
}

static const char *const wallpaper_files[] = {
    "flight-dark.png", "flight-light.png", "wallpaper.png", "wallpaper-light.png"
};
static const char *const wallpaper_titles[] = {
    "Перо · ночь", "Перо · день", "Классика · ночь", "Классика · день"
};

static void update_wall_preview(gpointer data) {
    State *st = data;
    if (!st->wall_pic) return;
    g_autofree char *dir = get_config_dir();
    g_autofree char *pref = g_build_filename(dir, "wallpaper", NULL);
    g_autofree char *custom = NULL;
    gboolean fixed = g_file_get_contents(pref, &custom, NULL, NULL) &&
        g_file_test(g_strstrip(custom), G_FILE_TEST_IS_REGULAR);
    g_autofree char *automatic = get_default_wallpaper_for_mode(st->mode);
    const char *path = fixed ? custom : automatic;
    g_autofree char *base = g_filename_display_basename(path);
    const char *title = fixed ? base : "Перо · меняется вместе с темой";
    if (fixed) {
        g_autofree char *root = plume_root();
        for (guint i = 0; i < G_N_ELEMENTS(wallpaper_files); i++) {
            g_autofree char *candidate = g_build_filename(root, "assets", wallpaper_files[i], NULL);
            if (g_str_equal(candidate, path)) title = wallpaper_titles[i];
        }
    }

    if (g_strcmp0(st->cur_wall, path)) {
        g_free(st->cur_wall);
        st->cur_wall = g_strdup(path);
        gtk_picture_set_filename(GTK_PICTURE(st->wall_pic), path);
    }
    gtk_label_set_text(GTK_LABEL(st->wall_path_lbl), title);
    gtk_widget_set_tooltip_text(st->wall_path_lbl, path);
}

static void show_error(State *st, const char *message) {
    g_autoptr(GtkAlertDialog) dialog = gtk_alert_dialog_new("%s", message);
    gtk_alert_dialog_show(dialog, GTK_WINDOW(st->win));
}

static void apply_wallpaper(State *st, const char *path, gboolean save_custom) {
    g_autoptr(GError) error = NULL;
    if (!plume_set_wallpaper(save_custom ? path : NULL, &error)) {
        show_error(st, error->message);
        return;
    }
    update_wall_preview(st);
}

static void on_wall_picked(GObject *src, GAsyncResult *res, gpointer user_data) {
    State *st = user_data;
    GError *err = NULL;
    GFile *file = gtk_file_dialog_open_finish(GTK_FILE_DIALOG(src), res, &err);
    if (err) { g_error_free(err); return; }
    if (file) {
        char *path = g_file_get_path(file);
        if (path) {
            apply_wallpaper(st, path, TRUE);
            g_free(path);
        }
        g_object_unref(file);
    }
}

static void on_choose_wall(GtkButton *btn, gpointer user_data) {
    (void)btn;
    State *st = user_data;
    GtkFileDialog *dlg = gtk_file_dialog_new();
    gtk_file_dialog_set_title(dlg, "Выбор обоев");

    GtkFileFilter *flt = gtk_file_filter_new();
    gtk_file_filter_set_name(flt, "Изображения (PNG, JPG, WebP)");
    gtk_file_filter_add_mime_type(flt, "image/png");
    gtk_file_filter_add_mime_type(flt, "image/jpeg");
    gtk_file_filter_add_mime_type(flt, "image/webp");

    GListStore *filters = g_list_store_new(GTK_TYPE_FILE_FILTER);
    g_list_store_append(filters, flt);
    gtk_file_dialog_set_filters(dlg, G_LIST_MODEL(filters));

    gtk_file_dialog_open(dlg, GTK_WINDOW(st->win), NULL, on_wall_picked, st);
    g_object_unref(flt);
    g_object_unref(filters);
    g_object_unref(dlg);
}

static void on_reset_wall(GtkButton *btn, gpointer user_data) {
    (void)btn;
    State *st = user_data;
    char *def = get_default_wallpaper_for_mode(st->mode);
    apply_wallpaper(st, def, FALSE);
    g_free(def);
}

static void on_panel_modified(State *st) {
    if (!st->panel_status_label) return;
    gtk_label_set_text(GTK_LABEL(st->panel_status_label), "Есть несохранённые изменения");
    gtk_widget_set_sensitive(st->apply_panel, TRUE);
}

static void on_panel_dropdown_changed(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)object; (void)pspec;
    on_panel_modified(user_data);
}

static void on_panel_scale_modified(GtkRange *range, gpointer user_data) {
    (void)range;
    on_panel_modified(user_data);
}

static void on_panel_apply(GtkButton *button, gpointer user_data) {
    (void)button;
    State *st = user_data;
    const char *positions[] = { "top", "bottom", "left", "right" };
    guint selected = gtk_drop_down_get_selected(GTK_DROP_DOWN(st->panel_position));
    if (selected >= G_N_ELEMENTS(positions)) selected = 0;
    char *config_dir = get_config_dir();
    char *path = g_build_filename(config_dir, "panel.ini", NULL);
    char *body = g_strdup_printf("position=%s\nscale=%d\nopacity=%d\ndock_opacity=%d\nshow_memory=%s\n",
        positions[selected], (int)gtk_range_get_value(GTK_RANGE(st->panel_scale)),
        (int)gtk_range_get_value(GTK_RANGE(st->panel_opacity)),
        (int)gtk_range_get_value(GTK_RANGE(st->dock_opacity)),
        gtk_switch_get_active(GTK_SWITCH(st->panel_memory)) ? "true" : "false");
    gboolean saved = g_file_set_contents(path, body, -1, NULL);
    g_free(body);
    g_free(path);
    g_free(config_dir);
    if (saved && plume_start("plume-apply-theme", NULL)) {
        gtk_label_set_text(GTK_LABEL(st->panel_status_label), "Изменения сохранены");
        gtk_widget_set_sensitive(st->apply_panel, FALSE);
    } else {
        gtk_label_set_text(GTK_LABEL(st->panel_status_label), "Не удалось применить изменения");
    }
}

static void on_mode_toggled(GtkToggleButton *btn, gpointer user_data) {
    State *st = user_data;
    const char *mode = GTK_WIDGET(btn) == st->btn_light ? "light" : "dark";
    if (!gtk_toggle_button_get_active(btn) || g_str_equal(st->mode, mode)) return;
    g_strlcpy(st->mode, mode, sizeof(st->mode));
    save_and_apply_theme(st);
    update_wall_preview(st);
}

static void on_swatch_clicked(GtkButton *btn, gpointer user_data) {
    State *st = user_data;
    const char *hex = g_object_get_data(G_OBJECT(btn), "accent-hex");
    if (!hex || g_ascii_strcasecmp(st->accent, hex) == 0) return;
    g_strlcpy(st->accent, hex, sizeof(st->accent));
    save_and_apply_theme(st);
}

static void on_color_picked(GObject *src, GAsyncResult *res, gpointer user_data) {
    State *st = user_data;
    GError *err = NULL;
    GdkRGBA *rgba = gtk_color_dialog_choose_rgba_finish(GTK_COLOR_DIALOG(src), res, &err);
    if (err) { g_error_free(err); return; }
    if (rgba) {
        int r = clamp_byte((int)(rgba->red * 255.0 + 0.5));
        int g = clamp_byte((int)(rgba->green * 255.0 + 0.5));
        int b = clamp_byte((int)(rgba->blue * 255.0 + 0.5));
        g_snprintf(st->accent, sizeof(st->accent), "#%02x%02x%02x", r, g, b);
        gdk_rgba_free(rgba);
        save_and_apply_theme(st);
    }
}

static void on_choose_custom_color(GtkButton *btn, gpointer user_data) {
    (void)btn;
    State *st = user_data;
    GtkColorDialog *dlg = gtk_color_dialog_new();
    gtk_color_dialog_set_title(dlg, "Выбор акцентного цвета");
    gtk_color_dialog_set_with_alpha(dlg, FALSE);
    GdkRGBA cur = { 0.18f, 0.50f, 0.90f, 1.0f };
    gdk_rgba_parse(&cur, st->accent);
    gtk_color_dialog_choose_rgba(dlg, GTK_WINDOW(st->win), &cur, NULL, on_color_picked, st);
    g_object_unref(dlg);
}

static void refresh_profiles_ui(State *st);

static void on_apply_builtin_profile(GtkButton *btn, gpointer user_data) {
    State *st = user_data;
    guint idx = GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "builtin-idx"));
    if (idx >= N_BUILTINS) return;
    g_strlcpy(st->mode, BUILTIN_PROFILES[idx].mode, sizeof(st->mode));
    g_strlcpy(st->accent, BUILTIN_PROFILES[idx].accent, sizeof(st->accent));
    save_and_apply_theme(st);
    update_wall_preview(st);
}

static void on_apply_custom_profile(GtkButton *btn, gpointer user_data) {
    State *st = user_data;
    const char *path = g_object_get_data(G_OBJECT(btn), "profile-path");
    if (!path) return;
    char *content = NULL;
    if (!g_file_get_contents(path, &content, NULL, NULL)) return;

    char wall[1024] = { 0 };
    char **lines = g_strsplit(content, "\n", -1);
    for (int i = 0; lines[i]; i++) {
        if (g_str_has_prefix(lines[i], "mode=")) {
            if (g_str_equal(lines[i] + 5, "light") || g_str_equal(lines[i] + 5, "dark"))
                g_strlcpy(st->mode, lines[i] + 5, sizeof(st->mode));
        } else if (g_str_has_prefix(lines[i], "accent=")) {
            if (plume_valid_color(lines[i] + 7))
                g_strlcpy(st->accent, lines[i] + 7, sizeof(st->accent));
        } else if (g_str_has_prefix(lines[i], "wallpaper=")) {
            g_strlcpy(wall, lines[i] + 10, sizeof(wall));
        }
    }
    g_strfreev(lines);
    g_free(content);

    if (!save_and_apply_theme(st)) return;
    if (wall[0] && g_file_test(wall, G_FILE_TEST_IS_REGULAR)) {
        char *dark = get_default_wallpaper_for_mode("dark");
        char *light = get_default_wallpaper_for_mode("light");
        gboolean is_custom = strcmp(wall, dark) != 0 && strcmp(wall, light) != 0;
        g_free(dark);
        g_free(light);
        apply_wallpaper(st, wall, is_custom);
    } else {
        apply_wallpaper(st, NULL, FALSE);
    }
}

static void on_delete_custom_profile(GtkButton *btn, gpointer user_data) {
    State *st = user_data;
    const char *path = g_object_get_data(G_OBJECT(btn), "profile-path");
    if (path) g_unlink(path);
    refresh_profiles_ui(st);
}

static void on_save_profile(GtkButton *btn, gpointer user_data) {
    (void)btn;
    State *st = user_data;
    const char *raw = gtk_editable_get_text(GTK_EDITABLE(st->profile_entry));
    char *name = g_strdup(raw ? raw : "");
    g_strstrip(name);
    if (!*name) {
        g_free(name);
        return;
    }

    char *tdir = get_themes_dir();
    char *fname = g_strdup_printf("theme-%" G_GINT64_FORMAT ".ini", g_get_real_time());
    char *fpath = g_build_filename(tdir, fname, NULL);
    g_free(fname);
    g_free(tdir);

    char *body = g_strdup_printf(
        "name=%s\nmode=%s\naccent=%s\nwallpaper=%s\n",
        name, st->mode, st->accent, st->cur_wall
    );
    g_file_set_contents(fpath, body, -1, NULL);
    g_free(body);
    g_free(fpath);
    g_free(name);

    gtk_editable_set_text(GTK_EDITABLE(st->profile_entry), "");
    refresh_profiles_ui(st);
}

static void refresh_profiles_ui(State *st) {
    GtkWidget *ch;
    while ((ch = gtk_widget_get_first_child(st->profiles_flow)) != NULL) {
        gtk_flow_box_remove(GTK_FLOW_BOX(st->profiles_flow), ch);
    }

    for (guint i = 0; i < N_BUILTINS; i++) {
        GtkWidget *btn = gtk_button_new_with_label(BUILTIN_PROFILES[i].name);
        gtk_widget_add_css_class(btn, "ps-btn");
        g_object_set_data(G_OBJECT(btn), "builtin-idx", GUINT_TO_POINTER(i));
        g_signal_connect(btn, "clicked", G_CALLBACK(on_apply_builtin_profile), st);
        gtk_flow_box_append(GTK_FLOW_BOX(st->profiles_flow), btn);
    }

    char *tdir = get_themes_dir();
    GDir *dir = g_dir_open(tdir, 0, NULL);
    if (dir) {
        const char *entry;
        while ((entry = g_dir_read_name(dir)) != NULL) {
            if (!g_str_has_suffix(entry, ".ini")) continue;
            char *fpath = g_build_filename(tdir, entry, NULL);
            char *content = NULL;
            char *pname = NULL;
            if (g_file_get_contents(fpath, &content, NULL, NULL)) {
                char **lines = g_strsplit(content, "\n", -1);
                for (int i = 0; lines[i]; i++) {
                    if (g_str_has_prefix(lines[i], "name=")) {
                        pname = g_strdup(lines[i] + 5);
                        break;
                    }
                }
                g_strfreev(lines);
                g_free(content);
            }
            if (!pname || !*pname) {
                g_free(pname);
                pname = g_strdup(entry);
            }

            GtkWidget *pill = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
            GtkWidget *abtn = gtk_button_new_with_label(pname);
            gtk_widget_add_css_class(abtn, "ps-btn");
            g_object_set_data_full(G_OBJECT(abtn), "profile-path", g_strdup(fpath), g_free);
            g_signal_connect(abtn, "clicked", G_CALLBACK(on_apply_custom_profile), st);

            GtkWidget *dbtn = gtk_button_new_with_label("×");
            gtk_widget_add_css_class(dbtn, "ps-btn");
            gtk_widget_add_css_class(dbtn, "ps-btn-sm");
            g_object_set_data_full(G_OBJECT(dbtn), "profile-path", g_strdup(fpath), g_free);
            g_signal_connect(dbtn, "clicked", G_CALLBACK(on_delete_custom_profile), st);

            gtk_box_append(GTK_BOX(pill), abtn);
            gtk_box_append(GTK_BOX(pill), dbtn);
            gtk_flow_box_append(GTK_FLOW_BOX(st->profiles_flow), pill);

            g_free(pname);
            g_free(fpath);
        }
        g_dir_close(dir);
    }
    g_free(tdir);
}

/* ==================== Клавиатура ==================== */

static gboolean has_layout(State *st, const char *code) {
    for (guint i = 0; i < st->layouts->len; i++) {
        if (strcmp((const char *)st->layouts->pdata[i], code) == 0)
            return TRUE;
    }
    return FALSE;
}

static void parse_env_file_for_kbd(const char *path, char **out_layout, char **out_opts) {
    g_autofree char *content = NULL;
    if (!g_file_get_contents(path, &content, NULL, NULL)) return;
    g_auto(GStrv) lines = g_strsplit(content, "\n", -1);
    /* Match plume_wayfire.keyboard(): the last assignment in each file
     * wins, and the user's settings take precedence over system defaults. */
    for (gsize i = g_strv_length(lines); i > 0; i--) {
        char *key = lines[i - 1];
        char *value = strchr(key, '=');
        if (!value) continue;
        *value++ = '\0';
        g_strstrip(key);
        g_strstrip(value);
        gsize len = strlen(value);
        if (len >= 2 && (*value == '"' || *value == '\'') && value[len - 1] == *value) {
            value[len - 1] = '\0';
            value++;
        }
        if (!*value) continue;
        if (!*out_layout && g_str_equal(key, "XKB_DEFAULT_LAYOUT"))
            *out_layout = g_strdup(value);
        else if (!*out_opts && g_str_equal(key, "XKB_DEFAULT_OPTIONS"))
            *out_opts = g_strdup(value);
    }
}

static void input_applied(const char *output, gpointer data) {
    gtk_label_set_text(GTK_LABEL(data), output ? "Изменения применены" :
        "Сохранено. Не удалось обновить текущий сеанс.");
}

static gboolean apply_input(gpointer data) {
    State *st = data;
    st->input_timeout = 0;
    const char *argv[] = { "plume-apply-theme",
        st->input_status == st->access_status_label ? "--typography" : "--input", NULL };
    plume_query(st->input_status, argv, input_applied, st->input_status);
    return G_SOURCE_REMOVE;
}

/* Sliders can fire for every pixel. Apply the final values to Wayfire once. */
static void input_saved(State *st, GtkWidget *label, gboolean saved) {
    if (!saved) {
        gtk_label_set_text(GTK_LABEL(label), "Не удалось сохранить настройки");
        return;
    }
    if (!g_getenv("PLUME_RUNTIME")) {
        gtk_label_set_text(GTK_LABEL(label), "Изменения вступят в силу при входе в Plume");
        return;
    }
    if (st->input_timeout) g_source_remove(st->input_timeout);
    st->input_status = label;
    st->input_timeout = g_timeout_add(120, apply_input, st);
}

static void save_and_apply_keyboard(State *st) {
    GString *csv = g_string_new("");
    for (guint i = 0; i < st->layouts->len; i++) {
        if (i > 0) g_string_append_c(csv, ',');
        g_string_append(csv, (const char *)st->layouts->pdata[i]);
    }
    if (csv->len == 0) g_string_append(csv, "us");

    guint t_idx = gtk_drop_down_get_selected(GTK_DROP_DOWN(st->dd_toggle));
    if (t_idx > 3) t_idx = 0;
    const char *toggle = TOGGLE_IDS[t_idx];

    char *cfg = get_config_dir();
    char *kf = g_build_filename(cfg, "keyboard.env", NULL);
    g_free(cfg);

    char *body = g_strdup_printf(
        "XKB_DEFAULT_LAYOUT=%s\nXKB_DEFAULT_OPTIONS=%s\n",
        csv->str, toggle
    );
    gboolean saved = g_file_set_contents(kf, body, -1, NULL);
    g_free(body);
    g_free(kf);
    g_string_free(csv, TRUE);
    input_saved(st, st->kbd_status_lbl, saved);
}

static void refresh_keyboard_ui(State *st);

static void on_move_layout_up(GtkButton *btn, gpointer user_data) {
    State *st = user_data;
    guint idx = GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "layout-idx"));
    if (idx == 0 || idx >= st->layouts->len) return;
    gpointer tmp = st->layouts->pdata[idx - 1];
    st->layouts->pdata[idx - 1] = st->layouts->pdata[idx];
    st->layouts->pdata[idx] = tmp;
    save_and_apply_keyboard(st);
    refresh_keyboard_ui(st);
}

static void on_remove_layout(GtkButton *btn, gpointer user_data) {
    State *st = user_data;
    guint idx = GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "layout-idx"));
    if (st->layouts->len <= 1 || idx >= st->layouts->len) return;
    g_ptr_array_remove_index(st->layouts, idx);
    save_and_apply_keyboard(st);
    refresh_keyboard_ui(st);
}

static void on_add_layout(GtkButton *btn, gpointer user_data) {
    (void)btn;
    State *st = user_data;
    guint sel = gtk_drop_down_get_selected(GTK_DROP_DOWN(st->dd_add_layout));
    if (sel >= st->addable_codes->len || st->layouts->len >= 4) return;
    const char *code = (const char *)st->addable_codes->pdata[sel];
    if (!has_layout(st, code)) {
        g_ptr_array_add(st->layouts, g_strdup(code));
        save_and_apply_keyboard(st);
        refresh_keyboard_ui(st);
    }
}

static void on_toggle_changed(GObject *obj, GParamSpec *pspec, gpointer user_data) {
    (void)obj; (void)pspec;
    State *st = user_data;
    if (st->loading) return;
    save_and_apply_keyboard(st);
}

static void refresh_keyboard_ui(State *st) {
    GtkWidget *ch;
    while ((ch = gtk_widget_get_first_child(st->kbd_list)) != NULL) {
        gtk_list_box_remove(GTK_LIST_BOX(st->kbd_list), ch);
    }

    for (guint i = 0; i < st->layouts->len; i++) {
        const char *code = (const char *)st->layouts->pdata[i];
        GtkWidget *row_box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);

        char *txt = g_strdup_printf("%u. %s", i + 1, layout_display_name(code));
        GtkWidget *lbl = gtk_label_new(txt);
        g_free(txt);
        gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
        gtk_widget_set_hexpand(lbl, TRUE);
        gtk_box_append(GTK_BOX(row_box), lbl);

        if (i > 0) {
            GtkWidget *up = plume_icon_button("go-up-symbolic", "Переместить выше");
            gtk_widget_add_css_class(up, "ps-btn");
            gtk_widget_add_css_class(up, "ps-btn-sm");
            g_object_set_data(G_OBJECT(up), "layout-idx", GUINT_TO_POINTER(i));
            g_signal_connect(up, "clicked", G_CALLBACK(on_move_layout_up), st);
            gtk_box_append(GTK_BOX(row_box), up);
        }

        GtkWidget *del = plume_icon_button("list-remove-symbolic", "Убрать раскладку");
        gtk_widget_add_css_class(del, "ps-btn");
        gtk_widget_add_css_class(del, "ps-btn-sm");
        gtk_widget_set_sensitive(del, st->layouts->len > 1);
        g_object_set_data(G_OBJECT(del), "layout-idx", GUINT_TO_POINTER(i));
        g_signal_connect(del, "clicked", G_CALLBACK(on_remove_layout), st);
        gtk_box_append(GTK_BOX(row_box), del);

        GtkWidget *row = gtk_list_box_row_new();
        gtk_list_box_row_set_selectable(GTK_LIST_BOX_ROW(row), FALSE);
        gtk_list_box_row_set_child(GTK_LIST_BOX_ROW(row), row_box);
        gtk_list_box_append(GTK_LIST_BOX(st->kbd_list), row);
    }

    g_ptr_array_set_size(st->addable_codes, 0);
    GtkStringList *slist = gtk_string_list_new(NULL);
    for (int i = 0; ALL_LAYOUTS[i].code; i++) {
        if (!has_layout(st, ALL_LAYOUTS[i].code)) {
            g_ptr_array_add(st->addable_codes, g_strdup(ALL_LAYOUTS[i].code));
            gtk_string_list_append(slist, ALL_LAYOUTS[i].name);
        }
    }
    gtk_drop_down_set_model(GTK_DROP_DOWN(st->dd_add_layout), G_LIST_MODEL(slist));
    g_object_unref(slist);
    gboolean available = st->addable_codes->len && st->layouts->len < 4;
    gtk_widget_set_sensitive(st->dd_add_layout, available);
    gtk_widget_set_sensitive(st->btn_add_layout, available);
}

static void load_keyboard_prefs(State *st) {
    char *raw_layouts = NULL;
    char *raw_opts = NULL;

    char *cfg = get_config_dir();
    char *kf = g_build_filename(cfg, "keyboard.env", NULL);
    g_free(cfg);
    parse_env_file_for_kbd(kf, &raw_layouts, &raw_opts);
    g_free(kf);
    parse_env_file_for_kbd("/etc/environment", &raw_layouts, &raw_opts);

    g_ptr_array_set_size(st->layouts, 0);
    const char *src = (raw_layouts && *raw_layouts) ? raw_layouts : "us,ru";
    char **parts = g_strsplit(src, ",", -1);
    for (int i = 0; parts[i]; i++) {
        g_strstrip(parts[i]);
        if (st->layouts->len < 4 && *parts[i] && !has_layout(st, parts[i]))
            g_ptr_array_add(st->layouts, g_strdup(parts[i]));
    }
    g_strfreev(parts);
    if (st->layouts->len == 0)
        g_ptr_array_add(st->layouts, g_strdup("us"));

    guint t_idx = 0;
    if (raw_opts) {
        for (guint j = 0; TOGGLE_IDS[j]; j++) {
            if (strcmp(raw_opts, TOGGLE_IDS[j]) == 0) { t_idx = j; break; }
        }
    }
    g_free(raw_layouts);
    g_free(raw_opts);

    st->loading = TRUE;
    gtk_drop_down_set_selected(GTK_DROP_DOWN(st->dd_toggle), t_idx);
    st->loading = FALSE;
    refresh_keyboard_ui(st);
}

/* ==================== Общие виджеты и страницы ==================== */

static void refresh_power(State *st);
static void refresh_workspaces(State *st);
static void refresh_applications(State *st);
static void refresh_wellbeing_status(State *st);
static void refresh_printers(State *st);
static GtkWidget *setting_row(GtkWidget *parent, const char *label, GtkWidget *control);
static GtkWidget *setting_with_hint(const char *title_text,
    const char *description, GtkWidget *control);

static void on_launch_tool(GtkButton *btn, gpointer user_data) {
    (void)user_data;
    const char *cmd = g_object_get_data(G_OBJECT(btn), "tool-cmd");
    if (!cmd) return;
    const char *arg = g_object_get_data(G_OBJECT(btn), "tool-arg");
    if (!plume_start(cmd, arg)) {
        g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("Не удалось открыть %s", cmd);
        gtk_alert_dialog_show(alert, GTK_WINDOW(gtk_widget_get_root(GTK_WIDGET(btn))));
    }
}

static GtkWidget *settings_page(GtkWidget **box) {
    GtkWidget *scroll = gtk_scrolled_window_new();
    *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 16);
    gtk_widget_add_css_class(*box, "ps-page");
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), *box);
    return scroll;
}

static GtkWidget *make_section_title(const char *text) {
    GtkWidget *lbl = gtk_label_new(text);
    gtk_widget_add_css_class(lbl, "ps-title");
    gtk_label_set_wrap(GTK_LABEL(lbl), TRUE);
    gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
    return lbl;
}

static GtkWidget *make_page_header(const char *title_text,
    const char *subtitle_text) {
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_box_append(GTK_BOX(box), make_section_title(title_text));
    if (subtitle_text && *subtitle_text) {
        GtkWidget *sub = gtk_label_new(subtitle_text);
        gtk_widget_add_css_class(sub, "ps-muted");
        gtk_label_set_xalign(GTK_LABEL(sub), 0.0f);
        gtk_label_set_wrap(GTK_LABEL(sub), TRUE);
        gtk_label_set_wrap_mode(GTK_LABEL(sub), PANGO_WRAP_WORD_CHAR);
        gtk_label_set_max_width_chars(GTK_LABEL(sub), 78);
        gtk_box_append(GTK_BOX(box), sub);
    }
    return box;
}

static GtkWidget *make_field_header(const char *title_text,
    const char *hint_text) {
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    GtkWidget *title = gtk_label_new(title_text);
    gtk_widget_add_css_class(title, "ps-card-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_box_append(GTK_BOX(box), title);
    if (hint_text && *hint_text) {
        GtkWidget *hint = gtk_label_new(hint_text);
        gtk_widget_add_css_class(hint, "ps-muted");
        gtk_label_set_xalign(GTK_LABEL(hint), 0.0f);
        gtk_label_set_wrap(GTK_LABEL(hint), TRUE);
        gtk_label_set_wrap_mode(GTK_LABEL(hint), PANGO_WRAP_WORD_CHAR);
        gtk_box_append(GTK_BOX(box), hint);
    }
    return box;
}

static GtkWidget *make_info_row(const char *key, const char *val) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    GtkWidget *k = gtk_label_new(key);
    gtk_widget_add_css_class(k, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(k), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(k), TRUE);
    gtk_label_set_max_width_chars(GTK_LABEL(k), 26);
    gtk_widget_set_size_request(k, 176, -1);

    GtkWidget *v = gtk_label_new(val);
    gtk_label_set_xalign(GTK_LABEL(v), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(v), TRUE);
    gtk_label_set_wrap_mode(GTK_LABEL(v), PANGO_WRAP_WORD_CHAR);
    gtk_label_set_selectable(GTK_LABEL(v), TRUE);

    gtk_box_append(GTK_BOX(row), k);
    gtk_box_append(GTK_BOX(row), v);
    return row;
}

static char *run_command_capture(char *argv[]) {
    char *out = NULL;
    char *err = NULL;
    int status = 0;
    GError *error = NULL;
    gboolean ok = g_spawn_sync(NULL, argv, NULL, G_SPAWN_SEARCH_PATH,
        NULL, NULL, &out, &err, &status, &error);
    if (!ok) {
        g_clear_error(&error);
        g_free(out);
        out = g_strdup("");
    }
    g_free(err);
    return out ? out : g_strdup("");
}

static gboolean run_command_success(char *argv[]) {
    char *out = NULL;
    char *err = NULL;
    int status = 0;
    GError *error = NULL;
    gboolean spawned = g_spawn_sync(NULL, argv, NULL, G_SPAWN_SEARCH_PATH,
        NULL, NULL, &out, &err, &status, &error);
    gboolean success = spawned && g_spawn_check_wait_status(status, &error);
    g_clear_error(&error);
    g_free(out);
    g_free(err);
    return success;
}

static gboolean run_command_background(char *argv[]) {
    GError *error = NULL;
    gboolean started = g_spawn_async(NULL, argv, NULL, G_SPAWN_SEARCH_PATH,
        NULL, NULL, NULL, &error);
    g_clear_error(&error);
    return started;
}

static void clear_box(GtkWidget *box) {
    GtkWidget *child;
    while ((child = gtk_widget_get_first_child(box)) != NULL)
        gtk_box_remove(GTK_BOX(box), child);
}

static void on_modal_cancel(GtkButton *button, gpointer user_data);

static char *read_battery_status(void) {
    GDir *dir = g_dir_open("/sys/class/power_supply", 0, NULL);
    if (!dir) return g_strdup("Данные батареи недоступны");
    const char *entry;
    char *result = NULL;
    while ((entry = g_dir_read_name(dir)) != NULL) {
        char *base = g_build_filename("/sys/class/power_supply", entry, NULL);
        char *type_path = g_build_filename(base, "type", NULL);
        char *type = NULL;
        g_file_get_contents(type_path, &type, NULL, NULL);
        g_free(type_path);
        if (!type || !g_str_has_prefix(type, "Battery")) {
            g_free(type);
            g_free(base);
            continue;
        }
        g_free(type);
        char *capacity_path = g_build_filename(base, "capacity", NULL);
        char *status_path = g_build_filename(base, "status", NULL);
        char *capacity = NULL, *status = NULL;
        g_file_get_contents(capacity_path, &capacity, NULL, NULL);
        g_file_get_contents(status_path, &status, NULL, NULL);
        if (capacity) g_strstrip(capacity);
        if (status) g_strstrip(status);
        const char *translated = "Состояние неизвестно";
        if (g_strcmp0(status, "Charging") == 0) translated = "Заряжается";
        else if (g_strcmp0(status, "Discharging") == 0) translated = "Разряжается";
        else if (g_strcmp0(status, "Full") == 0) translated = "Полностью заряжена";
        else if (g_strcmp0(status, "Not charging") == 0) translated = "Не заряжается";
        result = g_strdup_printf("%s%% · %s", capacity ? capacity : "?", translated);
        g_free(capacity);
        g_free(status);
        g_free(capacity_path);
        g_free(status_path);
        g_free(base);
        break;
    }
    g_dir_close(dir);
    return result ? result : g_strdup("Батарея не обнаружена");
}

static const char *const power_profiles[] = { "power-saver", "balanced", "performance" };

static void set_choice(GtkWidget *button, gboolean selected) {
    if (selected) gtk_widget_add_css_class(button, "ps-choice");
    else gtk_widget_remove_css_class(button, "ps-choice");
    gtk_accessible_update_state(GTK_ACCESSIBLE(button), GTK_ACCESSIBLE_STATE_PRESSED,
        selected ? GTK_ACCESSIBLE_TRISTATE_TRUE : GTK_ACCESSIBLE_TRISTATE_FALSE, -1);
}

static void power_loaded(const char *output, gpointer data) {
    State *st = data;
    st->power_pending = FALSE;
    g_auto(GStrv) lines = g_strsplit(output ? output : "", "\n", -1);
    gboolean supported[G_N_ELEMENTS(power_profiles)] = { FALSE };
    int current = -1;
    for (guint i = 0; lines[i]; i++) {
        char *line = g_strstrip(lines[i]);
        gboolean active = *line == '*';
        if (active) line = g_strstrip(line + 1);
        if (!g_str_has_suffix(line, ":")) continue;
        line[strlen(line) - 1] = '\0';
        for (guint j = 0; j < G_N_ELEMENTS(power_profiles); j++) {
            if (!g_str_equal(line, power_profiles[j])) continue;
            supported[j] = TRUE;
            if (active) current = (int)j;
        }
    }
    for (guint i = 0; i < G_N_ELEMENTS(power_profiles); i++) {
        GtkWidget *button = st->power_profile_buttons[i];
        gtk_widget_set_visible(button, supported[i]);
        set_choice(button, current == (int)i);
    }
    gtk_widget_set_visible(GTK_WIDGET(gtk_widget_get_parent(st->power_profile_buttons[0])),
        current >= 0);
    gtk_label_set_text(GTK_LABEL(st->power_profile_label), current < 0
        ? "Профили питания недоступны" : "");
    gtk_widget_set_visible(st->power_profile_label, current < 0);
}

static void refresh_power(State *st) {
    if (st->power_pending) return;
    st->power_pending = TRUE;
    g_autofree char *battery = read_battery_status();
    gtk_label_set_text(GTK_LABEL(st->power_status_label), battery);
    const char *argv[] = { "powerprofilesctl", "list", NULL };
    plume_query(st->power_profile_label, argv, power_loaded, st);
}

static void power_changed(const char *output, gpointer data) {
    State *st = data;
    st->power_pending = FALSE;
    if (output) refresh_power(st);
    else {
        gtk_label_set_text(GTK_LABEL(st->power_profile_label), "Не удалось сменить профиль питания");
        gtk_widget_set_visible(st->power_profile_label, TRUE);
    }
}

static void on_power_profile(GtkButton *button, gpointer user_data) {
    State *st = user_data;
    if (st->power_pending) return;
    st->power_pending = TRUE;
    const char *profile = g_object_get_data(G_OBJECT(button), "power-profile");
    const char *argv[] = { "powerprofilesctl", "set", profile, NULL };
    plume_query(st->power_profile_label, argv, power_changed, st);
}

static void on_power_refresh(GtkButton *button, gpointer user_data) {
    (void)button;
    refresh_power(user_data);
}

static void workspace_loaded(const char *output, gpointer data) {
    State *st = data;
    st->workspace_pending = FALSE;
    int active = output && output[0] >= '1' && output[0] <= '5' && !output[1]
        ? output[0] - '1' : -1;
    for (int i = 0; i < 5; i++) {
        set_choice(st->workspace_buttons[i], i == active);
        gtk_widget_set_sensitive(st->workspace_buttons[i], active >= 0);
    }
    g_autofree char *status = active >= 0
        ? g_strdup_printf("Текущий рабочий стол — %d", active + 1)
        : g_strdup("Рабочие столы недоступны");
    gtk_label_set_text(GTK_LABEL(st->workspace_status_label), status);
}

static void refresh_workspaces(State *st) {
    if (st->workspace_pending) return;
    st->workspace_pending = TRUE;
    const char *argv[] = { "plume-ws", "current", NULL };
    plume_query(st->workspace_status_label, argv, workspace_loaded, st);
}

static void workspace_changed(const char *output, gpointer data) {
    State *st = data;
    st->workspace_pending = FALSE;
    if (output) refresh_workspaces(st);
    else gtk_label_set_text(GTK_LABEL(st->workspace_status_label),
        "Не удалось переключить рабочий стол");
}

static void on_workspace_selected(GtkButton *button, gpointer user_data) {
    State *st = user_data;
    guint index = GPOINTER_TO_UINT(
        g_object_get_data(G_OBJECT(button), "workspace-index"));
    if (index < 1 || index > 5) return;
    char value[8];
    g_snprintf(value, sizeof(value), "%u", index);
    if (st->workspace_pending) return;
    st->workspace_pending = TRUE;
    const char *argv[] = { "plume-ws", "set", value, NULL };
    plume_query(st->workspace_status_label, argv, workspace_changed, st);
}

static void on_workspace_refresh(GtkButton *button, gpointer user_data) {
    (void)button;
    refresh_workspaces(user_data);
}

static void on_settings_active_changed(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)pspec;
    State *st = user_data;
    if (!gtk_window_is_active(GTK_WINDOW(object))) return;
    const char *page = gtk_stack_get_visible_child_name(GTK_STACK(st->stack));
    if (g_strcmp0(page, "multitasking") == 0)
        refresh_workspaces(st);
}

static char *safe_desktop_filename(const char *prefix, const char *value) {
    char *safe = g_strdup(value && *value ? value : "application");
    for (char *p = safe; *p; p++)
        if (!g_ascii_isalnum(*p) && *p != '-' && *p != '_' && *p != '.')
            *p = '-';
    char *result = g_strdup_printf("%s-%s%s", prefix, safe,
        g_str_has_suffix(safe, ".desktop") ? "" : ".desktop");
    g_free(safe);
    return result;
}

static void refresh_autostart(State *st);

static void on_modal_cancel(GtkButton *button, gpointer user_data) {
    (void)button;
    gtk_window_destroy(GTK_WINDOW(user_data));
}

static void confirm_autostart_delete(GObject *source, GAsyncResult *result, gpointer data) {
    State *st = data;
    int answer = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(source), result, NULL);
    if (answer != 1) return;
    GFile *file = g_object_get_data(source, "file");
    g_autoptr(GError) error = NULL;
    if (!g_file_delete(file, NULL, &error)) show_error(st, error->message);
    refresh_autostart(st);
}

static void delete_autostart(GtkButton *button, gpointer data) {
    State *st = data;
    const char *filename = g_object_get_data(G_OBJECT(button), "filename");
    const char *name = g_object_get_data(G_OBJECT(button), "name");
    g_autoptr(GtkAlertDialog) dialog = gtk_alert_dialog_new("Убрать «%s» из автозапуска?", name);
    GFile *file = g_file_new_build_filename(g_get_user_config_dir(), "autostart", filename, NULL);
    g_object_set_data_full(G_OBJECT(dialog), "file", file, g_object_unref);
    const char *buttons[] = { "Отмена", "Убрать", NULL };
    gtk_alert_dialog_set_buttons(dialog, buttons);
    gtk_alert_dialog_set_detail(dialog, "Будет удалена только пользовательская запись автозапуска.");
    gtk_alert_dialog_set_cancel_button(dialog, 0);
    gtk_alert_dialog_set_default_button(dialog, 0);
    gtk_alert_dialog_choose(dialog, GTK_WINDOW(st->win), NULL, confirm_autostart_delete, st);
}

static void toggle_autostart(GtkButton *button, gpointer data) {
    State *st = data;
    const char *filename = g_object_get_data(G_OBJECT(button), "filename");
    gboolean system = GPOINTER_TO_INT(g_object_get_data(G_OBJECT(button), "system"));
    gboolean enable = GPOINTER_TO_INT(g_object_get_data(G_OBJECT(button), "enable"));
    g_autoptr(GError) error = NULL;
    if (!plume_startup_toggle(filename, system, enable, &error)) show_error(st, error->message);
    refresh_autostart(st);
}

static GtkWidget *make_autostart_row(State *st, const PlumeStartup *entry) {
    GAppInfo *app = G_APP_INFO(entry->app);
    const char *name = g_app_info_get_display_name(app);
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    gtk_widget_add_css_class(row, "ps-card");
    GIcon *icon = g_app_info_get_icon(app);
    GtkWidget *image = icon ? gtk_image_new_from_gicon(icon) :
        gtk_image_new_from_icon_name("application-x-executable-symbolic");
    gtk_image_set_pixel_size(GTK_IMAGE(image), 28);
    gtk_box_append(GTK_BOX(row), image);
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_set_hexpand(text, TRUE);
    GtkWidget *title = plume_label(name, "ps-card-title");
    gtk_label_set_ellipsize(GTK_LABEL(title), PANGO_ELLIPSIZE_END);
    gtk_widget_set_tooltip_text(title, g_app_info_get_commandline(app));
    const char *origin = entry->system ? "Системное" : "Пользовательское";
    g_autofree char *state = g_strdup_printf("%s · %s", origin,
        entry->enabled ? "Включено" : "Отключено");
    gtk_box_append(GTK_BOX(text), title);
    gtk_box_append(GTK_BOX(text), plume_label(state, "ps-muted"));
    gtk_box_append(GTK_BOX(row), text);
    GtkWidget *toggle = gtk_button_new_with_label(entry->enabled ? "Отключить" : "Включить");
    gtk_widget_add_css_class(toggle, "ps-btn");
    gtk_widget_set_valign(toggle, GTK_ALIGN_CENTER);
    g_object_set_data_full(G_OBJECT(toggle), "filename", g_strdup(entry->filename), g_free);
    g_object_set_data(G_OBJECT(toggle), "system", GINT_TO_POINTER(entry->system));
    g_object_set_data(G_OBJECT(toggle), "enable", GINT_TO_POINTER(!entry->enabled));
    g_signal_connect(toggle, "clicked", G_CALLBACK(toggle_autostart), st);
    gtk_box_append(GTK_BOX(row), toggle);
    if (!entry->system) {
        GtkWidget *remove = plume_icon_button("user-trash-symbolic", "Убрать из автозапуска");
        g_object_set_data_full(G_OBJECT(remove), "filename", g_strdup(entry->filename), g_free);
        g_object_set_data_full(G_OBJECT(remove), "name", g_strdup(name), g_free);
        g_signal_connect(remove, "clicked", G_CALLBACK(delete_autostart), st);
        gtk_box_append(GTK_BOX(row), remove);
    }
    return row;
}

static void refresh_autostart(State *st) {
    if (!st->autostart_list) return;
    clear_box(st->autostart_list);
    g_autoptr(GPtrArray) entries = plume_startup_entries();
    guint enabled = 0;
    for (guint i = 0; i < entries->len; i++) {
        const PlumeStartup *entry = g_ptr_array_index(entries, i);
        gtk_box_append(GTK_BOX(st->autostart_list), make_autostart_row(st, entry));
        if (entry->enabled) enabled++;
    }
    g_autofree char *status = entries->len ?
        g_strdup_printf("Включено %u из %u", enabled, entries->len) :
        g_strdup("В автозапуске пока нет приложений");
    gtk_label_set_text(GTK_LABEL(st->autostart_status_label), status);
}

static void refresh_applications(State *st) {
    for (guint i = 0; i < G_N_ELEMENTS(default_apps); i++) {
        GAppInfo *app = g_app_info_get_default_for_type(default_apps[i].types[0], FALSE);
        gtk_label_set_text(GTK_LABEL(st->default_app_labels[i]),
            app ? g_app_info_get_display_name(app) : "Не выбрано");
        if (app) g_object_unref(app);
    }

    refresh_autostart(st);
}

static void on_default_app_picked(GtkButton *button, gpointer user_data) {
    GtkWidget *window = GTK_WIDGET(user_data);
    State *st = g_object_get_data(G_OBJECT(window), "state");
    const char *content_type = g_object_get_data(G_OBJECT(window), "content-type");
    GAppInfo *app = g_object_get_data(G_OBJECT(button), "app-info");
    if (app && content_type) {
        g_autoptr(GError) error = NULL;
        for (guint i = 0; i < G_N_ELEMENTS(default_apps); i++) {
            const char *const *types = default_apps[i].types;
            if (!g_str_equal(content_type, types[0])) continue;
            for (guint j = 0; types[j]; j++) {
                if (!g_app_info_set_as_default_for_type(app, types[j], &error)) {
                    g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("Не удалось изменить приложение");
                    gtk_alert_dialog_set_detail(alert, error->message);
                    gtk_alert_dialog_show(alert, GTK_WINDOW(window));
                    return;
                }
            }
            break;
        }
    }
    gtk_window_destroy(GTK_WINDOW(window));
    if (st) refresh_applications(st);
}

static gint compare_app_names(gconstpointer a, gconstpointer b) {
    return g_utf8_collate(g_app_info_get_display_name(G_APP_INFO((gpointer)a)),
        g_app_info_get_display_name(G_APP_INFO((gpointer)b)));
}

static void on_choose_default_app(GtkButton *button, gpointer user_data) {
    State *st = user_data;
    const char *content_type = g_object_get_data(
        G_OBJECT(button), "content-type");
    if (!content_type) return;

    GList *apps = g_app_info_get_all_for_type(content_type);
    if (!apps) apps = g_app_info_get_all();
    apps = g_list_sort(apps, compare_app_names);

    GtkWidget *window = plume_dialog_window(st->win, "Выбор приложения по умолчанию", 440, -1);

    GtkWidget *outer = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_set_margin_top(outer, 16);
    gtk_widget_set_margin_bottom(outer, 16);
    gtk_widget_set_margin_start(outer, 16);
    gtk_widget_set_margin_end(outer, 16);

    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scroll),
        GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_propagate_natural_height(GTK_SCROLLED_WINDOW(scroll), TRUE);
    gtk_scrolled_window_set_max_content_height(GTK_SCROLLED_WINDOW(scroll), 320);
    gtk_widget_set_vexpand(scroll, TRUE);

    GtkWidget *list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    for (GList *item = apps; item; item = item->next) {
        GAppInfo *app = G_APP_INFO(item->data);
        if (!g_app_info_should_show(app)) continue;
        GtkWidget *choice = gtk_button_new();
        gtk_widget_add_css_class(choice, "ps-btn");
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
        GIcon *icon = g_app_info_get_icon(app);
        GtkWidget *img = icon ? gtk_image_new_from_gicon(icon)
                              : gtk_image_new_from_icon_name("application-x-executable");
        gtk_image_set_pixel_size(GTK_IMAGE(img), 24);
        GtkWidget *lbl = gtk_label_new(g_app_info_get_display_name(app));
        gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
        gtk_label_set_ellipsize(GTK_LABEL(lbl), PANGO_ELLIPSIZE_END);
        gtk_widget_set_hexpand(lbl, TRUE);
        gtk_box_append(GTK_BOX(row), img);
        gtk_box_append(GTK_BOX(row), lbl);
        gtk_button_set_child(GTK_BUTTON(choice), row);
        g_object_set_data_full(G_OBJECT(choice), "app-info",
            g_object_ref(app), g_object_unref);
        g_signal_connect(choice, "clicked",
            G_CALLBACK(on_default_app_picked), window);
        gtk_box_append(GTK_BOX(list), choice);
    }
    g_list_free_full(apps, g_object_unref);
    if (!gtk_widget_get_first_child(list))
        gtk_box_append(GTK_BOX(list), plume_label("Подходящих приложений нет", "ps-muted"));

    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), list);
    gtk_box_append(GTK_BOX(outer), scroll);

    GtkWidget *cancel_btn = gtk_button_new_with_label("Отмена");
    gtk_widget_add_css_class(cancel_btn, "ps-btn");
    gtk_widget_set_halign(cancel_btn, GTK_ALIGN_END);
    g_signal_connect(cancel_btn, "clicked", G_CALLBACK(on_modal_cancel), window);
    gtk_box_append(GTK_BOX(outer), cancel_btn);

    gtk_window_set_child(GTK_WINDOW(window), outer);
    g_object_set_data(G_OBJECT(window), "state", st);
    g_object_set_data_full(G_OBJECT(window), "content-type",
        g_strdup(content_type), g_free);
    gtk_window_present(GTK_WINDOW(window));
}

static void on_add_installed_app_accept(GtkButton *button, gpointer user_data) {
    (void)button;
    GtkWidget *window = GTK_WIDGET(user_data);
    State *st = g_object_get_data(G_OBJECT(window), "state");
    GtkDropDown *dropdown = g_object_get_data(G_OBJECT(window), "app-dropdown");
    GPtrArray *apps = g_object_get_data(G_OBJECT(window), "app-list");
    guint selected = gtk_drop_down_get_selected(dropdown);
    if (apps && selected < apps->len) {
        GAppInfo *app = g_ptr_array_index(apps, selected);
        const char *name = g_app_info_get_display_name(app);
        const char *command = g_app_info_get_commandline(app);
        const char *id = g_app_info_get_id(app);
        if (name && command) {
            g_autofree char *filename = safe_desktop_filename("plume", id ? id : name);
            g_autoptr(GError) error = NULL;
            gboolean terminal = G_IS_DESKTOP_APP_INFO(app) &&
                g_desktop_app_info_get_boolean(G_DESKTOP_APP_INFO(app), "Terminal");
            if (!plume_startup_create(filename, name, command, terminal, &error)) {
                g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("%s",
                    g_error_matches(error, G_IO_ERROR, G_IO_ERROR_EXISTS) ?
                    "Приложение уже добавлено" : error->message);
                gtk_alert_dialog_show(alert, GTK_WINDOW(window));
                return;
            }
        }
    }
    gtk_window_destroy(GTK_WINDOW(window));
    if (st) refresh_autostart(st);
}

static void on_add_installed_app(GtkButton *button, gpointer user_data) {
    (void)button;
    State *st = user_data;
    GtkWidget *window = plume_dialog_window(st->win, "Добавить приложение в автозапуск", 420, -1);

    GtkStringList *names = gtk_string_list_new(NULL);
    GPtrArray *apps = g_ptr_array_new_with_free_func(g_object_unref);
    GList *all = g_list_sort(g_app_info_get_all(), compare_app_names);
    for (GList *item = all; item; item = item->next) {
        GAppInfo *app = item->data;
        if (!g_app_info_should_show(app) || !g_app_info_get_commandline(app)) {
            g_object_unref(app);
            continue;
        }
        gtk_string_list_append(names, g_app_info_get_display_name(app));
        g_ptr_array_add(apps, app);
    }
    g_list_free(all);

    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_set_margin_top(box, 20);
    gtk_widget_set_margin_bottom(box, 20);
    gtk_widget_set_margin_start(box, 20);
    gtk_widget_set_margin_end(box, 20);

    GtkWidget *hint = gtk_label_new("Выбери приложение для запуска при входе в Plume");
    gtk_widget_add_css_class(hint, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(hint), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(hint), TRUE);
    gtk_box_append(GTK_BOX(box), hint);

    GtkWidget *dropdown = gtk_drop_down_new(G_LIST_MODEL(names), NULL);
    gtk_drop_down_set_enable_search(GTK_DROP_DOWN(dropdown), TRUE);
    gtk_widget_set_hexpand(dropdown, TRUE);
    gtk_box_append(GTK_BOX(box), dropdown);

    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_halign(actions, GTK_ALIGN_END);
    GtkWidget *cancel_btn = gtk_button_new_with_label("Отмена");
    gtk_widget_add_css_class(cancel_btn, "ps-btn");
    GtkWidget *ok_btn = gtk_button_new_with_label("Добавить");
    gtk_widget_add_css_class(ok_btn, "ps-btn-primary");
    gtk_box_append(GTK_BOX(actions), cancel_btn);
    gtk_box_append(GTK_BOX(actions), ok_btn);
    gtk_box_append(GTK_BOX(box), actions);

    gtk_window_set_child(GTK_WINDOW(window), box);
    g_object_set_data(G_OBJECT(window), "state", st);
    g_object_set_data(G_OBJECT(window), "app-dropdown", dropdown);
    g_object_set_data_full(G_OBJECT(window), "app-list", apps,
        (GDestroyNotify)g_ptr_array_unref);
    g_signal_connect(cancel_btn, "clicked", G_CALLBACK(on_modal_cancel), window);
    g_signal_connect(ok_btn, "clicked",
        G_CALLBACK(on_add_installed_app_accept), window);
    gtk_window_present(GTK_WINDOW(window));
}

static void on_add_command_accept(GtkButton *button, gpointer user_data) {
    (void)button;
    GtkWidget *window = GTK_WIDGET(user_data);
    State *st = g_object_get_data(G_OBJECT(window), "state");
    GtkEditable *name_entry = g_object_get_data(G_OBJECT(window), "name-entry");
    GtkEditable *command_entry = g_object_get_data(G_OBJECT(window), "command-entry");
    GtkCheckButton *terminal = g_object_get_data(G_OBJECT(window), "terminal-check");
    const char *name = gtk_editable_get_text(name_entry);
    const char *command = gtk_editable_get_text(command_entry);
    if (name && *name && command && *command) {
        char stamp[32];
        g_snprintf(stamp, sizeof(stamp), "command-%" G_GINT64_FORMAT,
            g_get_real_time());
        g_autofree char *filename = safe_desktop_filename("plume", stamp);
        g_autoptr(GError) error = NULL;
        if (!plume_startup_create(filename, name, command, gtk_check_button_get_active(terminal), &error)) {
            g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("%s", error->message);
            gtk_alert_dialog_show(alert, GTK_WINDOW(window));
            return;
        }
    } else {
        gtk_widget_grab_focus(GTK_WIDGET(name && *name ? command_entry : name_entry));
        return;
    }
    gtk_window_destroy(GTK_WINDOW(window));
    if (st) refresh_autostart(st);
}

static void on_add_command(GtkButton *button, gpointer user_data) {
    (void)button;
    State *st = user_data;
    GtkWidget *window = plume_dialog_window(st->win, "Добавить команду в автозапуск", 440, -1);

    GtkWidget *form = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_set_margin_top(form, 20);
    gtk_widget_set_margin_bottom(form, 20);
    gtk_widget_set_margin_start(form, 20);
    gtk_widget_set_margin_end(form, 20);
    GtkWidget *name = gtk_entry_new();
    gtk_widget_add_css_class(name, "ps-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(name), "Название (например, Синхронизация)");
    GtkWidget *command = gtk_entry_new();
    gtk_widget_add_css_class(command, "ps-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(command), "Команда запуска");
    GtkWidget *terminal = gtk_check_button_new_with_label(
        "Запускать в окне терминала");
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_halign(actions, GTK_ALIGN_END);
    GtkWidget *cancel_btn = gtk_button_new_with_label("Отмена");
    gtk_widget_add_css_class(cancel_btn, "ps-btn");
    GtkWidget *ok_btn = gtk_button_new_with_label("Добавить");
    gtk_widget_add_css_class(ok_btn, "ps-btn-primary");
    gtk_box_append(GTK_BOX(actions), cancel_btn);
    gtk_box_append(GTK_BOX(actions), ok_btn);

    gtk_box_append(GTK_BOX(form), name);
    gtk_box_append(GTK_BOX(form), command);
    gtk_box_append(GTK_BOX(form), terminal);
    gtk_box_append(GTK_BOX(form), actions);
    gtk_window_set_child(GTK_WINDOW(window), form);

    g_object_set_data(G_OBJECT(window), "state", st);
    g_object_set_data(G_OBJECT(window), "name-entry", name);
    g_object_set_data(G_OBJECT(window), "command-entry", command);
    g_object_set_data(G_OBJECT(window), "terminal-check", terminal);
    g_signal_connect(cancel_btn, "clicked", G_CALLBACK(on_modal_cancel), window);
    g_signal_connect(ok_btn, "clicked", G_CALLBACK(on_add_command_accept), window);
    gtk_window_present(GTK_WINDOW(window));
}

static void on_notifications_test(GtkButton *button, gpointer user_data) {
    (void)button;
    (void)user_data;
    char *argv[] = {
        "notify-send", "Plume", "Тестовое уведомление работает", NULL
    };
    char *ignored = run_command_capture(argv);
    g_free(ignored);
}

static void on_notifications_dismiss(GtkButton *button, gpointer user_data) {
    (void)button;
    (void)user_data;
    char *argv[] = { "makoctl", "dismiss", "-a", NULL };
    char *ignored = run_command_capture(argv);
    g_free(ignored);
}

static void on_notifications_restore(GtkButton *button, gpointer user_data) {
    (void)button;
    (void)user_data;
    char *argv[] = { "makoctl", "restore", NULL };
    char *ignored = run_command_capture(argv);
    g_free(ignored);
}

static char *get_search_prefs_path(void) {
    char *dir = get_config_dir();
    char *path = g_build_filename(dir, "search.ini", NULL);
    g_free(dir);
    return path;
}

static void load_search_prefs(gboolean *descriptions, gboolean *commands) {
    *descriptions = TRUE;
    *commands = FALSE;
    char *path = get_search_prefs_path();
    GKeyFile *key = g_key_file_new();
    if (g_key_file_load_from_file(key, path, G_KEY_FILE_NONE, NULL)) {
        GError *error = NULL;
        gboolean value = g_key_file_get_boolean(
            key, "Search", "descriptions", &error);
        if (!error) *descriptions = value;
        g_clear_error(&error);
        value = g_key_file_get_boolean(key, "Search", "commands", &error);
        if (!error) *commands = value;
        g_clear_error(&error);
    }
    g_key_file_unref(key);
    g_free(path);
}

static void save_search_prefs(State *st) {
    GKeyFile *key = g_key_file_new();
    g_key_file_set_boolean(key, "Search", "descriptions",
        gtk_switch_get_active(GTK_SWITCH(st->search_descriptions_switch)));
    g_key_file_set_boolean(key, "Search", "commands",
        gtk_switch_get_active(GTK_SWITCH(st->search_commands_switch)));
    gsize length = 0;
    char *data = g_key_file_to_data(key, &length, NULL);
    char *path = get_search_prefs_path();
    g_file_set_contents(path, data, length, NULL);
    g_free(path);
    g_free(data);
    g_key_file_unref(key);
}

static void on_search_source_changed(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)object;
    (void)pspec;
    State *st = user_data;
    if (st->search_loading) return;
    save_search_prefs(st);
}

static void on_search_reset(GtkButton *button, gpointer user_data) {
    (void)button;
    State *st = user_data;
    st->search_loading = TRUE;
    gtk_switch_set_active(GTK_SWITCH(st->search_descriptions_switch), TRUE);
    gtk_switch_set_active(GTK_SWITCH(st->search_commands_switch), FALSE);
    st->search_loading = FALSE;
    save_search_prefs(st);
}

/* ==================== Благополучие ==================== */

static const guint WELLBEING_INTERVALS[] = { 20, 30, 45, 60 };

static char *get_wellbeing_prefs_path(void) {
    char *dir = get_config_dir();
    char *path = g_build_filename(dir, "wellbeing.ini", NULL);
    g_free(dir);
    return path;
}

static void load_wellbeing_prefs(gboolean *enabled, guint *interval) {
    *enabled = FALSE;
    *interval = 30;
    char *path = get_wellbeing_prefs_path();
    GKeyFile *key = g_key_file_new();
    if (g_key_file_load_from_file(key, path, G_KEY_FILE_NONE, NULL)) {
        GError *error = NULL;
        gboolean stored_enabled = g_key_file_get_boolean(
            key, "Wellbeing", "enabled", &error);
        if (!error) *enabled = stored_enabled;
        g_clear_error(&error);
        gint stored_interval = g_key_file_get_integer(
            key, "Wellbeing", "interval_minutes", &error);
        if (!error && stored_interval >= 5 && stored_interval <= 240)
            *interval = (guint)stored_interval;
        g_clear_error(&error);
    }
    g_key_file_unref(key);
    g_free(path);
}

static void write_break_timer(guint interval) {
    char *user_cfg = g_build_filename(g_get_user_config_dir(),
        "systemd", "user", NULL);
    g_mkdir_with_parents(user_cfg, 0755);
    char *service_path = g_build_filename(user_cfg,
        "plume-break-reminder.service", NULL);
    char *timer_path = g_build_filename(user_cfg,
        "plume-break-reminder.timer", NULL);
    const char *service =
        "[Unit]\nDescription=Plume break reminder\n\n"
        "[Service]\nType=oneshot\n"
        "ExecStart=/usr/bin/env notify-send -a Plume "
        "'Пора сделать перерыв' 'Отведи взгляд от экрана, встань и немного разомнись.'\n";
    char *timer = g_strdup_printf(
        "[Unit]\nDescription=Plume periodic break reminder\n\n"
        "[Timer]\nOnActiveSec=%umin\nOnUnitActiveSec=%umin\n"
        "AccuracySec=30s\n\n[Install]\nWantedBy=timers.target\n",
        interval, interval);
    g_file_set_contents(service_path, service, -1, NULL);
    g_file_set_contents(timer_path, timer, -1, NULL);
    g_free(timer);
    g_free(timer_path);
    g_free(service_path);
    g_free(user_cfg);
}

static void refresh_wellbeing_status(State *st) {
    char *argv[] = { "systemctl", "--user", "is-active",
        "plume-break-reminder.timer", NULL };
    char *output = run_command_capture(argv);
    gboolean active = g_str_has_prefix(output, "active");
    gtk_label_set_text(GTK_LABEL(st->wellbeing_status_label), active
        ? "Напоминания запущены"
        : "Напоминания выключены");
    g_free(output);
}

static void save_and_apply_wellbeing(State *st) {
    gboolean enabled = gtk_switch_get_active(
        GTK_SWITCH(st->wellbeing_switch));
    if (st->wellbeing_interval)
        gtk_widget_set_sensitive(st->wellbeing_interval, enabled);
    guint selected = gtk_drop_down_get_selected(
        GTK_DROP_DOWN(st->wellbeing_interval));
    if (selected >= G_N_ELEMENTS(WELLBEING_INTERVALS)) selected = 1;
    guint interval = WELLBEING_INTERVALS[selected];

    GKeyFile *key = g_key_file_new();
    g_key_file_set_boolean(key, "Wellbeing", "enabled", enabled);
    g_key_file_set_integer(key, "Wellbeing", "interval_minutes", interval);
    gsize length = 0;
    char *data = g_key_file_to_data(key, &length, NULL);
    char *path = get_wellbeing_prefs_path();
    g_file_set_contents(path, data, length, NULL);
    g_free(path);
    g_free(data);
    g_key_file_unref(key);

    write_break_timer(interval);
    char *reload_argv[] = { "systemctl", "--user", "daemon-reload", NULL };
    char *ignored = run_command_capture(reload_argv);
    g_free(ignored);
    if (enabled) {
        char *enable_argv[] = { "systemctl", "--user", "enable", "--now",
            "plume-break-reminder.timer", NULL };
        ignored = run_command_capture(enable_argv);
        g_free(ignored);
        char *restart_argv[] = { "systemctl", "--user", "restart",
            "plume-break-reminder.timer", NULL };
        ignored = run_command_capture(restart_argv);
        g_free(ignored);
    } else {
        char *disable_argv[] = { "systemctl", "--user", "disable", "--now",
            "plume-break-reminder.timer", NULL };
        ignored = run_command_capture(disable_argv);
        g_free(ignored);
    }
    refresh_wellbeing_status(st);
}

static void on_wellbeing_enabled(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)object;
    (void)pspec;
    State *st = user_data;
    if (st->wellbeing_loading) return;
    save_and_apply_wellbeing(st);
}

static void on_wellbeing_interval_changed(GObject *object,
    GParamSpec *pspec, gpointer user_data) {
    (void)object;
    (void)pspec;
    State *st = user_data;
    if (!st->wellbeing_loading) save_and_apply_wellbeing(st);
}

static void on_wellbeing_test(GtkButton *button, gpointer user_data) {
    (void)button;
    (void)user_data;
    char *argv[] = { "notify-send", "-a", "Plume",
        "Пора сделать перерыв",
        "Отведи взгляд от экрана, встань и немного разомнись.", NULL };
    char *ignored = run_command_capture(argv);
    g_free(ignored);
}

/* ==================== Мышь и сенсорная панель ==================== */

static char *get_mouse_prefs_path(void) {
    char *dir = get_config_dir();
    char *path = g_build_filename(dir, "mouse.ini", NULL);
    g_free(dir);
    return path;
}

static void load_mouse_prefs(double *mouse_speed, double *mouse_scroll_speed,
    double *touchpad_speed, double *touchpad_scroll_speed,
    gboolean *natural_scroll, gboolean *tap_to_click,
    gboolean *disable_while_typing) {
    *mouse_speed = 0.0;
    *mouse_scroll_speed = 1.0;
    *touchpad_speed = 0.0;
    *touchpad_scroll_speed = 1.0;
    *natural_scroll = FALSE;
    *tap_to_click = TRUE;
    *disable_while_typing = TRUE;
    char *path = get_mouse_prefs_path();
    GKeyFile *key = g_key_file_new();
    if (g_key_file_load_from_file(key, path, G_KEY_FILE_NONE, NULL)) {
        GError *error = NULL;
#define READ_DOUBLE(name, target, low, high) do { \
        double value = g_key_file_get_double(key, "Input", name, &error); \
        if (!error && isfinite(value)) *(target) = CLAMP(value, low, high); \
        g_clear_error(&error); \
    } while (0)
#define READ_BOOL(name, target) do { \
        gboolean value = g_key_file_get_boolean(key, "Input", name, &error); \
        if (!error) *(target) = value; \
        g_clear_error(&error); \
    } while (0)
        READ_DOUBLE("mouse_cursor_speed", mouse_speed, -1.0, 1.0);
        READ_DOUBLE("mouse_scroll_speed", mouse_scroll_speed, 0.1, 3.0);
        READ_DOUBLE("touchpad_cursor_speed", touchpad_speed, -1.0, 1.0);
        READ_DOUBLE("touchpad_scroll_speed", touchpad_scroll_speed, 0.1, 3.0);
        READ_BOOL("natural_scroll", natural_scroll);
        READ_BOOL("tap_to_click", tap_to_click);
        READ_BOOL("disable_touchpad_while_typing", disable_while_typing);
#undef READ_DOUBLE
#undef READ_BOOL
    }
    g_key_file_unref(key);
    g_free(path);
}

static void save_and_apply_mouse(State *st) {
    double mouse_speed = gtk_range_get_value(GTK_RANGE(st->mouse_speed_scale));
    double mouse_scroll_speed = gtk_range_get_value(
        GTK_RANGE(st->mouse_scroll_scale));
    double touchpad_speed = gtk_range_get_value(
        GTK_RANGE(st->touchpad_speed_scale));
    double touchpad_scroll_speed = gtk_range_get_value(
        GTK_RANGE(st->touchpad_scroll_scale));
    gboolean natural_scroll = gtk_switch_get_active(
        GTK_SWITCH(st->natural_scroll_switch));
    gboolean tap_to_click = gtk_switch_get_active(
        GTK_SWITCH(st->tap_to_click_switch));
    gboolean disable_while_typing = gtk_switch_get_active(
        GTK_SWITCH(st->disable_while_typing_switch));

    GKeyFile *key = g_key_file_new();
    g_key_file_set_double(key, "Input", "mouse_cursor_speed", mouse_speed);
    g_key_file_set_double(key, "Input", "mouse_scroll_speed",
        mouse_scroll_speed);
    g_key_file_set_double(key, "Input", "touchpad_cursor_speed", touchpad_speed);
    g_key_file_set_double(key, "Input", "touchpad_scroll_speed",
        touchpad_scroll_speed);
    g_key_file_set_boolean(key, "Input", "natural_scroll", natural_scroll);
    g_key_file_set_boolean(key, "Input", "tap_to_click", tap_to_click);
    g_key_file_set_boolean(key, "Input", "disable_touchpad_while_typing",
        disable_while_typing);
    g_autofree char *path = get_mouse_prefs_path();
    input_saved(st, st->mouse_status_label, g_key_file_save_to_file(key, path, NULL));
    g_key_file_unref(key);
}

static void on_mouse_scale_changed(GtkRange *range, gpointer user_data) {
    (void)range;
    State *st = user_data;
    if (!st->mouse_loading) save_and_apply_mouse(st);
}

static void on_mouse_switch_changed(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)object;
    (void)pspec;
    State *st = user_data;
    if (st->mouse_loading) return;
    save_and_apply_mouse(st);
}

/* ==================== Управление цветом ==================== */

static char *get_color_prefs_path(void) {
    char *dir = get_config_dir();
    char *path = g_build_filename(dir, "color.ini", NULL);
    g_free(dir);
    return path;
}

static void load_color_prefs(gboolean *enabled, guint *temperature) {
    *enabled = FALSE;
    *temperature = 4500;
    char *path = get_color_prefs_path();
    GKeyFile *key = g_key_file_new();
    if (g_key_file_load_from_file(key, path, G_KEY_FILE_NONE, NULL)) {
        GError *error = NULL;
        gboolean value = g_key_file_get_boolean(key, "Color", "warm", &error);
        if (!error) *enabled = value;
        g_clear_error(&error);
        gint temp = g_key_file_get_integer(key, "Color", "temperature", &error);
        if (!error && temp >= 2500 && temp <= 6500) *temperature = (guint)temp;
        g_clear_error(&error);
    }
    g_key_file_unref(key);
    g_free(path);
}

static void save_and_apply_color(State *st) {
    gboolean enabled = gtk_switch_get_active(GTK_SWITCH(st->color_warm_switch));
    if (st->color_temperature_scale)
        gtk_widget_set_sensitive(st->color_temperature_scale, enabled);
    guint temperature = (guint)gtk_range_get_value(
        GTK_RANGE(st->color_temperature_scale));
    GKeyFile *key = g_key_file_new();
    g_key_file_set_boolean(key, "Color", "warm", enabled);
    g_key_file_set_integer(key, "Color", "temperature", temperature);
    gsize length = 0;
    char *data = g_key_file_to_data(key, &length, NULL);
    char *path = get_color_prefs_path();
    g_file_set_contents(path, data, length, NULL);
    g_free(path);
    g_free(data);
    g_key_file_unref(key);

    char *program = g_find_program_in_path("gammastep");
    if (!program) {
        gtk_label_set_text(GTK_LABEL(st->color_status_label),
            "Для применения требуется пакет gammastep");
        return;
    }
    char temp[16];
    g_snprintf(temp, sizeof(temp), "%u", temperature);
    char *apply_argv[] = { program, "-P", "-O", temp, NULL };
    char *reset_argv[] = { program, "-x", NULL };
    gboolean started = run_command_background(enabled ? apply_argv : reset_argv);
    gtk_label_set_text(GTK_LABEL(st->color_status_label), started
        ? (enabled ? "Тёплые цвета применены"
                   : "Стандартная цветовая температура восстановлена")
        : "Не удалось применить цветовую температуру");
    g_free(program);
}

static void on_color_changed(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)object;
    (void)pspec;
    State *st = user_data;
    if (!st->color_loading) save_and_apply_color(st);
}

static void on_color_temperature_changed(GtkRange *range, gpointer user_data) {
    (void)range;
    State *st = user_data;
    if (!st->color_loading) save_and_apply_color(st);
}

static char *format_units(GtkScale *scale, double value, gpointer unit) {
    (void)scale;
    return g_strdup_printf("%.0f%s", value, (const char *)unit);
}

static GtkWidget *build_color_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Ночной свет"));

    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(card, "ps-card");
    st->color_warm_switch = gtk_switch_new();
    gtk_box_append(GTK_BOX(card), setting_with_hint(
        "Тёплые цвета",
        "Меньше синего света на всех экранах",
        st->color_warm_switch));
    gtk_box_append(GTK_BOX(card), make_field_header(
        "Цветовая температура",
        "Чем ниже значение, тем теплее изображение"));
    st->color_temperature_scale = gtk_scale_new_with_range(
        GTK_ORIENTATION_HORIZONTAL, 2500, 6500, 100);
    gtk_scale_set_draw_value(GTK_SCALE(st->color_temperature_scale), TRUE);
    gtk_scale_set_value_pos(GTK_SCALE(st->color_temperature_scale), GTK_POS_RIGHT);
    gtk_scale_set_format_value_func(GTK_SCALE(st->color_temperature_scale),
        format_units, " К", NULL);
    gtk_box_append(GTK_BOX(card), st->color_temperature_scale);
    gtk_box_append(GTK_BOX(box), card);
    st->color_status_label = gtk_label_new("Стандартная цветовая температура");
    gtk_widget_add_css_class(st->color_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->color_status_label), 0.0f);
    gtk_box_append(GTK_BOX(box), st->color_status_label);

    gboolean enabled;
    guint temperature;
    load_color_prefs(&enabled, &temperature);
    st->color_loading = TRUE;
    gtk_switch_set_active(GTK_SWITCH(st->color_warm_switch), enabled);
    gtk_range_set_value(GTK_RANGE(st->color_temperature_scale), temperature);
    gtk_widget_set_sensitive(st->color_temperature_scale, enabled);
    st->color_loading = FALSE;
    gtk_label_set_text(GTK_LABEL(st->color_status_label), enabled
        ? "Тёплые цвета включены" : "Стандартная цветовая температура (6500 К)");
    g_signal_connect(st->color_warm_switch, "notify::active",
        G_CALLBACK(on_color_changed), st);
    g_signal_connect(st->color_temperature_scale, "value-changed",
        G_CALLBACK(on_color_temperature_changed), st);
    return scroll;
}

/* ==================== Принтеры ==================== */

static void refresh_printers(State *st);

static void on_printer_default(GtkButton *button, gpointer user_data) {
    State *st = user_data;
    const char *name = g_object_get_data(G_OBJECT(button), "printer-name");
    if (!name) return;
    char *argv[] = { "lpoptions", "-d", (char *)name, NULL };
    gboolean success = run_command_success(argv);
    refresh_printers(st);
    if (!success)
        gtk_label_set_text(GTK_LABEL(st->printers_status_label),
            "Не удалось изменить принтер по умолчанию");
}

static void on_printer_remove(GtkButton *button, gpointer user_data) {
    State *st = user_data;
    const char *name = g_object_get_data(G_OBJECT(button), "printer-name");
    if (!name) return;
    char *argv[] = { "pkexec", "lpadmin", "-x", (char *)name, NULL };
    gboolean success = run_command_success(argv);
    refresh_printers(st);
    if (!success)
        gtk_label_set_text(GTK_LABEL(st->printers_status_label),
            "Не удалось удалить принтер");
}

static GtkWidget *make_printer_row(State *st, const char *name,
    gboolean is_default) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_add_css_class(row, "ps-card");
    GtkWidget *icon = gtk_image_new_from_icon_name("printer-symbolic");
    gtk_image_set_pixel_size(GTK_IMAGE(icon), 16);
    gtk_widget_add_css_class(icon, "ps-tool-icon");
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_widget_set_hexpand(text, TRUE);
    GtkWidget *title = gtk_label_new(name);
    gtk_widget_add_css_class(title, "ps-card-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    GtkWidget *status = gtk_label_new(is_default
        ? "Принтер по умолчанию" : "Готов к печати");
    gtk_widget_add_css_class(status, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(status), 0.0f);
    gtk_box_append(GTK_BOX(text), title);
    gtk_box_append(GTK_BOX(text), status);
    gtk_box_append(GTK_BOX(row), icon);
    gtk_box_append(GTK_BOX(row), text);
    if (!is_default) {
        GtkWidget *set_default = gtk_button_new_with_label("По умолчанию");
        gtk_widget_add_css_class(set_default, "ps-btn");
        g_object_set_data_full(G_OBJECT(set_default), "printer-name",
            g_strdup(name), g_free);
        g_signal_connect(set_default, "clicked",
            G_CALLBACK(on_printer_default), st);
        gtk_box_append(GTK_BOX(row), set_default);
    }
    GtkWidget *remove = gtk_button_new_with_label("Удалить");
    gtk_widget_add_css_class(remove, "ps-btn");
    g_object_set_data_full(G_OBJECT(remove), "printer-name",
        g_strdup(name), g_free);
    g_signal_connect(remove, "clicked", G_CALLBACK(on_printer_remove), st);
    gtk_box_append(GTK_BOX(row), remove);
    return row;
}

static void refresh_printers(State *st) {
    if (!st->printers_list) return;
    clear_box(st->printers_list);
    char *lpstat_program = g_find_program_in_path("lpstat");
    if (!lpstat_program) {
        gtk_widget_set_visible(st->printers_enable_button, FALSE);
        gtk_widget_set_sensitive(st->printers_add_button, FALSE);
        gtk_label_set_text(GTK_LABEL(st->printers_status_label),
            "Компоненты печати CUPS не установлены");
        return;
    }
    g_free(lpstat_program);
    char *service_argv[] = { "systemctl", "is-active", "cups.service", NULL };
    char *service = run_command_capture(service_argv);
    g_strstrip(service);
    gboolean service_active = g_strcmp0(service, "active") == 0;
    g_free(service);
    if (st->printers_enable_button)
        gtk_widget_set_visible(st->printers_enable_button, !service_active);
    gtk_widget_set_sensitive(st->printers_add_button, service_active);
    if (!service_active) {
        gtk_label_set_text(GTK_LABEL(st->printers_status_label),
            "Служба печати CUPS выключена");
        GtkWidget *hint = gtk_label_new(
            "Включи службу печати, чтобы добавлять и использовать принтеры.");
        gtk_widget_add_css_class(hint, "ps-muted");
        gtk_label_set_xalign(GTK_LABEL(hint), 0.0f);
        gtk_box_append(GTK_BOX(st->printers_list), hint);
        return;
    }
    char *list_argv[] = { "lpstat", "-e", NULL };
    char *default_argv[] = { "lpstat", "-d", NULL };
    char *output = run_command_capture(list_argv);
    char *default_output = run_command_capture(default_argv);
    char *colon = strchr(default_output, ':');
    char *default_name = colon ? g_strdup(colon + 1) : g_strdup("");
    g_strstrip(default_name);
    char **lines = g_strsplit(output, "\n", -1);
    guint count = 0;
    for (guint i = 0; lines[i]; i++) {
        g_strstrip(lines[i]);
        if (!lines[i][0]) continue;
        gtk_box_append(GTK_BOX(st->printers_list), make_printer_row(st,
            lines[i], g_strcmp0(lines[i], default_name) == 0));
        count++;
    }
    gtk_label_set_text(GTK_LABEL(st->printers_status_label), count
        ? "Принтеры CUPS готовы к работе"
        : "Принтеры пока не добавлены");
    g_strfreev(lines);
    g_free(default_name);
    g_free(default_output);
    g_free(output);
}

static void on_printers_refresh(GtkButton *button, gpointer user_data) {
    (void)button;
    refresh_printers(user_data);
}

static void on_enable_printing(GtkButton *button, gpointer user_data) {
    (void)button;
    State *st = user_data;
    char *argv[] = { "pkexec", "systemctl", "enable", "--now",
        "cups.service", NULL };
    gboolean success = run_command_success(argv);
    refresh_printers(st);
    if (!success)
        gtk_label_set_text(GTK_LABEL(st->printers_status_label),
            "Не удалось включить службу печати");
}

static void on_add_printer_cancel(GtkButton *button, gpointer user_data) {
    (void)button;
    gtk_window_destroy(GTK_WINDOW(user_data));
}

static void on_add_printer_confirm(GtkButton *button, gpointer user_data) {
    (void)button;
    GtkWidget *window = user_data;
    State *st = g_object_get_data(G_OBJECT(window), "state");
    GtkWidget *name_entry = g_object_get_data(G_OBJECT(window), "name-entry");
    GtkWidget *uri_entry = g_object_get_data(G_OBJECT(window), "uri-entry");
    const char *name = gtk_editable_get_text(GTK_EDITABLE(name_entry));
    const char *uri = gtk_editable_get_text(GTK_EDITABLE(uri_entry));
    if (!name || !*name || !uri || !*uri) {
        gtk_label_set_text(GTK_LABEL(st->printers_status_label),
            "Укажи название и IPP-адрес принтера");
        return;
    }
    char *argv[] = { "pkexec", "lpadmin", "-p", (char *)name,
        "-E", "-v", (char *)uri, "-m", "everywhere", NULL };
    gboolean success = run_command_success(argv);
    gtk_window_destroy(GTK_WINDOW(window));
    refresh_printers(st);
    if (!success)
        gtk_label_set_text(GTK_LABEL(st->printers_status_label),
            "Не удалось добавить принтер: проверь название и адрес");
}

static void on_add_printer(GtkButton *button, gpointer user_data) {
    (void)button;
    State *st = user_data;
    GtkWidget *window = plume_dialog_window(st->win, "Добавить принтер", 520, -1);
    GtkWidget *form = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_set_margin_top(form, 20);
    gtk_widget_set_margin_bottom(form, 20);
    gtk_widget_set_margin_start(form, 20);
    gtk_widget_set_margin_end(form, 20);
    GtkWidget *title = gtk_label_new("Добавить IPP-принтер");
    gtk_widget_add_css_class(title, "ps-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    GtkWidget *name = gtk_entry_new();
    gtk_widget_add_css_class(name, "ps-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(name), "Название принтера (латиницей без пробелов)");
    GtkWidget *uri = gtk_entry_new();
    gtk_widget_add_css_class(uri, "ps-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(uri),
        "Адрес IPP, например ipp://192.168.1.50/ipp/print");
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_halign(actions, GTK_ALIGN_END);
    GtkWidget *cancel = gtk_button_new_with_label("Отмена");
    gtk_widget_add_css_class(cancel, "ps-btn");
    GtkWidget *confirm = gtk_button_new_with_label("Добавить");
    gtk_widget_add_css_class(confirm, "ps-btn-primary");
    gtk_box_append(GTK_BOX(actions), cancel);
    gtk_box_append(GTK_BOX(actions), confirm);
    gtk_box_append(GTK_BOX(form), title);
    gtk_box_append(GTK_BOX(form), name);
    gtk_box_append(GTK_BOX(form), uri);
    gtk_box_append(GTK_BOX(form), actions);
    gtk_window_set_child(GTK_WINDOW(window), form);
    g_object_set_data(G_OBJECT(window), "state", st);
    g_object_set_data(G_OBJECT(window), "name-entry", name);
    g_object_set_data(G_OBJECT(window), "uri-entry", uri);
    g_signal_connect(cancel, "clicked", G_CALLBACK(on_add_printer_cancel), window);
    g_signal_connect(confirm, "clicked", G_CALLBACK(on_add_printer_confirm), window);
    gtk_window_present(GTK_WINDOW(window));
}

static GtkWidget *build_printers_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Принтеры"));
    st->printers_status_label = gtk_label_new("Проверка CUPS…");
    gtk_widget_add_css_class(st->printers_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->printers_status_label), 0.0f);
    gtk_box_append(GTK_BOX(box), st->printers_status_label);
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    st->printers_enable_button = gtk_button_new_with_label("Включить печать");
    gtk_widget_add_css_class(st->printers_enable_button, "ps-btn-primary");
    g_signal_connect(st->printers_enable_button, "clicked",
        G_CALLBACK(on_enable_printing), st);
    st->printers_add_button = gtk_button_new_with_label("Добавить IPP-принтер");
    gtk_widget_add_css_class(st->printers_add_button, "ps-btn-primary");
    g_signal_connect(st->printers_add_button, "clicked",
        G_CALLBACK(on_add_printer), st);
    GtkWidget *refresh = gtk_button_new_with_label("Обновить");
    gtk_widget_add_css_class(refresh, "ps-btn");
    g_signal_connect(refresh, "clicked", G_CALLBACK(on_printers_refresh), st);
    gtk_box_append(GTK_BOX(actions), st->printers_enable_button);
    gtk_box_append(GTK_BOX(actions), st->printers_add_button);
    gtk_box_append(GTK_BOX(actions), refresh);
    gtk_box_append(GTK_BOX(box), actions);
    st->printers_list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_box_append(GTK_BOX(box), st->printers_list);
    return scroll;
}

/* ==================== Специальные возможности ==================== */

static char *get_accessibility_prefs_path(void) {
    char *dir = get_config_dir();
    char *path = g_build_filename(dir, "accessibility.ini", NULL);
    g_free(dir);
    return path;
}

static void load_accessibility_prefs(gboolean *large_text,
    gboolean *reduce_motion, guint *cursor_size) {
    *large_text = FALSE;
    *reduce_motion = FALSE;
    *cursor_size = 24;
    char *path = get_accessibility_prefs_path();
    GKeyFile *key = g_key_file_new();
    if (g_key_file_load_from_file(key, path, G_KEY_FILE_NONE, NULL)) {
        GError *error = NULL;
        gboolean value = g_key_file_get_boolean(key, "Accessibility",
            "large_text", &error);
        if (!error) *large_text = value;
        g_clear_error(&error);
        value = g_key_file_get_boolean(key, "Accessibility",
            "reduce_motion", &error);
        if (!error) *reduce_motion = value;
        g_clear_error(&error);
        gint size = g_key_file_get_integer(key, "Accessibility",
            "cursor_size", &error);
        if (!error && size >= 16 && size <= 64) *cursor_size = (guint)size;
        g_clear_error(&error);
    }
    g_key_file_unref(key);
    g_free(path);
}

static void save_and_apply_accessibility(State *st) {
    gboolean large_text = gtk_switch_get_active(
        GTK_SWITCH(st->access_large_text_switch));
    gboolean reduce_motion = gtk_switch_get_active(
        GTK_SWITCH(st->access_reduce_motion_switch));
    guint cursor_size = (guint)gtk_range_get_value(
        GTK_RANGE(st->access_cursor_size_scale));
    GKeyFile *key = g_key_file_new();
    g_key_file_set_boolean(key, "Accessibility", "large_text", large_text);
    g_key_file_set_boolean(key, "Accessibility", "reduce_motion", reduce_motion);
    g_key_file_set_integer(key, "Accessibility", "cursor_size", cursor_size);
    g_autofree char *path = get_accessibility_prefs_path();
    gboolean saved = g_key_file_save_to_file(key, path, NULL);
    g_key_file_unref(key);
    input_saved(st, st->access_status_label, saved);
    if (!saved) return;

    if (!g_getenv("PLUME_RUNTIME")) return;
    GSettingsSchemaSource *source = g_settings_schema_source_get_default();
    GSettingsSchema *schema = source ? g_settings_schema_source_lookup(source,
        "org.gnome.desktop.interface", TRUE) : NULL;
    if (schema) {
        GSettings *settings = g_settings_new_full(schema, NULL, NULL);
        g_settings_set_double(settings, "text-scaling-factor",
            large_text ? 1.25 : 1.0);
        g_settings_set_boolean(settings, "enable-animations", !reduce_motion);
        g_object_unref(settings);
        g_settings_schema_unref(schema);
    }

}

static void on_accessibility_changed(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)object;
    (void)pspec;
    State *st = user_data;
    if (!st->access_loading) save_and_apply_accessibility(st);
}

static void on_cursor_size_changed(GtkRange *range, gpointer user_data) {
    (void)range;
    State *st = user_data;
    if (!st->access_loading) save_and_apply_accessibility(st);
}

static GtkWidget *build_accessibility_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Доступность"));
    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 16);
    gtk_widget_add_css_class(card, "ps-card");
    st->access_large_text_switch = gtk_switch_new();
    st->access_reduce_motion_switch = gtk_switch_new();
    gtk_box_append(GTK_BOX(card), setting_with_hint("Крупный текст",
        "Размер текста в Plume и приложениях GTK — 125%",
        st->access_large_text_switch));
    gtk_box_append(GTK_BOX(card), setting_with_hint("Меньше движения",
        "Отключает анимации окон и элементов управления",
        st->access_reduce_motion_switch));
    gtk_box_append(GTK_BOX(card), make_field_header(
        "Размер указателя", "По умолчанию — 24 пикселя"));
    st->access_cursor_size_scale = gtk_scale_new_with_range(
        GTK_ORIENTATION_HORIZONTAL, 16, 64, 4);
    gtk_scale_set_draw_value(GTK_SCALE(st->access_cursor_size_scale), TRUE);
    gtk_scale_set_value_pos(GTK_SCALE(st->access_cursor_size_scale), GTK_POS_RIGHT);
    gtk_scale_set_format_value_func(GTK_SCALE(st->access_cursor_size_scale),
        format_units, " пкс", NULL);
    gtk_scale_add_mark(GTK_SCALE(st->access_cursor_size_scale), 24, GTK_POS_BOTTOM, NULL);
    gtk_box_append(GTK_BOX(card), st->access_cursor_size_scale);
    gtk_box_append(GTK_BOX(box), card);
    st->access_status_label = gtk_label_new(NULL);
    gtk_widget_add_css_class(st->access_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->access_status_label), 0.0f);
    gtk_box_append(GTK_BOX(box), st->access_status_label);

    gboolean large_text, reduce_motion;
    guint cursor_size;
    load_accessibility_prefs(&large_text, &reduce_motion, &cursor_size);
    st->access_loading = TRUE;
    gtk_switch_set_active(GTK_SWITCH(st->access_large_text_switch), large_text);
    gtk_switch_set_active(GTK_SWITCH(st->access_reduce_motion_switch), reduce_motion);
    gtk_range_set_value(GTK_RANGE(st->access_cursor_size_scale), cursor_size);
    st->access_loading = FALSE;
    g_signal_connect(st->access_large_text_switch, "notify::active",
        G_CALLBACK(on_accessibility_changed), st);
    g_signal_connect(st->access_reduce_motion_switch, "notify::active",
        G_CALLBACK(on_accessibility_changed), st);
    g_signal_connect(st->access_cursor_size_scale, "value-changed",
        G_CALLBACK(on_cursor_size_changed), st);
    return scroll;
}

static char *read_os_pretty_name(void) {
    char *name = g_get_os_info(G_OS_INFO_KEY_PRETTY_NAME);
    if (!name || !*name) {
        g_free(name);
        return g_strdup("Linux");
    }
    return name;
}

static GtkWidget *make_distro_logo(void) {
    char *id = g_get_os_info(G_OS_INFO_KEY_ID);
    char *logo = g_get_os_info("LOGO");
    GtkWidget *image = NULL;
    GtkIconTheme *theme = gtk_icon_theme_get_for_display(gdk_display_get_default());
    /* LOGO is an icon-theme name, never a shell command or remote URL. */
    if (logo && *logo && !strchr(logo, '/') && gtk_icon_theme_has_icon(theme, logo))
        image = gtk_image_new_from_icon_name(logo);

    if (!image && g_strcmp0(id, "ouvert") == 0) {
        const char *paths[] = {
            "/usr/share/pixmaps/ouvert-logo.png",
            "/usr/share/pixmaps/ouvert-logo.svg",
            "/usr/share/pixmaps/ouvert.png",
            "/usr/share/ouvert/ouvert-logo.png",
            "/usr/share/icons/hicolor/512x512/apps/ouvert-logo.png",
            "/usr/share/icons/hicolor/scalable/apps/ouvert-logo.svg",
            NULL
        };
        for (guint i = 0; paths[i] && !image; i++) {
            if (g_file_test(paths[i], G_FILE_TEST_IS_REGULAR))
                image = gtk_image_new_from_file(paths[i]);
        }
    }

    if (!image && id && *id) {
        char *candidate = g_strdup_printf("distributor-logo-%s", id);
        if (gtk_icon_theme_has_icon(theme, candidate))
            image = gtk_image_new_from_icon_name(candidate);
        g_free(candidate);
        if (!image) {
            candidate = g_strdup_printf("%s-logo", id);
            if (gtk_icon_theme_has_icon(theme, candidate))
                image = gtk_image_new_from_icon_name(candidate);
            g_free(candidate);
        }
    }

    static const struct {
        const char *id;
        const char *icon;
        const char *glyph;
        const char *color;
    } distros[] = {
        { "arch", "archlinux-logo", "\uf303", "#1793d1" },
        { "debian", "debian-logo", "\uf306", "#d70a53" },
        { "fedora", "fedora-logo", "\uf30a", "#51a2da" },
        { "ubuntu", "ubuntu-logo", "\uf31b", "#e95420" },
        { "linuxmint", "linuxmint-logo", "\uf30e", "#69a942" },
        { "manjaro", "manjaro-logo", "\uf312", "#35bf5c" },
        { "opensuse-leap", "opensuse-logo", "\uf314", "#73ba25" },
        { "opensuse-tumbleweed", "opensuse-logo", "\uf314", "#73ba25" },
        { "gentoo", "gentoo-logo", "\uf30d", "#a698cf" },
        { "alpine", "alpine-logo", "\uf300", "#0d8cbb" },
        { "nixos", "nix-snowflake", "\uf313", "#7ebae4" },
        { "ouvert", "ouvert-logo", NULL, NULL }
    };
    const char *glyph = "\uf17c"; /* Tux, Font Awesome Linux. */
    const char *color = NULL; /* Inherit foreground for light/dark themes. */
    for (guint i = 0; !image && i < G_N_ELEMENTS(distros); i++) {
        if (g_strcmp0(id, distros[i].id) != 0) continue;
        if (gtk_icon_theme_has_icon(theme, distros[i].icon))
            image = gtk_image_new_from_icon_name(distros[i].icon);
        if (distros[i].glyph) {
            glyph = distros[i].glyph;
            color = distros[i].color;
        }
        break;
    }
    if (image) {
        gtk_image_set_pixel_size(GTK_IMAGE(image), 48);
    } else {
        image = gtk_label_new(NULL);
        char *markup = color
            ? g_markup_printf_escaped("<span font_family=\"Symbols Nerd Font\" size=\"36000\" foreground=\"%s\">%s</span>", color, glyph)
            : g_markup_printf_escaped("<span font_family=\"Symbols Nerd Font\" size=\"36000\">%s</span>", glyph);
        gtk_label_set_markup(GTK_LABEL(image), markup);
        g_free(markup);
    }
    gtk_widget_set_size_request(image, 56, 56);
    gtk_widget_set_valign(image, GTK_ALIGN_CENTER);
    gtk_widget_set_tooltip_text(image, id && *id ? id : "Linux");
    g_free(id);
    g_free(logo);
    return image;
}

static GtkWidget *make_distro_row(const char *name) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 16);
    gtk_box_append(GTK_BOX(row), make_distro_logo());
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_set_hexpand(text, TRUE);
    gtk_widget_set_valign(text, GTK_ALIGN_CENTER);
    GtkWidget *title = gtk_label_new(name);
    gtk_widget_add_css_class(title, "ps-card-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(title), TRUE);
    GtkWidget *subtitle = gtk_label_new("Дистрибутив");
    gtk_widget_add_css_class(subtitle, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(subtitle), 0.0f);
    gtk_box_append(GTK_BOX(text), title);
    gtk_box_append(GTK_BOX(text), subtitle);
    gtk_box_append(GTK_BOX(row), text);
    return row;
}

static GtkWidget *device_page(const char *title, const char *subtitle, GtkWidget *content,
    const char *label, const char *tool) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_page_header(title, subtitle));
    gtk_box_append(GTK_BOX(box), content);

    GtkWidget *button = gtk_button_new_with_label(label);
    gtk_widget_add_css_class(button, "ps-btn");
    gtk_widget_set_halign(button, GTK_ALIGN_START);
    g_object_set_data(G_OBJECT(button), "tool-cmd", (gpointer)tool);
    g_autofree char *program = g_find_program_in_path(tool);
    gtk_widget_set_sensitive(button, program != NULL);
    if (!program) {
        g_autofree char *hint = g_strdup_printf("Нужна программа %s", tool);
        gtk_widget_set_tooltip_text(button, hint);
    }
    g_signal_connect(button, "clicked", G_CALLBACK(on_launch_tool), NULL);
    gtk_box_append(GTK_BOX(box), button);
    return scroll;
}

static GtkWidget *build_wifi_page(State *st) {
    (void)st;
    return device_page("Wi-Fi", "Беспроводные сети поблизости",
        plume_network_new(TRUE, FALSE), "Сохранённые сети и профили", "nm-connection-editor");
}

static GtkWidget *build_network_page(State *st) {
    (void)st;
    return device_page("Сеть", "Сетевые интерфейсы и IP-адреса",
        plume_network_new(FALSE, FALSE), "Настроить подключения и VPN", "nm-connection-editor");
}

static GtkWidget *build_bluetooth_page(State *st) {
    (void)st;
    return device_page("Bluetooth", "Поиск, сопряжение и подключение устройств",
        plume_bluetooth_new(FALSE), "Дополнительные настройки Bluetooth", "blueman-manager");
}

static GtkWidget *build_displays_page(State *st) {
    st->displays = plume_display_page();
    return st->displays;
}

static void refresh_displays(State *st) {
    plume_display_refresh(st->displays);
}

static GtkWidget *build_sound_page(State *st) {
    (void)st;
    return device_page("Звук", "Устройства вывода и записи. Усиление выше 100% может искажать звук.",
        plume_mixer_new(PLUME_MIXER_SETTINGS), "Микшер приложений", "pavucontrol");
}

static GtkWidget *build_power_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Питание"));

    GtkWidget *battery_card = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    gtk_widget_add_css_class(battery_card, "ps-card");
    GtkWidget *battery_icon = gtk_image_new_from_icon_name("battery-symbolic");
    gtk_image_set_pixel_size(GTK_IMAGE(battery_icon), 16);
    gtk_widget_add_css_class(battery_icon, "ps-tool-icon");
    GtkWidget *battery_text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    GtkWidget *battery_title = gtk_label_new("Батарея");
    gtk_widget_add_css_class(battery_title, "ps-card-title");
    gtk_label_set_xalign(GTK_LABEL(battery_title), 0.0f);
    st->power_status_label = gtk_label_new("Проверка состояния…");
    gtk_widget_add_css_class(st->power_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->power_status_label), 0.0f);
    gtk_box_append(GTK_BOX(battery_text), battery_title);
    gtk_box_append(GTK_BOX(battery_text), st->power_status_label);
    gtk_box_append(GTK_BOX(battery_card), battery_icon);
    gtk_box_append(GTK_BOX(battery_card), battery_text);
    gtk_box_append(GTK_BOX(box), battery_card);

    GtkWidget *profile_card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(profile_card, "ps-card");
    gtk_box_append(GTK_BOX(profile_card), plume_label("Профиль питания", "ps-card-title"));
    st->power_profile_label = gtk_label_new("Проверка профилей…");
    gtk_widget_add_css_class(st->power_profile_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->power_profile_label), 0.0f);
    gtk_box_append(GTK_BOX(profile_card), st->power_profile_label);
    GtkWidget *profiles = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_visible(profiles, FALSE);
    const char *profile_labels[] = { "Экономия", "Баланс", "Производительность" };
    for (guint i = 0; i < 3; i++) {
        GtkWidget *button = gtk_button_new_with_label(profile_labels[i]);
        gtk_widget_add_css_class(button, "ps-btn");
        g_object_set_data(G_OBJECT(button), "power-profile",
            (gpointer)power_profiles[i]);
        g_signal_connect(button, "clicked", G_CALLBACK(on_power_profile), st);
        st->power_profile_buttons[i] = button;
        gtk_box_append(GTK_BOX(profiles), button);
    }
    gtk_box_append(GTK_BOX(profile_card), profiles);
    gtk_box_append(GTK_BOX(box), profile_card);

    GtkWidget *refresh = gtk_button_new_with_label("Обновить");
    gtk_widget_add_css_class(refresh, "ps-btn");
    gtk_widget_set_halign(refresh, GTK_ALIGN_START);
    g_signal_connect(refresh, "clicked", G_CALLBACK(on_power_refresh), st);
    gtk_box_append(GTK_BOX(box), refresh);
    return scroll;
}

static GtkWidget *shortcut_label(const char *keys) {
    GtkWidget *label = plume_label(keys, "ps-keycap");
    gtk_widget_set_valign(label, GTK_ALIGN_CENTER);
    gtk_label_set_wrap(GTK_LABEL(label), TRUE);
    gtk_label_set_selectable(GTK_LABEL(label), TRUE);
    return label;
}

static GtkWidget *build_multitasking_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Окна и рабочие столы"));

    GtkWidget *workspace_card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(workspace_card, "ps-card");
    gtk_box_append(GTK_BOX(workspace_card), plume_label("Рабочие столы", "ps-card-title"));
    st->workspace_status_label = gtk_label_new("Проверка рабочего стола…");
    gtk_widget_add_css_class(st->workspace_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->workspace_status_label), 0.0f);
    gtk_box_append(GTK_BOX(workspace_card), st->workspace_status_label);
    GtkWidget *workspaces = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    for (guint i = 0; i < 5; i++) {
        char label[8];
        g_snprintf(label, sizeof(label), "%u", i + 1);
        GtkWidget *button = gtk_button_new_with_label(label);
        g_object_set_data(G_OBJECT(button), "workspace-index",
            GUINT_TO_POINTER(i + 1));
        g_signal_connect(button, "clicked",
            G_CALLBACK(on_workspace_selected), st);
        gtk_widget_add_css_class(button, "ps-btn");
        gtk_widget_add_css_class(button, "ps-workspace");
        gtk_widget_set_sensitive(button, FALSE);
        st->workspace_buttons[i] = button;
        gtk_box_append(GTK_BOX(workspaces), button);
    }
    GtkWidget *refresh = gtk_button_new_with_label("Обновить");
    gtk_widget_add_css_class(refresh, "ps-btn");
    g_signal_connect(refresh, "clicked", G_CALLBACK(on_workspace_refresh), st);
    gtk_box_append(GTK_BOX(workspaces), refresh);
    gtk_box_append(GTK_BOX(workspace_card), workspaces);
    gtk_box_append(GTK_BOX(box), workspace_card);

    static const char *const bindings[][3] = {
        { "Меню приложений", "Super + D" },
        { "Быстрые настройки", "Super + A" },
        { "Календарь и уведомления", "Super + N" },
        { "История буфера обмена", "Super + V" },
        { "Настройки", "Super + I" },
        { "Файлы", "Super + E", "Ctrl + Alt + E" },
        { "Терминал", "Super + Enter" },
        { "Системный монитор", "Ctrl + Shift + Esc" },
        { "Меню снимка экрана", "Print" },
        { "Снимок области", "Shift + Print" },
        { "Обзор окон", "Super + Tab" },
        { "Окна на всех столах", "Super + Shift + Tab" },
        { "Обзор рабочих столов", "Super + W" },
        { "Выбрать рабочий стол", "Super + 1…5" },
        { "Перенести окно на стол", "Super + Shift + 1…5" },
        { "Соседний рабочий стол", "Ctrl + Super + ← / →" },
        { "Показать рабочий стол", "Super + Shift + D" },
        { "Переключиться между окнами", "Alt + Tab" },
        { "Закрыть окно", "Super + Q", "Alt + F4" },
        { "Прижать окно к краю", "Super + ← / →" },
        { "Развернуть или вернуть", "Super + ↑ / ↓", "Super + M" },
        { "На весь экран", "Super + F" },
        { "Свернуть в док", "Super + H" },
        { "Переместить окно", "Super + левая кнопка мыши" },
        { "Изменить размер окна", "Super + правая кнопка мыши" },
        { "Заблокировать экран", "Super + L" }
    };
    GtkWidget *shortcuts = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_add_css_class(shortcuts, "ps-card");
    GtkWidget *title = plume_label("Сочетания клавиш", "ps-card-title");
    gtk_widget_set_margin_bottom(title, 8);
    gtk_box_append(GTK_BOX(shortcuts), title);
    for (guint i = 0; i < G_N_ELEMENTS(bindings); i++) {
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
        gtk_widget_add_css_class(row, "ps-shortcut");
        GtkWidget *action = plume_label(bindings[i][0], NULL);
        gtk_label_set_wrap(GTK_LABEL(action), TRUE);
        gtk_widget_set_hexpand(action, TRUE);
        gtk_box_append(GTK_BOX(row), action);
        gtk_box_append(GTK_BOX(row), shortcut_label(bindings[i][1]));
        if (bindings[i][2]) {
            gtk_box_append(GTK_BOX(row), plume_label("или", "ps-muted"));
            gtk_box_append(GTK_BOX(row), shortcut_label(bindings[i][2]));
        }
        gtk_box_append(GTK_BOX(shortcuts), row);
    }
    gtk_box_append(GTK_BOX(box), shortcuts);
    return scroll;
}

static GtkWidget *make_default_app_row(State *st, guint index,
    const char *title_text, const char *content_type) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    GtkWidget *title = plume_label(title_text, "ps-row-label");
    gtk_widget_set_hexpand(title, TRUE);
    gtk_label_set_wrap(GTK_LABEL(title), TRUE);
    GtkWidget *current = plume_label("Проверка…", "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(current), 1.0f);
    gtk_label_set_ellipsize(GTK_LABEL(current), PANGO_ELLIPSIZE_END);
    st->default_app_labels[index] = current;
    gtk_box_append(GTK_BOX(row), title);
    gtk_box_append(GTK_BOX(row), current);
    gtk_box_append(GTK_BOX(row), gtk_image_new_from_icon_name("go-next-symbolic"));

    GtkWidget *choose = gtk_button_new();
    gtk_button_set_child(GTK_BUTTON(choose), row);
    gtk_widget_add_css_class(choose, "ps-default-app");
    gtk_accessible_update_relation(GTK_ACCESSIBLE(choose),
        GTK_ACCESSIBLE_RELATION_LABELLED_BY, title, current, NULL, -1);
    g_object_set_data(G_OBJECT(choose), "content-type",
        (gpointer)content_type);
    g_signal_connect(choose, "clicked",
        G_CALLBACK(on_choose_default_app), st);
    return choose;
}

static GtkWidget *build_applications_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Приложения"));

    GtkWidget *defaults = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(defaults, "ps-card");
    gtk_widget_add_css_class(defaults, "ps-defaults");
    gtk_box_append(GTK_BOX(defaults), make_field_header(
        "Приложения по умолчанию",
        "Браузер открывает ссылки и HTML. Изображения — PNG, JPEG, WebP, GIF и BMP."));
    GtkWidget *choices = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    for (guint i = 0; i < G_N_ELEMENTS(default_apps); i++)
        gtk_box_append(GTK_BOX(choices), make_default_app_row(st, i,
            default_apps[i].title, default_apps[i].types[0]));
    gtk_box_append(GTK_BOX(defaults), choices);
    gtk_box_append(GTK_BOX(box), defaults);

    GtkWidget *terminal = gtk_button_new_with_label("Настроить…");
    gtk_widget_add_css_class(terminal, "ps-btn");
    g_object_set_data(G_OBJECT(terminal), "tool-cmd", "plume-terminal");
    g_object_set_data(G_OBJECT(terminal), "tool-arg", "--preferences");
    g_signal_connect(terminal, "clicked", G_CALLBACK(on_launch_tool), NULL);
    GtkWidget *terminal_row = setting_with_hint("Терминал Plume",
        "Шрифт, цвета, прокрутка, оболочка и начальная папка", terminal);
    gtk_widget_add_css_class(terminal_row, "ps-card");
    gtk_box_append(GTK_BOX(box), terminal_row);

    GtkWidget *autostart = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(autostart, "ps-card");
    gtk_box_append(GTK_BOX(autostart), make_field_header(
        "Автозапуск при входе",
        g_strcmp0(g_getenv("PLUME_NESTED"), "1") == 0 ?
        "Во вложенной сессии приложения не запускаются. Изменения действуют до выхода." :
        "Приложения из списка откроются при следующем входе в Plume"));
    st->autostart_status_label = gtk_label_new("Проверка…");
    gtk_widget_add_css_class(st->autostart_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->autostart_status_label), 0.0f);
    GtkWidget *autostart_actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *add_app = gtk_button_new_with_label("Добавить приложение");
    gtk_widget_add_css_class(add_app, "ps-btn-primary");
    g_signal_connect(add_app, "clicked", G_CALLBACK(on_add_installed_app), st);
    GtkWidget *add_command = gtk_button_new_with_label("Добавить команду");
    gtk_widget_add_css_class(add_command, "ps-btn");
    g_signal_connect(add_command, "clicked", G_CALLBACK(on_add_command), st);
    gtk_box_append(GTK_BOX(autostart_actions), add_app);
    gtk_box_append(GTK_BOX(autostart_actions), add_command);
    gtk_box_append(GTK_BOX(autostart), st->autostart_status_label);
    gtk_box_append(GTK_BOX(autostart), autostart_actions);
    gtk_box_append(GTK_BOX(box), autostart);

    st->autostart_list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_box_append(GTK_BOX(box), st->autostart_list);
    return scroll;
}

static GtkWidget *build_notifications_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_page_header("Уведомления",
        "Календарь и история уведомлений — Super + N"));

    GtkWidget *dnd_card = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    gtk_widget_add_css_class(dnd_card, "ps-card");
    GtkWidget *dnd_text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_widget_set_hexpand(dnd_text, TRUE);
    GtkWidget *dnd_title = gtk_label_new("Не беспокоить");
    gtk_widget_add_css_class(dnd_title, "ps-card-title");
    gtk_label_set_xalign(GTK_LABEL(dnd_title), 0.0f);
    GtkWidget *status = plume_label("Проверка…", "ps-muted");
    gtk_box_append(GTK_BOX(dnd_text), dnd_title);
    gtk_box_append(GTK_BOX(dnd_text), status);
    gtk_box_append(GTK_BOX(dnd_card), dnd_text);
    gtk_box_append(GTK_BOX(dnd_card), plume_quiet_switch(status));
    gtk_box_append(GTK_BOX(box), dnd_card);

    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(actions, "ps-card");
    GtkWidget *actions_header = make_field_header(
        "Баннеры", "Закрытые уведомления хранятся до конца сеанса");
    GtkWidget *buttons = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *test = gtk_button_new_with_label("Тестовое уведомление");
    gtk_widget_add_css_class(test, "ps-btn-primary");
    g_signal_connect(test, "clicked", G_CALLBACK(on_notifications_test), st);
    GtkWidget *dismiss = gtk_button_new_with_label("Закрыть все");
    gtk_widget_add_css_class(dismiss, "ps-btn");
    g_signal_connect(dismiss, "clicked",
        G_CALLBACK(on_notifications_dismiss), st);
    GtkWidget *restore = gtk_button_new_with_label("Вернуть последнее");
    gtk_widget_add_css_class(restore, "ps-btn");
    g_signal_connect(restore, "clicked",
        G_CALLBACK(on_notifications_restore), st);
    gtk_box_append(GTK_BOX(buttons), test);
    gtk_box_append(GTK_BOX(buttons), dismiss);
    gtk_box_append(GTK_BOX(buttons), restore);
    gtk_box_append(GTK_BOX(actions), actions_header);
    gtk_box_append(GTK_BOX(actions), buttons);
    gtk_box_append(GTK_BOX(box), actions);
    return scroll;
}

static GtkWidget *setting_with_hint(const char *title_text,
    const char *description, GtkWidget *toggle) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_widget_set_hexpand(text, TRUE);
    GtkWidget *title = plume_label(title_text, "ps-row-label");
    gtk_label_set_wrap(GTK_LABEL(title), TRUE);
    gtk_label_set_mnemonic_widget(GTK_LABEL(title), toggle);
    GtkWidget *details = gtk_label_new(description);
    gtk_widget_add_css_class(details, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(details), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(details), TRUE);
    gtk_widget_set_valign(toggle, GTK_ALIGN_CENTER);
    gtk_box_append(GTK_BOX(text), title);
    gtk_box_append(GTK_BOX(text), details);
    gtk_box_append(GTK_BOX(row), text);
    gtk_box_append(GTK_BOX(row), toggle);
    return row;
}

static GtkWidget *build_search_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_page_header("Поиск приложений",
        "Нажми Super + D и введи название приложения"));

    GtkWidget *sources = gtk_box_new(GTK_ORIENTATION_VERTICAL, 16);
    gtk_widget_add_css_class(sources, "ps-card");
    st->search_descriptions_switch = gtk_switch_new();
    st->search_commands_switch = gtk_switch_new();
    gboolean descriptions = TRUE, commands = FALSE;
    load_search_prefs(&descriptions, &commands);
    st->search_loading = TRUE;
    gtk_switch_set_active(GTK_SWITCH(st->search_descriptions_switch), descriptions);
    gtk_switch_set_active(GTK_SWITCH(st->search_commands_switch), commands);
    st->search_loading = FALSE;
    g_signal_connect(st->search_descriptions_switch, "notify::active",
        G_CALLBACK(on_search_source_changed), st);
    g_signal_connect(st->search_commands_switch, "notify::active",
        G_CALLBACK(on_search_source_changed), st);
    gtk_box_append(GTK_BOX(sources), setting_with_hint(
        "Описания приложений",
        "Поиск по назначению, например «браузер»",
        st->search_descriptions_switch));
    gtk_box_append(GTK_BOX(sources), setting_with_hint(
        "Команды запуска",
        "Например, plume-terminal или pavucontrol",
        st->search_commands_switch));
    gtk_box_append(GTK_BOX(box), sources);

    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *try_search = gtk_button_new_with_label("Открыть меню приложений");
    gtk_widget_add_css_class(try_search, "ps-btn-primary");
    g_object_set_data(G_OBJECT(try_search), "tool-cmd", "plume-launcher");
    g_signal_connect(try_search, "clicked", G_CALLBACK(on_launch_tool), NULL);
    GtkWidget *reset = gtk_button_new_with_label("Сбросить");
    gtk_widget_add_css_class(reset, "ps-btn");
    g_signal_connect(reset, "clicked", G_CALLBACK(on_search_reset), st);
    gtk_box_append(GTK_BOX(actions), try_search);
    gtk_box_append(GTK_BOX(actions), reset);
    gtk_box_append(GTK_BOX(box), actions);
    return scroll;
}

static GtkWidget *build_wellbeing_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Перерывы"));

    gboolean enabled = FALSE;
    guint interval = 30;
    load_wellbeing_prefs(&enabled, &interval);

    GtkWidget *reminder = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(reminder, "ps-card");
    st->wellbeing_switch = gtk_switch_new();
    st->wellbeing_loading = TRUE;
    gtk_switch_set_active(GTK_SWITCH(st->wellbeing_switch), enabled);
    st->wellbeing_loading = FALSE;
    gtk_box_append(GTK_BOX(reminder), setting_with_hint(
        "Напоминать о перерыве",
        "Уведомлять, когда пора отдохнуть от экрана",
        st->wellbeing_switch));

    const char *interval_labels[] = {
        "20 минут", "30 минут", "45 минут", "60 минут", NULL
    };
    st->wellbeing_interval = gtk_drop_down_new_from_strings(interval_labels);
    guint interval_index = 1;
    for (guint i = 0; i < G_N_ELEMENTS(WELLBEING_INTERVALS); i++) {
        if (WELLBEING_INTERVALS[i] == interval) interval_index = i;
    }
    gtk_drop_down_set_selected(GTK_DROP_DOWN(st->wellbeing_interval),
        interval_index);
    gtk_widget_set_sensitive(st->wellbeing_interval, enabled);
    setting_row(reminder, "Интервал", st->wellbeing_interval);

    st->wellbeing_status_label = gtk_label_new("Проверка состояния…");
    gtk_widget_add_css_class(st->wellbeing_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->wellbeing_status_label), 0.0f);
    gtk_box_append(GTK_BOX(reminder), st->wellbeing_status_label);
    gtk_box_append(GTK_BOX(box), reminder);

    GtkWidget *test = gtk_button_new_with_label("Проверить напоминание");
    gtk_widget_add_css_class(test, "ps-btn-primary");
    gtk_widget_set_halign(test, GTK_ALIGN_START);
    g_signal_connect(test, "clicked", G_CALLBACK(on_wellbeing_test), st);
    gtk_box_append(GTK_BOX(box), test);

    g_signal_connect(st->wellbeing_switch, "notify::active",
        G_CALLBACK(on_wellbeing_enabled), st);
    g_signal_connect(st->wellbeing_interval, "notify::selected",
        G_CALLBACK(on_wellbeing_interval_changed), st);
    return scroll;
}

static char *format_speed(GtkScale *scale, double value, gpointer data) {
    (void)scale;
    if (GPOINTER_TO_INT(data)) return g_strdup_printf("%.2f×", value);
    return fabs(value) < 0.001 ? g_strdup("0%") : g_strdup_printf("%+.0f%%", value * 100);
}

static GtkWidget *speed_control(State *st, GtkWidget *card, const char *name,
    gboolean scroll, double current) {
    GtkWidget *scale = gtk_scale_new_with_range(GTK_ORIENTATION_HORIZONTAL,
        scroll ? 0.1 : -1.0, scroll ? 3.0 : 1.0, 0.05);
    gtk_widget_set_size_request(scale, 228, -1);
    gtk_range_set_value(GTK_RANGE(scale), current);
    gtk_scale_set_draw_value(GTK_SCALE(scale), TRUE);
    gtk_scale_set_value_pos(GTK_SCALE(scale), GTK_POS_RIGHT);
    gtk_scale_set_format_value_func(GTK_SCALE(scale), format_speed, GINT_TO_POINTER(scroll), NULL);
    gtk_scale_add_mark(GTK_SCALE(scale), scroll ? 1.0 : 0.0, GTK_POS_BOTTOM, NULL);
    g_signal_connect(scale, "value-changed", G_CALLBACK(on_mouse_scale_changed), st);
    setting_row(card, name, scale);
    return scale;
}

static GtkWidget *build_mouse_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Мышь и тачпад"));

    double mouse_speed = 0.0, mouse_scroll_speed = 1.0;
    double touchpad_speed = 0.0, touchpad_scroll_speed = 1.0;
    gboolean natural_scroll = FALSE, tap_to_click = TRUE;
    gboolean disable_while_typing = TRUE;
    load_mouse_prefs(&mouse_speed, &mouse_scroll_speed,
        &touchpad_speed, &touchpad_scroll_speed,
        &natural_scroll, &tap_to_click, &disable_while_typing);

    st->mouse_loading = TRUE;
    GtkWidget *mouse_card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(mouse_card, "ps-card");
    gtk_box_append(GTK_BOX(mouse_card), plume_label("Мышь", "ps-card-title"));
    st->mouse_speed_scale = speed_control(st, mouse_card, "Скорость указателя", FALSE, mouse_speed);
    st->mouse_scroll_scale = speed_control(st, mouse_card, "Прокрутка колёсиком", TRUE, mouse_scroll_speed);
    gtk_box_append(GTK_BOX(box), mouse_card);

    GtkWidget *touchpad_card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(touchpad_card, "ps-card");
    gtk_box_append(GTK_BOX(touchpad_card), plume_label("Тачпад", "ps-card-title"));
    st->touchpad_speed_scale = speed_control(st, touchpad_card, "Скорость указателя", FALSE, touchpad_speed);
    st->touchpad_scroll_scale = speed_control(st, touchpad_card, "Прокрутка двумя пальцами", TRUE, touchpad_scroll_speed);
    gtk_box_append(GTK_BOX(touchpad_card), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));

    st->natural_scroll_switch = gtk_switch_new();
    st->tap_to_click_switch = gtk_switch_new();
    st->disable_while_typing_switch = gtk_switch_new();
    gtk_switch_set_active(GTK_SWITCH(st->natural_scroll_switch), natural_scroll);
    gtk_switch_set_active(GTK_SWITCH(st->tap_to_click_switch), tap_to_click);
    gtk_switch_set_active(GTK_SWITCH(st->disable_while_typing_switch),
        disable_while_typing);
    st->mouse_loading = FALSE;

    gtk_box_append(GTK_BOX(touchpad_card), setting_with_hint(
        "Естественная прокрутка",
        "Содержимое движется вслед за пальцами",
        st->natural_scroll_switch));
    setting_row(touchpad_card, "Касание для щелчка", st->tap_to_click_switch);
    setting_row(touchpad_card, "Отключать при наборе текста", st->disable_while_typing_switch);
    gtk_box_append(GTK_BOX(box), touchpad_card);

    st->mouse_status_label = gtk_label_new("Штрих под шкалой отмечает обычную скорость");
    gtk_widget_add_css_class(st->mouse_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->mouse_status_label), 0.0f);
    gtk_box_append(GTK_BOX(box), st->mouse_status_label);

    g_signal_connect(st->natural_scroll_switch, "notify::active",
        G_CALLBACK(on_mouse_switch_changed), st);
    g_signal_connect(st->tap_to_click_switch, "notify::active",
        G_CALLBACK(on_mouse_switch_changed), st);
    g_signal_connect(st->disable_while_typing_switch, "notify::active",
        G_CALLBACK(on_mouse_switch_changed), st);
    return scroll;
}

static GtkWidget *setting_row(GtkWidget *parent, const char *label, GtkWidget *control) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    gtk_widget_add_css_class(row, "ps-row");
    GtkWidget *name = plume_label(label, "ps-row-label");
    gtk_widget_set_hexpand(name, TRUE);
    gtk_label_set_wrap(GTK_LABEL(name), TRUE);
    gtk_label_set_mnemonic_widget(GTK_LABEL(name), control);
    gtk_widget_set_valign(control, GTK_ALIGN_CENTER);
    gtk_box_append(GTK_BOX(row), name);
    gtk_box_append(GTK_BOX(row), control);
    gtk_box_append(GTK_BOX(parent), row);
    return row;
}

static GtkWidget *panel_slider(State *st, GtkWidget *box, const char *name,
    const char *pref, int min, int max) {
    g_autofree char *value = plume_pref("panel.ini", pref, "100");
    double initial = 100;
    if (*value && strlen(value) <= 9 && strspn(value, "0123456789") == strlen(value))
        initial = g_ascii_strtod(value, NULL);
    GtkWidget *scale = gtk_scale_new_with_range(GTK_ORIENTATION_HORIZONTAL, min, max, 5);
    gtk_widget_set_size_request(scale, 208, -1);
    gtk_range_set_value(GTK_RANGE(scale), initial);
    gtk_scale_set_draw_value(GTK_SCALE(scale), TRUE);
    gtk_scale_set_value_pos(GTK_SCALE(scale), GTK_POS_RIGHT);
    gtk_scale_set_format_value_func(GTK_SCALE(scale), format_units, "%", NULL);
    g_signal_connect(scale, "value-changed", G_CALLBACK(on_panel_scale_modified), st);
    setting_row(box, name, scale);
    return scale;
}

static void desktop_icons_changed(GObject *object, GParamSpec *spec, gpointer data) {
    (void)spec;
    gboolean show = gtk_switch_get_active(GTK_SWITCH(object));
    if (!plume_set_pref("desktop.ini", "show_icons", show ? "true" : "false", NULL)) {
        g_signal_handlers_block_by_func(object, desktop_icons_changed, data);
        gtk_switch_set_active(GTK_SWITCH(object), !show);
        g_signal_handlers_unblock_by_func(object, desktop_icons_changed, data);
        show_error(data, "Не удалось сохранить настройки рабочего стола");
    }
}

static GtkWidget *wall_preview(GtkWidget *picture, int width, int height) {
    GtkWidget *frame = gtk_overlay_new();
    gtk_widget_add_css_class(frame, "ps-preview-wrap");
    gtk_widget_set_overflow(frame, GTK_OVERFLOW_HIDDEN);
    gtk_widget_set_size_request(frame, width, height);
    gtk_overlay_set_child(GTK_OVERLAY(frame), gtk_box_new(GTK_ORIENTATION_VERTICAL, 0));
    gtk_picture_set_content_fit(GTK_PICTURE(picture), GTK_CONTENT_FIT_COVER);
    gtk_overlay_add_overlay(GTK_OVERLAY(frame), picture);
    return frame;
}

static void choose_builtin_wall(GtkButton *button, gpointer data) {
    const char *path = g_object_get_data(G_OBJECT(button), "wallpaper");
    apply_wallpaper(data, path, TRUE);
    GtkWidget *popover = gtk_widget_get_ancestor(GTK_WIDGET(button), GTK_TYPE_POPOVER);
    gtk_popover_popdown(GTK_POPOVER(popover));
}

static void populate_wallpapers(GtkMenuButton *button, gpointer data) {
    GtkWidget *popover = gtk_popover_new();
    GtkWidget *grid = gtk_grid_new();
    gtk_grid_set_column_homogeneous(GTK_GRID(grid), TRUE);
    gtk_grid_set_column_spacing(GTK_GRID(grid), 8);
    gtk_grid_set_row_spacing(GTK_GRID(grid), 8);
    g_autofree char *root = plume_root();
    for (guint i = 0; i < G_N_ELEMENTS(wallpaper_files); i++) {
        char *path = g_build_filename(root, "assets", wallpaper_files[i], NULL);
        GtkWidget *item = gtk_button_new();
        gtk_widget_add_css_class(item, "ps-btn");
        GtkWidget *column = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
        g_autoptr(GdkPixbuf) thumb = gdk_pixbuf_new_from_file_at_scale(path, 300, 170, TRUE, NULL);
        g_autoptr(GdkTexture) texture = plume_texture_from_pixbuf(thumb);
        GtkWidget *preview = wall_preview(gtk_picture_new_for_paintable(GDK_PAINTABLE(texture)), 148, 84);
        gtk_box_append(GTK_BOX(column), preview);
        gtk_box_append(GTK_BOX(column), gtk_label_new(wallpaper_titles[i]));
        gtk_button_set_child(GTK_BUTTON(item), column);
        g_object_set_data_full(G_OBJECT(item), "wallpaper", path, g_free);
        g_signal_connect(item, "clicked", G_CALLBACK(choose_builtin_wall), data);
        gtk_grid_attach(GTK_GRID(grid), item, i % 2, i / 2, 1, 1);
    }
    GtkWidget *reset = gtk_button_new_with_label("Менять вместе с темой");
    gtk_widget_add_css_class(reset, "ps-btn");
    g_signal_connect(reset, "clicked", G_CALLBACK(on_reset_wall), data);
    g_signal_connect_swapped(reset, "clicked", G_CALLBACK(gtk_popover_popdown), popover);
    gtk_grid_attach(GTK_GRID(grid), reset, 0, 2, 2, 1);
    gtk_popover_set_child(GTK_POPOVER(popover), grid);
    gtk_menu_button_set_popover(button, popover);
}

static void on_font_selected(GtkDropDown *dropdown, GParamSpec *spec, gpointer data) {
    (void)spec;
    GtkStringObject *item = gtk_drop_down_get_selected_item(dropdown);
    if (!item) return;
    const char *family = gtk_string_object_get_string(item);
    g_autoptr(GError) error = NULL;
    if (!plume_set_pref("typography.ini", "family", family, &error)) {
        g_autofree char *current = plume_ui_font();
        GtkStringList *list = GTK_STRING_LIST(gtk_drop_down_get_model(dropdown));
        for (guint i = 0; gtk_string_list_get_string(list, i); i++) {
            if (g_str_equal(gtk_string_list_get_string(list, i), current)) {
                g_signal_handlers_block_by_func(dropdown, on_font_selected, data);
                gtk_drop_down_set_selected(dropdown, i);
                g_signal_handlers_unblock_by_func(dropdown, on_font_selected, data);
                break;
            }
        }
        show_error(data, error->message);
    } else if (g_getenv("PLUME_RUNTIME") && !plume_start("plume-apply-theme", NULL)) {
        show_error(data, "Не удалось обновить шрифт сеанса");
    }
}

static GtkWidget *font_chooser(State *st) {
    g_auto(GStrv) names = plume_ui_fonts();
    g_autofree char *current = plume_ui_font();
    if (!names[0]) return plume_label(current, "ps-muted");
    GtkWidget *dropdown = gtk_drop_down_new_from_strings((const char *const *)names);
    for (guint i = 0; names[i]; i++) {
        if (g_str_equal(names[i], current)) gtk_drop_down_set_selected(GTK_DROP_DOWN(dropdown), i);
    }
    g_signal_connect(dropdown, "notify::selected", G_CALLBACK(on_font_selected), st);
    return dropdown;
}

static GtkWidget *mode_button(const char *icon, const char *label) {
    GtkWidget *button = gtk_toggle_button_new();
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_halign(row, GTK_ALIGN_CENTER);
    gtk_box_append(GTK_BOX(row), gtk_image_new_from_icon_name(icon));
    gtk_box_append(GTK_BOX(row), gtk_label_new(label));
    gtk_button_set_child(GTK_BUTTON(button), row);
    return button;
}

static GtkWidget *build_appearance_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Внешний вид"));

    GtkWidget *wall = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 20);
    gtk_widget_add_css_class(wall, "ps-card");
    st->wall_pic = gtk_picture_new();
    GtkWidget *preview = wall_preview(st->wall_pic, 200, 112);
    gtk_box_append(GTK_BOX(wall), preview);
    GtkWidget *options = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_set_valign(options, GTK_ALIGN_CENTER);
    gtk_widget_set_hexpand(options, TRUE);
    gtk_box_append(GTK_BOX(options), plume_label("Обои рабочего стола", "ps-card-title"));
    st->wall_path_lbl = plume_label("", "ps-muted");
    gtk_label_set_ellipsize(GTK_LABEL(st->wall_path_lbl), PANGO_ELLIPSIZE_MIDDLE);
    gtk_label_set_max_width_chars(GTK_LABEL(st->wall_path_lbl), 32);
    gtk_box_append(GTK_BOX(options), st->wall_path_lbl);
    GtkWidget *buttons = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *gallery = gtk_menu_button_new();
    gtk_menu_button_set_label(GTK_MENU_BUTTON(gallery), "Коллекция");
    gtk_menu_button_set_create_popup_func(GTK_MENU_BUTTON(gallery), populate_wallpapers, st, NULL);
    gtk_box_append(GTK_BOX(buttons), gallery);
    GtkWidget *choose = gtk_button_new_with_label("Из файла…");
    gtk_widget_add_css_class(choose, "ps-btn");
    g_signal_connect(choose, "clicked", G_CALLBACK(on_choose_wall), st);
    gtk_box_append(GTK_BOX(buttons), choose);
    gtk_box_append(GTK_BOX(options), buttons);
    gtk_box_append(GTK_BOX(wall), options);
    gtk_box_append(GTK_BOX(box), wall);
    update_wall_preview(st);
    plume_watch(G_OBJECT(st->win), "wallpaper", update_wall_preview, st);

    GtkWidget *style = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(style, "ps-card");
    GtkWidget *modes = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 2);
    gtk_widget_add_css_class(modes, "ps-modes");
    gtk_box_set_homogeneous(GTK_BOX(modes), TRUE);
    st->btn_dark = mode_button("weather-clear-night-symbolic", "Тёмная");
    st->btn_light = mode_button("weather-clear-symbolic", "Светлая");
    gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(st->btn_dark), GTK_TOGGLE_BUTTON(st->btn_light));
    g_signal_connect(st->btn_dark, "toggled", G_CALLBACK(on_mode_toggled), st);
    g_signal_connect(st->btn_light, "toggled", G_CALLBACK(on_mode_toggled), st);
    gtk_box_append(GTK_BOX(modes), st->btn_light);
    gtk_box_append(GTK_BOX(modes), st->btn_dark);
    setting_row(style, "Тема", modes);
    gtk_box_append(GTK_BOX(style), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));

    GtkWidget *colors = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    const char *names[] = { "Синий", "Голубой", "Зелёный", "Янтарный", "Красный", "Фиолетовый" };
    for (int i = 0; i < N_ACCENTS; i++) {
        GtkWidget *sw = gtk_button_new_from_icon_name("object-select-symbolic");
        gtk_widget_set_valign(sw, GTK_ALIGN_CENTER);
        gtk_widget_add_css_class(sw, "ps-swatch");
        g_autofree char *cls = g_strdup_printf("ps-swatch-%d", i);
        gtk_widget_add_css_class(sw, cls);
        gtk_widget_set_tooltip_text(sw, names[i]);
        gtk_accessible_update_property(GTK_ACCESSIBLE(sw), GTK_ACCESSIBLE_PROPERTY_LABEL, names[i], -1);
        g_object_set_data(G_OBJECT(sw), "accent-hex", (gpointer)ACCENT_PRESETS[i]);
        g_signal_connect(sw, "clicked", G_CALLBACK(on_swatch_clicked), st);
        st->swatch_btns[i] = sw;
        gtk_box_append(GTK_BOX(colors), sw);
    }
    GtkWidget *custom = st->custom_swatch = plume_icon_button("color-select-symbolic", "Другой цвет");
    gtk_widget_add_css_class(custom, "ps-swatch");
    g_signal_connect(custom, "clicked", G_CALLBACK(on_choose_custom_color), st);
    gtk_box_append(GTK_BOX(colors), custom);
    setting_row(style, "Акцентный цвет", colors);
    gtk_box_append(GTK_BOX(style), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));
    setting_row(style, "Шрифт интерфейса", font_chooser(st));
    gtk_box_append(GTK_BOX(style), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));
    GtkWidget *icons = gtk_switch_new();
    g_autofree char *visible = plume_pref("desktop.ini", "show_icons", "false");
    gtk_switch_set_active(GTK_SWITCH(icons), g_str_equal(visible, "true"));
    g_signal_connect(icons, "notify::active", G_CALLBACK(desktop_icons_changed), st);
    setting_row(style, "Значки на рабочем столе", icons);
    gtk_box_append(GTK_BOX(box), style);
    apply_window_css(st);

    GtkWidget *panel = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(panel, "ps-card");
    gtk_box_append(GTK_BOX(panel), plume_label("Панель и док", "ps-card-title"));
    const char *positions[] = { "Сверху", "Снизу", "Слева", "Справа", NULL };
    st->panel_position = gtk_drop_down_new_from_strings(positions);
    gtk_drop_down_set_selected(GTK_DROP_DOWN(st->panel_position), plume_panel_edge());
    g_signal_connect(st->panel_position, "notify::selected", G_CALLBACK(on_panel_dropdown_changed), st);
    setting_row(panel, "Положение панели", st->panel_position);
    st->panel_memory = gtk_switch_new();
    g_autofree char *memory = plume_pref("panel.ini", "show_memory", "true");
    gtk_switch_set_active(GTK_SWITCH(st->panel_memory), !g_str_equal(memory, "false"));
    g_signal_connect(st->panel_memory, "notify::active", G_CALLBACK(on_panel_dropdown_changed), st);
    setting_row(panel, "Показывать загрузку ОЗУ", st->panel_memory);
    st->panel_scale = panel_slider(st, panel, "Масштаб панели", "scale", 75, 150);
    st->panel_opacity = panel_slider(st, panel, "Непрозрачность панели", "opacity", 20, 100);
    st->dock_opacity = panel_slider(st, panel, "Непрозрачность дока", "dock_opacity", 20, 100);
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    st->panel_status_label = plume_label("Док расположен у противоположного края", "ps-muted");
    gtk_label_set_wrap(GTK_LABEL(st->panel_status_label), TRUE);
    gtk_widget_set_hexpand(st->panel_status_label, TRUE);
    gtk_box_append(GTK_BOX(actions), st->panel_status_label);
    st->apply_panel = gtk_button_new_with_label("Применить");
    gtk_widget_add_css_class(st->apply_panel, "ps-btn-primary");
    gtk_widget_set_sensitive(st->apply_panel, FALSE);
    g_signal_connect(st->apply_panel, "clicked", G_CALLBACK(on_panel_apply), st);
    gtk_box_append(GTK_BOX(actions), st->apply_panel);
    gtk_box_append(GTK_BOX(panel), actions);
    gtk_box_append(GTK_BOX(box), panel);

    /* Карточка: Пресеты оформления */
    GtkWidget *prof_card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(prof_card, "ps-card");

    gtk_box_append(GTK_BOX(prof_card), make_field_header(
        "Сохранённые темы", NULL));

    st->profiles_flow = gtk_flow_box_new();
    gtk_flow_box_set_selection_mode(GTK_FLOW_BOX(st->profiles_flow), GTK_SELECTION_NONE);
    gtk_flow_box_set_row_spacing(GTK_FLOW_BOX(st->profiles_flow), 8);
    gtk_flow_box_set_column_spacing(GTK_FLOW_BOX(st->profiles_flow), 8);
    gtk_flow_box_set_max_children_per_line(GTK_FLOW_BOX(st->profiles_flow), 6);
    gtk_box_append(GTK_BOX(prof_card), st->profiles_flow);

    GtkWidget *save_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    st->profile_entry = gtk_entry_new();
    gtk_widget_add_css_class(st->profile_entry, "ps-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(st->profile_entry), "Название темы");
    gtk_widget_set_hexpand(st->profile_entry, TRUE);
    GtkWidget *save_btn = gtk_button_new_with_label("Сохранить тему");
    gtk_widget_add_css_class(save_btn, "ps-btn");
    g_signal_connect(save_btn, "clicked", G_CALLBACK(on_save_profile), st);
    gtk_box_append(GTK_BOX(save_row), st->profile_entry);
    gtk_box_append(GTK_BOX(save_row), save_btn);
    gtk_box_append(GTK_BOX(prof_card), save_row);
    gtk_box_append(GTK_BOX(box), prof_card);

    refresh_profiles_ui(st);

    return scroll;
}

static GtkWidget *build_keyboard_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Клавиатура"));

    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(card, "ps-card");

    gtk_box_append(GTK_BOX(card), make_field_header(
        "Активные раскладки",
        "Первая раскладка используется при входе. Можно добавить до четырёх."));

    st->kbd_list = gtk_list_box_new();
    gtk_widget_add_css_class(st->kbd_list, "ps-kbd-list");
    gtk_list_box_set_selection_mode(GTK_LIST_BOX(st->kbd_list), GTK_SELECTION_NONE);
    gtk_box_append(GTK_BOX(card), st->kbd_list);

    GtkWidget *add_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    st->dd_add_layout = gtk_drop_down_new(NULL, NULL);
    gtk_widget_set_hexpand(st->dd_add_layout, TRUE);
    st->btn_add_layout = gtk_button_new_with_label("Добавить");
    gtk_widget_add_css_class(st->btn_add_layout, "ps-btn-primary");
    g_signal_connect(st->btn_add_layout, "clicked", G_CALLBACK(on_add_layout), st);
    gtk_box_append(GTK_BOX(add_row), st->dd_add_layout);
    gtk_box_append(GTK_BOX(add_row), st->btn_add_layout);
    gtk_box_append(GTK_BOX(card), add_row);

    gtk_box_append(GTK_BOX(box), card);

    GtkWidget *tcard = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(tcard, "ps-card");
    gtk_box_append(GTK_BOX(tcard), make_field_header(
        "Смена раскладки",
        "Сочетание клавиш действует во всех приложениях"));
    st->dd_toggle = gtk_drop_down_new_from_strings(TOGGLE_LABELS);
    gtk_box_append(GTK_BOX(tcard), st->dd_toggle);
    gtk_box_append(GTK_BOX(box), tcard);

    st->kbd_status_lbl = gtk_label_new(NULL);
    gtk_widget_add_css_class(st->kbd_status_lbl, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->kbd_status_lbl), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(st->kbd_status_lbl), TRUE);
    gtk_box_append(GTK_BOX(box), st->kbd_status_lbl);

    load_keyboard_prefs(st);
    g_signal_connect(st->dd_toggle, "notify::selected", G_CALLBACK(on_toggle_changed), st);

    return scroll;
}

/* ==================== Конфиденциальность и безопасность ==================== */

static char *get_privacy_prefs_path(void) {
    char *dir = get_config_dir();
    char *path = g_build_filename(dir, "privacy.ini", NULL);
    g_free(dir);
    return path;
}

static void load_privacy_prefs(gboolean *auto_lock, guint *delay,
    gboolean *microphone_blocked) {
    *auto_lock = FALSE;
    *delay = 300;
    *microphone_blocked = FALSE;
    char *path = get_privacy_prefs_path();
    GKeyFile *key = g_key_file_new();
    if (g_key_file_load_from_file(key, path, G_KEY_FILE_NONE, NULL)) {
        GError *error = NULL;
        gboolean value = g_key_file_get_boolean(key, "Privacy", "auto_lock", &error);
        if (!error) *auto_lock = value;
        g_clear_error(&error);
        gint seconds = g_key_file_get_integer(key, "Privacy", "lock_delay", &error);
        if (!error && seconds >= 60 && seconds <= 3600) *delay = (guint)seconds;
        g_clear_error(&error);
        value = g_key_file_get_boolean(key, "Privacy", "microphone_blocked", &error);
        if (!error) *microphone_blocked = value;
        g_clear_error(&error);
    }
    g_key_file_unref(key);
    g_free(path);
}

static void save_and_apply_privacy(State *st, GtkWidget *changed) {
    gboolean auto_lock = gtk_switch_get_active(GTK_SWITCH(st->privacy_lock_switch));
    if (st->privacy_lock_delay)
        gtk_widget_set_sensitive(st->privacy_lock_delay, auto_lock);
    gboolean microphone_blocked = gtk_switch_get_active(
        GTK_SWITCH(st->privacy_microphone_switch));
    guint selected = gtk_drop_down_get_selected(GTK_DROP_DOWN(st->privacy_lock_delay));
    static const guint delays[] = { 60, 300, 600, 900, 1800 };
    guint delay = selected < G_N_ELEMENTS(delays) ? delays[selected] : 300;
    GKeyFile *key = g_key_file_new();
    g_autofree char *path = get_privacy_prefs_path();
    g_key_file_load_from_file(key, path, G_KEY_FILE_KEEP_COMMENTS, NULL);
    g_key_file_set_boolean(key, "Privacy", "clipboard_history",
        gtk_switch_get_active(GTK_SWITCH(st->privacy_clipboard_switch)));
    g_key_file_set_boolean(key, "Privacy", "auto_lock", auto_lock);
    g_key_file_set_boolean(key, "Privacy", "lock_on_suspend",
        gtk_switch_get_active(GTK_SWITCH(st->privacy_lock_sleep)));
    g_key_file_set_integer(key, "Privacy", "lock_delay", delay);
    g_key_file_set_boolean(key, "Privacy", "microphone_blocked", microphone_blocked);
    gsize length = 0;
    char *data = g_key_file_to_data(key, &length, NULL);
    gboolean saved = g_file_set_contents_full(path, data, length, G_FILE_SET_CONTENTS_CONSISTENT, 0600, NULL);
    g_free(data);
    g_key_file_unref(key);
    if (!saved) {
        gtk_label_set_text(GTK_LABEL(st->privacy_status_label), "Не удалось сохранить параметры");
        return;
    }

    gboolean nested = g_strcmp0(g_getenv("PLUME_NESTED"), "1") == 0;
    if (changed == st->privacy_clipboard_switch) {
        plume_start("plume-services", "clipboard");
    } else if (changed == st->privacy_microphone_switch) {
        if (!nested) {
            char *mute[] = { "wpctl", "set-mute", "@DEFAULT_AUDIO_SOURCE@",
                microphone_blocked ? "1" : "0", NULL };
            run_command_background(mute);
        }
    } else if (!nested) {
        plume_start("plume-services", "idle");
    }
    gtk_label_set_text(GTK_LABEL(st->privacy_status_label),
        nested && changed != st->privacy_clipboard_switch
            ? "Настройка сохранена для основного сеанса Plume" : "Настройка сохранена");
}

static void on_privacy_changed(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)object;
    (void)pspec;
    State *st = user_data;
    if (!st->privacy_loading) save_and_apply_privacy(st, GTK_WIDGET(object));
}

static GtkWidget *build_privacy_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("Конфиденциальность"));
    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 16);
    gtk_widget_add_css_class(card, "ps-card");
    st->privacy_clipboard_switch = gtk_switch_new();
    gtk_box_append(GTK_BOX(card), setting_with_hint("История буфера обмена",
        "Сохранять до 30 текстов и изображений локально. Super + V открывает историю и позволяет удалить записи. Отключение останавливает запись и сохраняет прежние элементы.",
        st->privacy_clipboard_switch));
    gtk_box_append(GTK_BOX(card), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));
    st->privacy_lock_switch = gtk_switch_new();
    gtk_box_append(GTK_BOX(card), setting_with_hint("Автоматическая блокировка экрана",
        "Блокировать экран при простое. Вручную — Super + L.",
        st->privacy_lock_switch));
    st->privacy_lock_delay = gtk_drop_down_new_from_strings((const char *const[]) {
        "1 минуту", "5 минут", "10 минут", "15 минут", "30 минут", NULL });
    setting_row(card, "Задержка блокировки", st->privacy_lock_delay);
    st->privacy_lock_sleep = gtk_switch_new();
    gtk_box_append(GTK_BOX(card), setting_with_hint("Блокировать экран перед сном",
        "После выхода из сна потребуется пароль. Работает и при выключенном таймере простоя.",
        st->privacy_lock_sleep));
    gtk_box_append(GTK_BOX(card), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));
    st->privacy_microphone_switch = gtk_switch_new();
    gtk_box_append(GTK_BOX(card), setting_with_hint("Заглушить микрофон",
        "Выключить основной микрофон сейчас и при следующем входе в Plume",
        st->privacy_microphone_switch));
    gtk_box_append(GTK_BOX(box), card);
    st->privacy_status_label = gtk_label_new("Параметры применяются сразу");
    gtk_widget_add_css_class(st->privacy_status_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->privacy_status_label), 0.0f);
    gtk_box_append(GTK_BOX(box), st->privacy_status_label);

    gboolean auto_lock, microphone_blocked;
    guint delay;
    load_privacy_prefs(&auto_lock, &delay, &microphone_blocked);
    const guint values[] = { 60, 300, 600, 900, 1800 };
    guint selected = 1;
    for (guint i = 0; i < G_N_ELEMENTS(values); i++) if (values[i] == delay) selected = i;
    st->privacy_loading = TRUE;
    g_autofree char *history = plume_pref("privacy.ini", "clipboard_history", "true");
    g_autofree char *sleep_lock = plume_pref("privacy.ini", "lock_on_suspend", "true");
    gtk_switch_set_active(GTK_SWITCH(st->privacy_clipboard_switch), g_str_equal(history, "true"));
    gtk_switch_set_active(GTK_SWITCH(st->privacy_lock_sleep), !g_str_equal(sleep_lock, "false"));
    gtk_switch_set_active(GTK_SWITCH(st->privacy_lock_switch), auto_lock);
    gtk_drop_down_set_selected(GTK_DROP_DOWN(st->privacy_lock_delay), selected);
    gtk_widget_set_sensitive(st->privacy_lock_delay, auto_lock);
    gtk_switch_set_active(GTK_SWITCH(st->privacy_microphone_switch), microphone_blocked);
    st->privacy_loading = FALSE;
    g_signal_connect(st->privacy_clipboard_switch, "notify::active",
        G_CALLBACK(on_privacy_changed), st);
    g_signal_connect(st->privacy_lock_switch, "notify::active",
        G_CALLBACK(on_privacy_changed), st);
    g_signal_connect(st->privacy_lock_delay, "notify::selected",
        G_CALLBACK(on_privacy_changed), st);
    g_signal_connect(st->privacy_lock_sleep, "notify::active",
        G_CALLBACK(on_privacy_changed), st);
    g_signal_connect(st->privacy_microphone_switch, "notify::active",
        G_CALLBACK(on_privacy_changed), st);
    return scroll;
}

/* ==================== Система ==================== */

static GtkWidget *build_about_page(void);

static void system_check_child_setup(gpointer data) {
    (void)data;
    setsid();
}

static void stop_system_check(State *st) {
    if (!st->system_process || st->system_installing) return;
    const char *identifier = g_subprocess_get_identifier(st->system_process);
    if (identifier) {
        pid_t pid = (pid_t)g_ascii_strtoll(identifier, NULL, 10);
        if (pid > 1 && kill(-pid, SIGTERM) != 0)
            g_subprocess_send_signal(st->system_process, SIGTERM);
    }
}

static gboolean on_system_check_timeout(gpointer user_data) {
    State *st = user_data;
    st->system_check_timeout = 0;
    if (st->system_updates_running && !st->system_installing) {
        st->system_updates_timed_out = TRUE;
        stop_system_check(st);
    }
    return G_SOURCE_REMOVE;
}

static void on_system_cancel(GtkButton *button, gpointer user_data) {
    State *st = user_data;
    if (st->system_installing) return;
    if (!st->system_updates_running) {
        gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_install_revealer), FALSE);
        gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_results_revealer), FALSE);
        gtk_widget_set_sensitive(st->system_install_button, FALSE);
        gtk_widget_set_sensitive(GTK_WIDGET(button), FALSE);
        gtk_label_set_text(GTK_LABEL(st->system_updates_label),
            "Проверка выполняется только по кнопке");
        return;
    }
    st->system_updates_cancelled = TRUE;
    gtk_widget_set_sensitive(GTK_WIDGET(button), FALSE);
    gtk_label_set_text(GTK_LABEL(st->system_updates_label), "Отменяем проверку…");
    stop_system_check(st);
}

static gboolean on_settings_close(GtkWindow *window, gpointer user_data) {
    (void)window;
    State *st = user_data;
    if (st->input_timeout) {
        g_source_remove(st->input_timeout);
        st->input_timeout = 0;
        plume_start("plume-apply-theme",
            st->input_status == st->access_status_label ? "--typography" : "--input");
    }
    stop_system_check(st);
    g_clear_object(&st->system_process);
    return FALSE;
}

static void on_system_updates_finished(GObject *source, GAsyncResult *result,
    gpointer user_data) {
    State *st = user_data;
    char *output = NULL;
    char *error_output = NULL;
    GError *error = NULL;
    gboolean received = g_subprocess_communicate_utf8_finish(
        G_SUBPROCESS(source), result, &output, &error_output, &error);
    if (st->system_process != G_SUBPROCESS(source)) {
        g_clear_error(&error);
        g_free(error_output);
        g_free(output);
        return;
    }
    if (st->system_check_timeout) {
        g_source_remove(st->system_check_timeout);
        st->system_check_timeout = 0;
    }
    g_clear_object(&st->system_process);
    st->system_updates_running = FALSE;
    gtk_widget_set_sensitive(st->system_updates_button, TRUE);
    gtk_widget_set_sensitive(st->system_cancel_button, FALSE);
    gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_install_revealer), FALSE);
    gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_results_revealer), FALSE);
    clear_box(st->system_updates_list);
    int exit_status = received && g_subprocess_get_if_exited(G_SUBPROCESS(source))
        ? g_subprocess_get_exit_status(G_SUBPROCESS(source)) : -1;
    if (st->system_updates_cancelled) {
        gtk_label_set_text(GTK_LABEL(st->system_updates_label), "Проверка отменена");
    } else if (st->system_updates_timed_out) {
        gtk_label_set_text(GTK_LABEL(st->system_updates_label),
            "Проверка заняла больше 30 секунд. Проверь подключение к сети и зеркала pacman.");
    } else if (exit_status == 2) {
        gtk_label_set_text(GTK_LABEL(st->system_updates_label),
            "Обновлений нет");
    } else if (!received || exit_status != 0) {
        gtk_label_set_text(GTK_LABEL(st->system_updates_label),
            error_output && *error_output ? error_output : "Не удалось проверить обновления");
    } else if (!output || !*output) {
        gtk_label_set_text(GTK_LABEL(st->system_updates_label),
            "Система обновлена");
    } else {
        char **lines = g_strsplit(output, "\n", -1);
        guint count = 0;
        for (guint i = 0; lines[i]; i++) {
            g_strstrip(lines[i]);
            if (!lines[i][0]) continue;
            GtkWidget *line = gtk_label_new(lines[i]);
            gtk_label_set_xalign(GTK_LABEL(line), 0.0f);
            gtk_label_set_selectable(GTK_LABEL(line), TRUE);
            gtk_label_set_ellipsize(GTK_LABEL(line), PANGO_ELLIPSIZE_END);
            gtk_widget_set_tooltip_text(line, lines[i]);
            gtk_box_append(GTK_BOX(st->system_updates_list), line);
            count++;
        }
        char *status = g_strdup_printf("Доступно обновлений: %u", count);
        gtk_label_set_text(GTK_LABEL(st->system_updates_label), status);
        gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_install_revealer), count > 0);
        gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_results_revealer), count > 0);
        gtk_widget_set_sensitive(st->system_cancel_button, count > 0);
        g_free(status);
        g_strfreev(lines);
    }
    g_clear_error(&error);
    g_free(error_output);
    g_free(output);
}

static void on_system_check_updates(GtkButton *button, gpointer user_data) {
    State *st = user_data;
    if (st->system_updates_running) return;
    gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_install_revealer), FALSE);
    gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_results_revealer), FALSE);
    gtk_widget_set_sensitive(st->system_cancel_button, FALSE);
    gtk_label_set_text(GTK_LABEL(st->system_updates_label), "Проверяем обновления…");
    GError *error = NULL;
    GSubprocessLauncher *launcher = g_subprocess_launcher_new(
        G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE);
    g_subprocess_launcher_set_child_setup(launcher, system_check_child_setup, NULL, NULL);
    GSubprocess *process = g_subprocess_launcher_spawn(launcher, &error, "checkupdates", NULL);
    g_object_unref(launcher);
    if (!process) {
        gtk_label_set_text(GTK_LABEL(st->system_updates_label),
            "Установи пакет pacman-contrib для проверки обновлений");
        g_clear_error(&error);
        return;
    }
    st->system_updates_running = TRUE;
    st->system_updates_cancelled = FALSE;
    st->system_updates_timed_out = FALSE;
    st->system_check_timeout = g_timeout_add_seconds(30, on_system_check_timeout, st);
    gtk_widget_set_sensitive(st->system_install_button, TRUE);
    st->system_process = g_object_ref(process);
    st->system_updates_button = GTK_WIDGET(button);
    gtk_widget_set_sensitive(GTK_WIDGET(button), FALSE);
    gtk_widget_set_sensitive(st->system_cancel_button, TRUE);
    g_subprocess_communicate_utf8_async(process, NULL, NULL,
        on_system_updates_finished, st);
    g_object_unref(process);
}

static void on_system_install_finished(GObject *source, GAsyncResult *result,
    gpointer user_data) {
    State *st = user_data;
    GError *error = NULL;
    g_subprocess_wait_finish(G_SUBPROCESS(source), result, &error);
    g_clear_error(&error);
    if (st->system_process != G_SUBPROCESS(source)) return;
    g_clear_object(&st->system_process);
    st->system_installing = FALSE;
    st->system_updates_running = FALSE;
    gtk_widget_set_sensitive(st->system_updates_button, TRUE);
    gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_install_revealer), FALSE);
    gtk_revealer_set_reveal_child(GTK_REVEALER(st->system_results_revealer), FALSE);
    gtk_label_set_text(GTK_LABEL(st->system_updates_label),
        "Окно обновления закрыто. Проверь обновления ещё раз.");
}

static void on_system_install(GtkButton *button, gpointer user_data) {
    State *st = user_data;
    if (st->system_updates_running) return;
    GError *error = NULL;
    GSubprocess *process = g_subprocess_new(G_SUBPROCESS_FLAGS_NONE, &error,
        "plume-terminal", "--title", "Обновление системы — Plume", "-e", "sh", "-c",
        "sudo pacman -Syu; result=$?; printf '\\nКод завершения: %s\\nНажми Enter, чтобы закрыть окно.\\n' \"$result\"; "
        "read -r answer; exit \"$result\"", NULL);
    if (!process) {
        gtk_label_set_text(GTK_LABEL(st->system_updates_label),
            "Не удалось открыть Терминал Plume для обновления");
        g_clear_error(&error);
        return;
    }
    st->system_process = g_object_ref(process);
    st->system_installing = TRUE;
    st->system_updates_running = TRUE;
    gtk_widget_set_sensitive(st->system_updates_button, FALSE);
    gtk_widget_set_sensitive(GTK_WIDGET(button), FALSE);
    gtk_widget_set_sensitive(st->system_cancel_button, FALSE);
    gtk_label_set_text(GTK_LABEL(st->system_updates_label),
        "Подтверди обновление в терминале. Отмена проверки доступна до начала установки.");
    g_subprocess_wait_async(process, NULL, on_system_install_finished, st);
    g_object_unref(process);
}

static GtkWidget *build_system_page(State *st) {
    GtkWidget *box;
    GtkWidget *scroll = settings_page(&box);
    gtk_box_append(GTK_BOX(box), make_section_title("О системе"));
    gtk_box_append(GTK_BOX(box), build_about_page());
    GtkWidget *updates = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(updates, "ps-card");
    GtkWidget *title = gtk_label_new("Обновления пакетов");
    gtk_widget_add_css_class(title, "ps-card-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    st->system_updates_label = gtk_label_new(
        "После проверки можно выбрать, устанавливать ли обновления в терминале.");
    gtk_widget_add_css_class(st->system_updates_label, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(st->system_updates_label), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(st->system_updates_label), TRUE);
    gtk_label_set_wrap_mode(GTK_LABEL(st->system_updates_label), PANGO_WRAP_WORD_CHAR);
    gtk_label_set_max_width_chars(GTK_LABEL(st->system_updates_label), 60);
    GtkWidget *check = gtk_button_new_with_label("Проверить обновления");
    st->system_updates_button = check;
    gtk_widget_add_css_class(check, "ps-btn-primary");
    gtk_widget_set_halign(check, GTK_ALIGN_START);
    g_signal_connect(check, "clicked", G_CALLBACK(on_system_check_updates), st);
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    st->system_install_button = gtk_button_new_with_label("Обновить");
    gtk_widget_add_css_class(st->system_install_button, "ps-btn-primary");
    st->system_install_revealer = gtk_revealer_new();
    gtk_revealer_set_transition_type(GTK_REVEALER(st->system_install_revealer),
        GTK_REVEALER_TRANSITION_TYPE_SLIDE_RIGHT);
    gtk_revealer_set_transition_duration(GTK_REVEALER(st->system_install_revealer), 240);
    gtk_revealer_set_child(GTK_REVEALER(st->system_install_revealer), st->system_install_button);
    g_signal_connect(st->system_install_button, "clicked", G_CALLBACK(on_system_install), st);
    st->system_cancel_button = gtk_button_new_with_label("Отмена");
    gtk_widget_add_css_class(st->system_cancel_button, "ps-btn-danger");
    gtk_widget_set_sensitive(st->system_cancel_button, FALSE);
    g_signal_connect(st->system_cancel_button, "clicked", G_CALLBACK(on_system_cancel), st);
    gtk_box_append(GTK_BOX(actions), check);
    gtk_box_append(GTK_BOX(actions), st->system_install_revealer);
    gtk_box_append(GTK_BOX(actions), st->system_cancel_button);
    st->system_updates_list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    GtkWidget *list_scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(list_scroll),
        GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_max_content_height(GTK_SCROLLED_WINDOW(list_scroll), 240);
    gtk_scrolled_window_set_propagate_natural_height(GTK_SCROLLED_WINDOW(list_scroll), TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(list_scroll), st->system_updates_list);
    st->system_results_revealer = gtk_revealer_new();
    gtk_revealer_set_transition_type(GTK_REVEALER(st->system_results_revealer),
        GTK_REVEALER_TRANSITION_TYPE_SLIDE_DOWN);
    gtk_revealer_set_transition_duration(GTK_REVEALER(st->system_results_revealer), 300);
    gtk_revealer_set_child(GTK_REVEALER(st->system_results_revealer), list_scroll);
    gtk_box_append(GTK_BOX(updates), title);
    gtk_box_append(GTK_BOX(updates), st->system_updates_label);
    gtk_box_append(GTK_BOX(updates), actions);
    gtk_box_append(GTK_BOX(updates), st->system_results_revealer);
    gtk_box_append(GTK_BOX(box), updates);
    return scroll;
}

static GtkWidget *build_about_page(void) {
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 16);

    GtkWidget *hero = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 16);
    gtk_widget_add_css_class(hero, "ps-card");

    char *root = plume_root();
    char *logo = g_build_filename(root, "assets", "plume-logo-clean.svg", NULL);
    g_free(root);
    GtkWidget *img = g_file_test(logo, G_FILE_TEST_IS_REGULAR)
        ? gtk_image_new_from_file(logo)
        : gtk_image_new_from_icon_name("preferences-system");
    gtk_image_set_pixel_size(GTK_IMAGE(img), 56);
    g_free(logo);
    gtk_box_append(GTK_BOX(hero), img);

    GtkWidget *htxt = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_set_valign(htxt, GTK_ALIGN_CENTER);
    GtkWidget *name = gtk_label_new("Plume");
    gtk_widget_add_css_class(name, "ps-hero-title");
    gtk_label_set_xalign(GTK_LABEL(name), 0.0f);
    GtkWidget *ver = gtk_label_new("Версия 0.1.0-beta1");
    gtk_widget_add_css_class(ver, "ps-muted");
    gtk_label_set_xalign(GTK_LABEL(ver), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(ver), TRUE);
    gtk_box_append(GTK_BOX(htxt), name);
    gtk_box_append(GTK_BOX(htxt), ver);
    gtk_box_append(GTK_BOX(hero), htxt);
    gtk_box_append(GTK_BOX(box), hero);

    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(card, "ps-card");

    char *os_name = read_os_pretty_name();
    struct utsname u;
    const char *kernel = (uname(&u) == 0) ? u.release : "неизвестно";

    gtk_box_append(GTK_BOX(card), make_distro_row(os_name));
    gtk_box_append(GTK_BOX(card), make_info_row("Ядро", kernel));
    gtk_box_append(GTK_BOX(card), make_info_row("Композитор", "Wayfire (wlroots · Wayland)"));
    gtk_box_append(GTK_BOX(card), make_info_row("Компоненты", "Waybar · Mako · GTK4"));
    gtk_box_append(GTK_BOX(card), make_info_row("Репозиторий", "github.com/etern4llyfunny/plume"));
    g_free(os_name);

    gtk_box_append(GTK_BOX(box), card);
    return box;
}

typedef struct {
    const char *id, *title, *icon, *keywords;
    GtkWidget *(*build)(State *);
    void (*refresh)(State *);
    gboolean new_group;
} SettingsPage;

static const SettingsPage pages[] = {
    { "appearance", "Внешний вид", "preferences-desktop-appearance-symbolic",
        "тема темная тёмная светлая акцент цвет шрифт гарнитура текст панель док обои фон значки прозрачность waybar озу память ram",
        build_appearance_page, NULL, FALSE },
    { "multitasking", "Окна и рабочие столы", "preferences-desktop-multitasking-symbolic",
        "многозадачность рабочий стол горячие клавиши сочетания обзор комбинации super",
        build_multitasking_page, refresh_workspaces, FALSE },
    { "notifications", "Уведомления", "preferences-system-notifications-symbolic",
        "не беспокоить баннеры сообщения календарь mako",
        build_notifications_page, NULL, FALSE },
    { "applications", "Приложения", "view-app-grid-symbolic",
        "программы по умолчанию браузер автозапуск старт mime терминал консоль оболочка terminal",
        build_applications_page, refresh_applications, FALSE },
    { "search", "Поиск приложений", "system-search-symbolic",
        "меню лаунчер команды описания super d", build_search_page, NULL, FALSE },
    { "wifi", "Wi-Fi", "network-wireless-symbolic",
        "беспроводная сеть роутер интернет пароль ssid вайфай вай фай",
        build_wifi_page, NULL, TRUE },
    { "network", "Сеть", "network-wired-symbolic",
        "интернет ethernet кабель проводная vpn ip dns подключение",
        build_network_page, NULL, FALSE },
    { "bluetooth", "Bluetooth", "bluetooth-symbolic",
        "блютуз наушники гарнитура колонка геймпад адаптер",
        build_bluetooth_page, NULL, FALSE },
    { "displays", "Дисплеи", "video-display-symbolic",
        "экран монитор разрешение герцовка частота масштаб ориентация поворот расположение",
        build_displays_page, refresh_displays, TRUE },
    { "sound", "Звук", "audio-volume-high-symbolic",
        "аудио громкость колонки наушники микрофон микшер pipewire",
        build_sound_page, NULL, FALSE },
    { "power", "Питание", "gnome-power-manager-symbolic",
        "батарея аккумулятор заряд энергопотребление производительность",
        build_power_page, refresh_power, FALSE },
    { "keyboard", "Клавиатура", "input-keyboard-symbolic",
        "раскладка язык ввода переключение alt shift", build_keyboard_page, NULL, FALSE },
    { "mouse", "Мышь и тачпад", "input-mouse-symbolic",
        "сенсорная панель курсор скорость прокрутка скролл касание", build_mouse_page, NULL, FALSE },
    { "color", "Ночной свет", "weather-clear-night-symbolic",
        "управление цветом теплые цвета температура синий фильтр gammastep", build_color_page, NULL, FALSE },
    { "printers", "Принтеры", "printer-symbolic",
        "печать cups ipp сканер", build_printers_page, refresh_printers, FALSE },
    { "accessibility", "Доступность", "preferences-desktop-accessibility-symbolic",
        "специальные возможности крупный текст шрифт анимации размер курсора указателя",
        build_accessibility_page, NULL, TRUE },
    { "wellbeing", "Перерывы", "alarm-symbolic",
        "благополучие отдых глаза таймер напоминания", build_wellbeing_page, refresh_wellbeing_status, FALSE },
    { "privacy", "Конфиденциальность", "preferences-system-privacy-symbolic",
        "блокировка экрана сон пароль микрофон приватность безопасность история буфер обмена",
        build_privacy_page, NULL, FALSE },
    { "system", "О системе", "preferences-system-details-symbolic",
        "версия ядро дистрибутив обновления pacman plume", build_system_page, NULL, FALSE }
};

/* Keep controls close to their labels on wide displays. On small screens
 * the scroller can shrink below the natural width of the longest row. */
static void fit_page(GtkAdjustment *width, GParamSpec *spec, gpointer data) {
    (void)spec;
    GtkWidget *box = data;
    int available = (int)gtk_adjustment_get_page_size(width);
    int margin = MAX(0, (available - 844) / 2);
    gtk_widget_set_margin_start(box, margin);
    gtk_widget_set_margin_end(box, margin);
    if (available < 610)
        gtk_widget_add_css_class(box, "narrow");
    else
        gtk_widget_remove_css_class(box, "narrow");
}

static void on_nav_selected(GtkListBox *box, GtkListBoxRow *row, gpointer user_data) {
    (void)box;
    if (!row) return;
    State *st = user_data;
    const SettingsPage *page = g_object_get_data(G_OBJECT(row), "page");
    if (!gtk_stack_get_child_by_name(GTK_STACK(st->stack), page->id)) {
        GtkWidget *content = page->build(st);
        GtkScrolledWindow *scroll = GTK_SCROLLED_WINDOW(content);
        GtkWidget *viewport = gtk_scrolled_window_get_child(scroll);
        GtkWidget *body = gtk_viewport_get_child(GTK_VIEWPORT(viewport));
        GtkAdjustment *width = gtk_scrolled_window_get_hadjustment(scroll);
        g_signal_connect_object(width, "notify::page-size", G_CALLBACK(fit_page), body, 0);
        gtk_stack_add_named(GTK_STACK(st->stack), content, page->id);
    }
    gtk_stack_set_visible_child_name(GTK_STACK(st->stack), page->id);
    if (page->refresh) page->refresh(st);
}

static gboolean filter_nav(GtkListBoxRow *row, gpointer data) {
    State *st = data;
    const char *label = g_object_get_data(G_OBJECT(row), "keywords");
    for (guint i = 0; st->words && st->words[i]; i++)
        if (*st->words[i] && !strstr(label, st->words[i])) return FALSE;
    return TRUE;
}

static void nav_divider(GtkListBoxRow *row, GtkListBoxRow *before, gpointer data) {
    State *st = data;
    const SettingsPage *page = g_object_get_data(G_OBJECT(row), "page");
    gboolean show = before && page->new_group && !st->words;
    if (show && !gtk_list_box_row_get_header(row))
        gtk_list_box_row_set_header(row, gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));
    else if (!show)
        gtk_list_box_row_set_header(row, NULL);
}

static void on_nav_search_changed(GtkEditable *entry, gpointer user_data) {
    State *st = user_data;
    g_autofree char *needle = g_utf8_casefold(gtk_editable_get_text(entry), -1);
    g_strfreev(st->words);
    st->words = *g_strstrip(needle) ? g_strsplit_set(needle, " \t", -1) : NULL;
    gtk_list_box_invalidate_filter(GTK_LIST_BOX(st->nav));
    gtk_list_box_invalidate_headers(GTK_LIST_BOX(st->nav));
}

/* Deep links may select a row before the sidebar's first allocation. */
static gboolean reveal_selected_page(GtkWidget *nav, GdkFrameClock *clock, gpointer data) {
    (void)clock; (void)data;
    GtkListBoxRow *row = gtk_list_box_get_selected_row(GTK_LIST_BOX(nav));
    if (!row || !gtk_widget_get_child_visible(GTK_WIDGET(row))) return G_SOURCE_REMOVE;
    GtkWidget *scroll = gtk_widget_get_ancestor(nav, GTK_TYPE_SCROLLED_WINDOW);
    if (!scroll) return G_SOURCE_REMOVE;
    GtkAdjustment *position = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(scroll));
    graphene_rect_t rect;
    if (gtk_adjustment_get_page_size(position) <= 0 ||
        !gtk_widget_compute_bounds(GTK_WIDGET(row), nav, &rect) || rect.size.height <= 0)
        return G_SOURCE_CONTINUE;
    const double first = gtk_adjustment_get_value(position);
    const double last = first + gtk_adjustment_get_page_size(position);
    if (rect.origin.y < first || rect.origin.y + rect.size.height > last) {
        gtk_adjustment_set_value(position, rect.origin.y -
            (gtk_adjustment_get_page_size(position) - rect.size.height) / 2);
    }
    return G_SOURCE_REMOVE;
}

static void nav_resized(GtkAdjustment *adjustment, GParamSpec *param, gpointer data) {
    (void)adjustment; (void)param;
    GtkWidget *list = data;
    gtk_widget_add_tick_callback(list, reveal_selected_page, NULL, NULL);
}

static void select_page(State *st, guint index) {
    GtkListBox *list = GTK_LIST_BOX(st->nav);
    gtk_editable_set_text(GTK_EDITABLE(st->search), "");
    GtkListBoxRow *row = gtk_list_box_get_row_at_index(list, index);
    gtk_list_box_select_row(list, row);
    if (st->compact) {
        gtk_menu_button_popdown(GTK_MENU_BUTTON(st->nav_menu));
    } else {
        gtk_widget_grab_focus(GTK_WIDGET(row));
        gtk_widget_add_tick_callback(st->nav, reveal_selected_page, NULL, NULL);
    }
}

static void on_nav_search_activate(GtkSearchEntry *entry, gpointer user_data) {
    (void)entry;
    State *st = user_data;
    for (guint i = 0; i < G_N_ELEMENTS(pages); i++) {
        GtkListBoxRow *row = gtk_list_box_get_row_at_index(GTK_LIST_BOX(st->nav), i);
        if (filter_nav(row, st)) {
            select_page(st, i);
            return;
        }
    }
}

static gboolean settings_key(GtkEventControllerKey *keys, guint keyval,
    guint keycode, GdkModifierType mods, gpointer data) {
    (void)keys; (void)keycode;
    State *st = data;
    if ((mods & GDK_CONTROL_MASK) && (gdk_keyval_to_lower(keyval) == GDK_KEY_f ||
        gdk_keyval_to_lower(keyval) == GDK_KEY_Cyrillic_a)) {
        if (st->compact) gtk_menu_button_popup(GTK_MENU_BUTTON(st->nav_menu));
        gtk_widget_grab_focus(st->search);
        gtk_editable_select_region(GTK_EDITABLE(st->search), 0, -1);
        return TRUE;
    }
    if (keyval == GDK_KEY_Escape && st->words) {
        gtk_editable_set_text(GTK_EDITABLE(st->search), "");
        return TRUE;
    }
    return FALSE;
}

static void add_nav_item(GtkWidget *list, const SettingsPage *page) {
    GtkWidget *hbox = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *icon = gtk_image_new_from_icon_name(page->icon);
    gtk_widget_add_css_class(icon, "ps-nav-icon");
    GtkWidget *label = plume_label(page->title, NULL);
    gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_END);
    gtk_box_append(GTK_BOX(hbox), icon);
    gtk_box_append(GTK_BOX(hbox), label);

    GtkWidget *row = gtk_list_box_row_new();
    gtk_list_box_row_set_child(GTK_LIST_BOX_ROW(row), hbox);
    g_object_set_data(G_OBJECT(row), "page", (gpointer)page);
    g_autofree char *keywords = g_strjoin(" ", page->title, page->id, page->keywords, NULL);
    g_object_set_data_full(G_OBJECT(row), "keywords", g_utf8_casefold(keywords, -1), g_free);
    gtk_list_box_append(GTK_LIST_BOX(list), row);
}

static void nav_activated(GtkListBox *list, GtkListBoxRow *row, gpointer data) {
    (void)list; (void)row;
    State *st = data;
    if (st->compact) gtk_menu_button_popdown(GTK_MENU_BUTTON(st->nav_menu));
}

static void settings_layout(GdkSurface *surface, int width, int height, gpointer data) {
    (void)surface;
    State *st = data;
    gboolean compact = width < 900;
    if (compact)
        gtk_widget_set_size_request(st->sidebar, 264, CLAMP(height - 140, 152, 540));
    if (st->compact == compact) return;
    st->compact = compact;

    /* Move the same list so the filter, keyboard focus and selection survive. */
    GtkWidget *root = gtk_window_get_child(GTK_WINDOW(st->win));
    GtkMenuButton *button = GTK_MENU_BUTTON(st->nav_menu);
    GtkPopover *popover = gtk_menu_button_get_popover(button);
    g_object_ref(st->sidebar);
    if (compact) {
        gtk_box_remove(GTK_BOX(root), st->sidebar);
        gtk_popover_set_child(popover, st->sidebar);
    } else {
        gtk_menu_button_popdown(button);
        gtk_popover_set_child(popover, NULL);
        gtk_widget_set_size_request(st->sidebar, 240, -1);
        gtk_box_prepend(GTK_BOX(root), st->sidebar);
    }
    gtk_widget_set_visible(st->nav_menu, compact);
    g_object_unref(st->sidebar);
}

static void setup_layout(GtkWidget *win, gpointer data) {
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(win));
    g_signal_connect(surface, "layout", G_CALLBACK(settings_layout), data);
}

static void theme_changed(gpointer data) {
    State *st = data;
    gboolean was_light = g_str_equal(st->mode, "light");
    load_theme_prefs(st);
    apply_window_css(st);
    if (st->wall_pic && was_light != g_str_equal(st->mode, "light"))
        update_wall_preview(st);
}

static void on_activate(GtkApplication *app, gpointer user_data) {
    State *st = user_data;
    if (st->win) {
        gtk_window_present(GTK_WINDOW(st->win));
        return;
    }
    plume_style_install(app);
    plume_stylesheet("settings.css");
    g_autoptr(GtkCssProvider) swatches = gtk_css_provider_new();
    g_autoptr(GString) css = g_string_new(NULL);
    for (int i = 0; i < N_ACCENTS; i++)
        g_string_append_printf(css, "button.ps-swatch-%d { background: %s; }", i, ACCENT_PRESETS[i]);
    gtk_css_provider_load_from_string(swatches, css->str);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(), GTK_STYLE_PROVIDER(swatches),
        GTK_STYLE_PROVIDER_PRIORITY_USER + 4);
    st->layouts = g_ptr_array_new_with_free_func(g_free);
    st->addable_codes = g_ptr_array_new_with_free_func(g_free);
    load_theme_prefs(st);
    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "plume-app");
    gtk_widget_add_css_class(st->win, "plume-settings-win");
    gtk_window_set_title(GTK_WINDOW(st->win), "Настройки Plume");
    gtk_window_set_default_size(GTK_WINDOW(st->win), 960, 640);
    GtkWidget *header = plume_header_bar();
    gtk_window_set_titlebar(GTK_WINDOW(st->win), header);
    st->nav_menu = gtk_menu_button_new();
    gtk_menu_button_set_icon_name(GTK_MENU_BUTTON(st->nav_menu), "sidebar-show-symbolic");
    gtk_widget_set_tooltip_text(st->nav_menu, "Разделы настроек (Ctrl+F)");
    GtkWidget *menu = gtk_popover_new();
    gtk_widget_add_css_class(menu, "ps-nav-menu");
    gtk_menu_button_set_popover(GTK_MENU_BUTTON(st->nav_menu), menu);
    gtk_widget_set_visible(st->nav_menu, FALSE);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(header), st->nav_menu);
    g_signal_connect(st->win, "realize", G_CALLBACK(setup_layout), st);

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_window_set_child(GTK_WINDOW(st->win), root);
    GtkWidget *sidebar = st->sidebar = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_add_css_class(sidebar, "ps-sidebar");
    gtk_widget_set_size_request(sidebar, 240, -1);
    gtk_box_append(GTK_BOX(root), sidebar);

    st->search = gtk_search_entry_new();
    gtk_widget_add_css_class(st->search, "ps-nav-search");
    g_object_set(st->search, "placeholder-text", "Поиск настроек", NULL);
    gtk_widget_set_tooltip_text(st->search, "Поиск настроек (Ctrl+F)");
    gtk_box_append(GTK_BOX(sidebar), st->search);

    st->nav = gtk_list_box_new();
    gtk_widget_add_css_class(st->nav, "ps-nav");
    gtk_list_box_set_selection_mode(GTK_LIST_BOX(st->nav), GTK_SELECTION_SINGLE);
#if GTK_CHECK_VERSION(4, 18, 0)
    /* Arrows change sections. Tab should reach the selected page's controls. */
    gtk_list_box_set_tab_behavior(GTK_LIST_BOX(st->nav), GTK_LIST_TAB_ITEM);
#endif
    for (guint i = 0; i < G_N_ELEMENTS(pages); i++) add_nav_item(st->nav, &pages[i]);
    gtk_list_box_set_filter_func(GTK_LIST_BOX(st->nav), filter_nav, st, NULL);
    gtk_list_box_set_header_func(GTK_LIST_BOX(st->nav), nav_divider, st, NULL);
    GtkWidget *empty = gtk_label_new("Ничего не найдено");
    gtk_widget_add_css_class(empty, "ps-muted");
    gtk_widget_set_margin_top(empty, 16);
    gtk_list_box_set_placeholder(GTK_LIST_BOX(st->nav), empty);
    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_widget_set_vexpand(scroll, TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), st->nav);
    GtkAdjustment *nav_position = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(scroll));
    g_signal_connect_object(nav_position, "notify::page-size", G_CALLBACK(nav_resized), st->nav, 0);
    gtk_box_append(GTK_BOX(sidebar), scroll);

    st->stack = gtk_stack_new();
    gtk_stack_set_hhomogeneous(GTK_STACK(st->stack), FALSE);
    gtk_stack_set_vhomogeneous(GTK_STACK(st->stack), FALSE);
    gtk_stack_set_transition_type(GTK_STACK(st->stack), GTK_STACK_TRANSITION_TYPE_CROSSFADE);
    gtk_stack_set_transition_duration(GTK_STACK(st->stack), 120);
    gtk_widget_set_hexpand(st->stack, TRUE);
    gtk_widget_set_vexpand(st->stack, TRUE);
    gtk_box_append(GTK_BOX(root), st->stack);

    plume_watch(G_OBJECT(st->win), "theme.ini", theme_changed, st);
    g_signal_connect(st->nav, "row-selected", G_CALLBACK(on_nav_selected), st);
    g_signal_connect(st->nav, "row-activated", G_CALLBACK(nav_activated), st);
    g_signal_connect(st->search, "changed", G_CALLBACK(on_nav_search_changed), st);
    g_signal_connect(st->search, "activate", G_CALLBACK(on_nav_search_activate), st);
    g_signal_connect(st->win, "notify::is-active", G_CALLBACK(on_settings_active_changed), st);
    g_signal_connect(st->win, "close-request", G_CALLBACK(on_settings_close), st);
    GtkEventController *keys = gtk_event_controller_key_new();
    gtk_event_controller_set_propagation_phase(keys, GTK_PHASE_CAPTURE);
    g_signal_connect(keys, "key-pressed", G_CALLBACK(settings_key), st);
    gtk_widget_add_controller(st->win, keys);
    select_page(st, st->initial_page);
    gtk_window_present(GTK_WINDOW(st->win));
}

static int command_line(GApplication *app, GApplicationCommandLine *cmd, gpointer data) {
    State *st = data;
    GVariantDict *options = g_application_command_line_get_options_dict(cmd);
    const char *page = NULL;
    if (g_variant_dict_lookup(options, "page", "&s", &page)) {
        guint i = 0;
        while (i < G_N_ELEMENTS(pages) && !g_str_equal(pages[i].id, page)) i++;
        if (i == G_N_ELEMENTS(pages)) {
            g_application_command_line_printerr(cmd, "Нет раздела «%s»\n", page);
            return 2;
        }
        st->initial_page = i;
        if (st->win) select_page(st, i);
    }
    g_application_activate(app);
    return 0;
}

int main(int argc, char **argv) {
    State st = { 0 };
    g_autoptr(GtkApplication) app = gtk_application_new("org.ouvert.plume.settings",
        G_APPLICATION_HANDLES_COMMAND_LINE);
    g_application_add_main_option(G_APPLICATION(app), "page", 'p', G_OPTION_FLAG_NONE,
        G_OPTION_ARG_STRING, "Открыть раздел настроек", "РАЗДЕЛ");
    g_signal_connect(app, "command-line", G_CALLBACK(command_line), &st);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int status = g_application_run(G_APPLICATION(app), argc, argv);
    g_free(st.cur_wall);
    g_strfreev(st.words);
    if (st.layouts) g_ptr_array_unref(st.layouts);
    if (st.addable_codes) g_ptr_array_unref(st.addable_codes);
    return status;
}
