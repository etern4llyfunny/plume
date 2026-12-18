#include "plume-ui.h"
#include <math.h>
#include <errno.h>
#include <string.h>

char *plume_pref(const char *file, const char *key, const char *fallback) {
    g_autofree char *path = g_build_filename(g_get_user_config_dir(), "plume", file, NULL);
    g_autofree char *body = NULL;
    if (!g_file_get_contents(path, &body, NULL, NULL)) return g_strdup(fallback);

    g_auto(GStrv) lines = g_strsplit(body, "\n", -1);
    const char *value = fallback;
    for (guint i = 0; lines[i]; i++) {
        char *sep = strchr(lines[i], '=');
        if (!sep) continue;
        *sep++ = '\0';
        if (g_str_equal(g_strstrip(lines[i]), key))
            value = g_strstrip(sep);
    }
    return g_strdup(value);
}

/* Flat preference files may also contain keys owned by a different app. */
gboolean plume_set_pref(const char *file, const char *key, const char *value, GError **error) {
    g_autofree char *dir = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    if (g_mkdir_with_parents(dir, 0700) < 0) {
        g_set_error_literal(error, G_FILE_ERROR, g_file_error_from_errno(errno), g_strerror(errno));
        return FALSE;
    }
    g_autofree char *path = g_build_filename(dir, file, NULL);
    g_autofree char *old = NULL;
    g_autoptr(GError) failure = NULL;
    if (!g_file_get_contents(path, &old, NULL, &failure) &&
        !g_error_matches(failure, G_FILE_ERROR, G_FILE_ERROR_NOENT)) {
        g_propagate_error(error, g_steal_pointer(&failure));
        return FALSE;
    }
    g_autoptr(GString) body = g_string_new(NULL);
    g_auto(GStrv) lines = g_strsplit(old ? old : "", "\n", -1);
    for (guint i = 0; lines[i]; i++) {
        char *sep = strchr(lines[i], '=');
        if (sep) {
            g_autofree char *name = g_strndup(lines[i], sep - lines[i]);
            if (g_str_equal(g_strstrip(name), key)) continue;
        }
        if (*lines[i] || lines[i + 1]) g_string_append_printf(body, "%s\n", lines[i]);
    }
    g_string_append_printf(body, "%s=%s\n", key, value);
    return g_file_set_contents_full(path, body->str, body->len,
        G_FILE_SET_CONTENTS_CONSISTENT, 0600, error);
}

typedef struct {
    GWeakRef owner;
    GSubprocess *process;
    guint timeout;
    PlumeResult complete;
    gpointer data;
} Query;

static gboolean query_timeout(gpointer data) {
    Query *query = data;
    query->timeout = 0;
    g_subprocess_force_exit(query->process);
    return G_SOURCE_REMOVE;
}

static void query_done(GObject *object, GAsyncResult *result, gpointer data) {
    Query *query = data;
    g_autofree char *output = NULL;
    gboolean ok = g_subprocess_communicate_utf8_finish(G_SUBPROCESS(object), result,
        &output, NULL, NULL) && g_subprocess_get_successful(query->process);
    if (query->timeout) g_source_remove(query->timeout);
    g_autoptr(GObject) owner = g_weak_ref_get(&query->owner);
    if (owner && gtk_widget_get_root(GTK_WIDGET(owner)))
        query->complete(ok && output ? g_strstrip(output) : NULL, query->data);
    g_weak_ref_clear(&query->owner);
    g_object_unref(query->process);
    g_free(query);
}

/* For short, local status queries. Deliver NULL on failure or timeout. */
void plume_query(GtkWidget *owner, const char *const argv[], PlumeResult complete, gpointer data) {
    g_autoptr(GSubprocessLauncher) launcher = g_subprocess_launcher_new(
        G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_SILENCE);
    if (!g_str_has_prefix(argv[0], "plume-"))
        g_subprocess_launcher_setenv(launcher, "LC_ALL", "C", TRUE);
    GSubprocess *process = g_subprocess_launcher_spawnv(launcher, argv, NULL);
    if (!process) {
        complete(NULL, data);
        return;
    }
    Query *query = g_new0(Query, 1);
    g_weak_ref_init(&query->owner, owner);
    query->process = process;
    query->complete = complete;
    query->data = data;
    query->timeout = g_timeout_add_seconds(5, query_timeout, query);
    g_subprocess_communicate_utf8_async(process, NULL, NULL, query_done, query);
}

gboolean plume_valid_color(const char *hex) {
    if (!hex || strlen(hex) != 7 || *hex != '#') return FALSE;
    for (int i = 1; i < 7; i++)
        if (!g_ascii_isxdigit(hex[i])) return FALSE;
    return TRUE;
}

PlumeTheme plume_theme(void) {
    g_autofree char *mode = plume_pref("theme.ini", "mode", "dark");
    g_autofree char *accent = plume_pref("theme.ini", "accent", NULL);
    PlumeTheme theme = { g_str_equal(mode, "light"), "#2f7fe6" };
    if (plume_valid_color(accent))
        g_strlcpy(theme.accent, accent, sizeof theme.accent);
    return theme;
}

char *plume_root(void) {
    const char *root = g_getenv("PLUME_ROOT");
    if (root && *root) return g_strdup(root);
    g_autofree char *exe = g_file_read_link("/proc/self/exe", NULL);
    if (exe) {
        g_autofree char *dir = g_path_get_dirname(exe);
        g_autofree char *css = g_build_filename(dir, "config/gtk/shell.css", NULL);
        if (g_file_test(css, G_FILE_TEST_IS_REGULAR)) return g_steal_pointer(&dir);
        g_autofree char *installed = g_canonicalize_filename("../share/plume", dir);
        if (g_file_test(installed, G_FILE_TEST_IS_DIR)) return g_steal_pointer(&installed);
    }
    return g_strdup("/usr/share/plume");
}

/* Only names shipped in fonts.list may reach CSS, Mako or Wayfire. */
char **plume_ui_fonts(void) {
    g_autofree char *root = plume_root();
    g_autofree char *path = g_build_filename(root, "config/gtk/fonts.list", NULL);
    g_autofree char *names = NULL;
    g_file_get_contents(path, &names, NULL, NULL);
    g_auto(GStrv) lines = g_strsplit(names ? names : "Adwaita Sans", "\n", -1);
    PangoFontMap *map = pango_cairo_font_map_get_default();
    g_autoptr(GStrvBuilder) fonts = g_strv_builder_new();
    for (guint i = 0; lines[i]; i++) {
        const char *name = g_strstrip(lines[i]);
        if (*name && pango_font_map_get_family(map, name))
            g_strv_builder_add(fonts, name);
    }
    return g_strv_builder_end(fonts);
}

char *plume_ui_font(void) {
    g_autofree char *family = plume_pref("typography.ini", "family", NULL);
    g_auto(GStrv) fonts = plume_ui_fonts();
    if (family && g_strv_contains((const char *const *)fonts, family))
        return g_steal_pointer(&family);
    return g_strdup(fonts[0] ? fonts[0] : "Sans");
}

char *plume_default_wallpaper(gboolean light) {
    g_autofree char *root = plume_root();
    return g_build_filename(root, "assets", light ? "flight-light.png" : "flight-dark.png", NULL);
}

gboolean plume_set_wallpaper(const char *path, GError **error) {
    if (path && (!g_path_is_absolute(path) || strchr(path, '\n') ||
        !g_file_test(path, G_FILE_TEST_IS_REGULAR) || !gdk_pixbuf_get_file_info(path, NULL, NULL))) {
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_INVALID_DATA,
            "Не удалось прочитать изображение для фона");
        return FALSE;
    }
    g_autofree char *dir = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    if (g_mkdir_with_parents(dir, 0700) < 0) {
        g_set_error_literal(error, G_FILE_ERROR, g_file_error_from_errno(errno), g_strerror(errno));
        return FALSE;
    }
    g_autofree char *file = g_build_filename(dir, "wallpaper", NULL);
    return g_file_set_contents_full(file, path ? path : "", -1,
        G_FILE_SET_CONTENTS_CONSISTENT, 0600, error);
}

GdkPixbuf *plume_load_image(const char *path, GError **error) {
    g_autoptr(GdkPixbuf) raw = gdk_pixbuf_new_from_file(path, error);
    if (!raw) return NULL;
    GdkPixbuf *image = gdk_pixbuf_apply_embedded_orientation(raw);
    if (!image) g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_FAILED,
        "Не удалось повернуть изображение");
    return image;
}

GdkTexture *plume_texture_from_pixbuf(GdkPixbuf *pixbuf) {
    if (!pixbuf) return NULL;
    /* The final row need not include the rowstride padding. */
    g_autoptr(GBytes) bytes = gdk_pixbuf_read_pixel_bytes(pixbuf);
    return gdk_memory_texture_new(gdk_pixbuf_get_width(pixbuf), gdk_pixbuf_get_height(pixbuf),
        gdk_pixbuf_get_has_alpha(pixbuf) ? GDK_MEMORY_R8G8B8A8 : GDK_MEMORY_R8G8B8,
        bytes, gdk_pixbuf_get_rowstride(pixbuf));
}

static double linear(double c) {
    return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
}

static double luminance(GdkRGBA c) {
    return 0.2126 * linear(c.red) + 0.7152 * linear(c.green) + 0.0722 * linear(c.blue);
}

/* Keep the original swatch. Adjust the fill of small controls just enough
 * for the label and the surrounding surface to remain distinguishable. */
static char *control_color(GdkRGBA color, gboolean light, gboolean *bright) {
    double y = luminance(color);
    *bright = y >= 0.28;
    double low = light ? 0 : 0.17;
    double high = *bright ? (light ? 0.27 : 1) : 0.18;
    if (y < low || y > high) {
        double target = y < low ? low : high;
        double end = y < low ? 1 : 0;
        GdkRGBA start = color;
        for (int i = 1; i <= 100; i++) {
            double t = i / 100.0;
            color.red = start.red + (end - start.red) * t;
            color.green = start.green + (end - start.green) * t;
            color.blue = start.blue + (end - start.blue) * t;
            if (end ? luminance(color) >= target : luminance(color) <= target) break;
        }
    }
    return gdk_rgba_to_string(&color);
}

PlumeEdge plume_panel_edge(void) {
    g_autofree char *pos = plume_pref("panel.ini", "position", "top");
    if (g_str_equal(pos, "bottom")) return PLUME_BOTTOM;
    if (g_str_equal(pos, "left")) return PLUME_LEFT;
    if (g_str_equal(pos, "right")) return PLUME_RIGHT;
    return PLUME_TOP;
}

typedef struct {
    GFileMonitor *monitor;
    char *name;
    guint timer;
    PlumeChanged changed;
    gpointer data;
} Watch;

GPtrArray *plume_read_pins(void) {
    GPtrArray *ids = g_ptr_array_new_with_free_func(g_free);
    g_autofree char *path = g_build_filename(g_get_user_config_dir(), "plume", "pinned", NULL);
    g_autofree char *content = NULL;
    if (g_file_get_contents(path, &content, NULL, NULL)) {
        g_auto(GStrv) lines = g_strsplit(content, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            char *id = g_strstrip(lines[i]);
            if (*id && !strchr(id, '/') && g_str_has_suffix(id, ".desktop") &&
                !g_ptr_array_find_with_equal_func(ids, id, g_str_equal, NULL))
                g_ptr_array_add(ids, g_strdup(id));
        }
    }
    return ids;
}

gboolean plume_toggle_pin(const char *desktop_id, GError **error) {
    g_autoptr(GPtrArray) ids = plume_read_pins();
    guint index;
    if (g_ptr_array_find_with_equal_func(ids, desktop_id, g_str_equal, &index))
        g_ptr_array_remove_index(ids, index);
    else
        g_ptr_array_add(ids, g_strdup(desktop_id));

    g_autoptr(GString) text = g_string_new(NULL);
    for (guint i = 0; i < ids->len; i++)
        g_string_append_printf(text, "%s\n", (char *)ids->pdata[i]);
    g_autofree char *path = g_build_filename(g_get_user_config_dir(), "plume", "pinned", NULL);
    return g_file_set_contents_full(path, text->str, text->len, G_FILE_SET_CONTENTS_CONSISTENT,
        0600, error);
}

static void free_watch(gpointer data) {
    Watch *watch = data;
    if (watch->timer) g_source_remove(watch->timer);
    g_clear_object(&watch->monitor);
    g_free(watch->name);
    g_free(watch);
}

static gboolean notify_change(gpointer data) {
    Watch *watch = data;
    watch->timer = 0;
    watch->changed(watch->data);
    return G_SOURCE_REMOVE;
}

static void config_changed(GFileMonitor *monitor, GFile *file, GFile *other,
    GFileMonitorEvent event, gpointer data) {
    (void)monitor; (void)event;
    Watch *watch = data;
    g_autofree char *a = file ? g_file_get_basename(file) : NULL;
    g_autofree char *b = other ? g_file_get_basename(other) : NULL;
    if (g_strcmp0(a, watch->name) && g_strcmp0(b, watch->name)) return;
    if (watch->timer) g_source_remove(watch->timer);
    watch->timer = g_timeout_add(60, notify_change, watch);
}

void plume_watch(GObject *owner, const char *file, PlumeChanged callback, gpointer data) {
    g_autofree char *dir = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    if (g_mkdir_with_parents(dir, 0700) != 0) return;
    g_autoptr(GFile) folder = g_file_new_for_path(dir);
    Watch *watch = g_new0(Watch, 1);
    watch->name = g_strdup(file);
    watch->changed = callback;
    watch->data = data;
    watch->monitor = g_file_monitor_directory(folder, G_FILE_MONITOR_WATCH_MOVES, NULL, NULL);
    if (watch->monitor)
        g_signal_connect(watch->monitor, "changed", G_CALLBACK(config_changed), watch);
    g_autofree char *key = g_strdup_printf("plume-watch-%s", file);
    g_object_set_data_full(owner, key, watch, free_watch);
}

static void refresh_palette(gpointer data) {
    GtkCssProvider *provider = data;
    PlumeTheme t = plume_theme();
    g_autofree char *root = plume_root();
    g_autofree char *path = g_build_filename(root, "config/gtk",
        t.light ? "light.css" : "dark.css", NULL);
    g_autofree char *base = NULL;
    g_autoptr(GError) error = NULL;
    if (!g_file_get_contents(path, &base, NULL, &error)) {
        g_warning("%s", error->message);
        return;
    }
    GdkRGBA swatch;
    gdk_rgba_parse(&swatch, t.accent);
    gboolean bright;
    g_autofree char *fill = control_color(swatch, t.light, &bright);
    g_autofree char *palette = g_strdup_printf(
        "%s\n"
        "@define-color plume_swatch %s;\n"
        "@define-color plume_on_swatch %s;\n"
        "@define-color plume_accent %s;\n"
        "@define-color plume_on_accent %s;\n"
        "@define-color plume_accent_hover mix(@plume_accent, %s, 0.08);\n"
        "@define-color plume_highlight mix(@plume_accent, @plume_fg, %s);\n"
        "@define-color plume_selection mix(@plume_base, @plume_highlight, %s);\n"
        "@define-color plume_secondary mix(@plume_fg, @plume_muted, 0.55);\n"
        "@define-color plume_line alpha(@plume_fg, 0.085);\n"
        "@define-color plume_control alpha(@plume_fg, 0.075);\n",
        base, t.accent, luminance(swatch) > 0.179 ? "black" : "white",
        fill, bright ? "#070b12" : "#ffffff", bright ? "white" : "black",
        bright == t.light ? "0.36" : "0.24",
        t.light ? "0.12" : "0.18");
    gtk_css_provider_load_from_string(provider, palette);
}

static void refresh_accessibility(gpointer data) {
    GtkCssProvider *provider = data;
    g_autofree char *family = plume_ui_font();
    g_autofree char *large = plume_pref("accessibility.ini", "large_text", "false");
    /* Logical pixels already follow the output scale. Applying the GSettings
     * text factor a second time here would turn 125% into 156%. */
    g_autofree char *css = g_strdup_printf(
        "window, tooltip { font-family: \"%s\", sans-serif; font-size: %spx; }",
        family, g_str_equal(large, "true") ? "17.5" : "14");
    gtk_css_provider_load_from_string(provider, css);
    g_autofree char *motion = plume_pref("accessibility.ini", "reduce_motion", "false");
    g_autofree char *size = plume_pref("accessibility.ini", "cursor_size", "24");
    guint64 cursor;
    if (!g_ascii_string_to_unsigned(size, 10, 16, 64, &cursor, NULL)) cursor = 24;
    GtkSettings *settings = gtk_settings_get_default();
    if (settings) g_object_set(settings, "gtk-enable-animations", !g_str_equal(motion, "true"),
        "gtk-cursor-theme-size", (int)cursor, NULL);
}

void plume_style_install(GtkApplication *app) {
    if (g_object_get_data(G_OBJECT(app), "plume-colors")) return;
    GdkDisplay *display = gdk_display_get_default();
    GtkCssProvider *colors = gtk_css_provider_new();
    refresh_palette(colors);
    gtk_style_context_add_provider_for_display(display, GTK_STYLE_PROVIDER(colors),
        GTK_STYLE_PROVIDER_PRIORITY_USER + 2);
    g_object_set_data_full(G_OBJECT(app), "plume-colors", colors, g_object_unref);
    plume_watch(G_OBJECT(app), "theme.ini", refresh_palette, colors);
    GtkCssProvider *type = gtk_css_provider_new();
    refresh_accessibility(type);
    gtk_style_context_add_provider_for_display(display, GTK_STYLE_PROVIDER(type),
        GTK_STYLE_PROVIDER_PRIORITY_USER + 2);
    g_object_set_data_full(G_OBJECT(app), "plume-type", type, g_object_unref);
    plume_watch(G_OBJECT(app), "accessibility.ini", refresh_accessibility, type);
    plume_watch(G_OBJECT(app), "typography.ini", refresh_accessibility, type);
    plume_stylesheet("shell.css");
}

void plume_stylesheet(const char *name) {
    g_autofree char *root = plume_root();
    g_autofree char *path = g_build_filename(root, "config", "gtk", name, NULL);
    g_autoptr(GtkCssProvider) css = gtk_css_provider_new();
    gtk_css_provider_load_from_path(css, path);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(), GTK_STYLE_PROVIDER(css),
        GTK_STYLE_PROVIDER_PRIORITY_USER + 3);
}

GtkWidget *plume_app_window(GtkApplication *app) {
    plume_style_install(app);
    if (!g_object_get_data(G_OBJECT(app), "plume-app-styles")) {
        plume_stylesheet("applications.css");
        g_object_set_data(G_OBJECT(app), "plume-app-styles", GINT_TO_POINTER(1));
    }
    GtkWidget *win = gtk_application_window_new(app);
    gtk_widget_add_css_class(win, "plume-app");
    return win;
}

GtkWidget *plume_header_bar(void) {
    GtkWidget *header = gtk_header_bar_new();
    gtk_header_bar_set_decoration_layout(GTK_HEADER_BAR(header), ":minimize,maximize,close");
    return header;
}

GtkWidget *plume_dialog_window(GtkWidget *parent, const char *title, int width, int height) {
    GtkWidget *window = gtk_window_new();
    gtk_widget_add_css_class(window, "plume-app");
    gtk_window_set_transient_for(GTK_WINDOW(window), GTK_WINDOW(parent));
    gtk_window_set_destroy_with_parent(GTK_WINDOW(window), TRUE);
    gtk_window_set_modal(GTK_WINDOW(window), TRUE);
    gtk_window_set_title(GTK_WINDOW(window), title);
    gtk_window_set_default_size(GTK_WINDOW(window), width, height);
    GtkWidget *header = gtk_header_bar_new();
    gtk_header_bar_set_decoration_layout(GTK_HEADER_BAR(header), ":close");
    gtk_window_set_titlebar(GTK_WINDOW(window), header);
    return window;
}

GtkWidget *plume_label(const char *text, const char *style) {
    GtkWidget *label = gtk_label_new(text);
    gtk_label_set_xalign(GTK_LABEL(label), 0);
    if (style) gtk_widget_add_css_class(label, style);
    return label;
}

GtkWidget *plume_icon_button(const char *icon, const char *label) {
    GtkWidget *button = gtk_button_new_from_icon_name(icon);
    gtk_widget_add_css_class(button, "plume-icon");
    gtk_widget_set_tooltip_text(button, label);
    gtk_accessible_update_property(GTK_ACCESSIBLE(button),
        GTK_ACCESSIBLE_PROPERTY_LABEL, label, -1);
    return button;
}

GtkWidget *plume_action(const char *icon, const char *title, const char *hint) {
    GtkWidget *button = gtk_button_new();
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    gtk_widget_add_css_class(button, "plume-action");
    gtk_box_append(GTK_BOX(box), gtk_image_new_from_icon_name(icon));
    GtkWidget *label = plume_label(title, NULL);
    gtk_widget_set_hexpand(label, TRUE);
    gtk_box_append(GTK_BOX(box), label);
    if (hint) gtk_box_append(GTK_BOX(box), plume_label(hint, "plume-muted"));
    gtk_button_set_child(GTK_BUTTON(button), box);
    return button;
}

gboolean plume_start(const char *program, const char *arg) {
    g_autoptr(GError) error = NULL;
    g_autoptr(GSubprocess) process = g_subprocess_new(G_SUBPROCESS_FLAGS_NONE,
        &error, program, arg, NULL);
    if (!process) g_warning("Не удалось запустить %s: %s", program, error->message);
    return process != NULL;
}
