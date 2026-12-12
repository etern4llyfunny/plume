#include <gtk/gtk.h>
#include <gio/gio.h>
#include <string.h>

typedef struct {
    GtkApplication *app;
    GtkWidget *win;
    GtkWidget *title_lbl;
    GtkWidget *info_lbl;
    GtkWidget *pic;
    GtkWidget *scroll;
    GtkCssProvider *css;
    GFileMonitor *theme_mon;
    GPtrArray *folder_files;
    int cur_index;
    GdkPixbuf *cur_pb;
    double zoom;
    gboolean fit_mode;
} ImageApp;

static GdkTexture *texture_from_pixbuf(GdkPixbuf *pb) {
    if (!pb) return NULL;
    gboolean has_alpha = gdk_pixbuf_get_has_alpha(pb);
    GBytes *bytes = g_bytes_new(gdk_pixbuf_get_pixels(pb),
        (gsize)gdk_pixbuf_get_height(pb) * gdk_pixbuf_get_rowstride(pb));
    GdkTexture *tex = gdk_memory_texture_new(
        gdk_pixbuf_get_width(pb),
        gdk_pixbuf_get_height(pb),
        has_alpha ? GDK_MEMORY_R8G8B8A8 : GDK_MEMORY_R8G8B8,
        bytes,
        (gsize)gdk_pixbuf_get_rowstride(pb));
    g_bytes_unref(bytes);
    return tex;
}

static void apply_theme(ImageApp *st) {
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

    const char *bg = light ? "#f3f5f9" : "#171a21";
    const char *bg_alt = light ? "#e8ecf3" : "#13161c";
    const char *bg_hov = light ? "#dce2ec" : "#1c212b";
    const char *border = light ? "#cdd5e2" : "#252b37";
    const char *fg = light ? "#171c26" : "#edf0f5";
    const char *muted = light ? "#667185" : "#8b96a8";

    char *css = g_strdup_printf(
        "window.pi-win, window.background.pi-win { background: %s; color: %s;"
        " font-family: 'Onest', 'Sora', sans-serif; font-size: 13px; }"
        "window.pi-win headerbar { background: %s; color: %s; border-bottom: 1px solid %s;"
        " box-shadow: none; min-height: 34px; padding: 0 6px; border-radius: 0; }"
        "button.pi-btn { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 6px; padding: 4px 9px; background-image: none; box-shadow: none; }"
        "button.pi-btn:hover { border-color: %s; background: %s; }"
        "button.pi-wbtn { min-width: 32px; min-height: 26px; padding: 0; margin: 4px 1px;"
        " background: transparent; border: 1px solid transparent; border-radius: 5px;"
        " box-shadow: none; color: inherit; }"
        "button.pi-wbtn:hover { background: %s; border-color: %s; }"
        "button.pi-wbtn.pi-close:hover { background: #e04f3e; border-color: #e04f3e; color: #fff; }"
        "label.pi-muted { color: %s; font-size: 12px; }"
        "box.pi-status { background: %s; border-top: 1px solid %s; padding: 6px 12px; }",
        bg, fg, bg_alt, fg, border,
        bg_hov, fg, border, accent, bg_hov,
        bg_hov, border,
        muted, bg_alt, border);
    gtk_css_provider_load_from_string(st->css, css);
    g_free(css);
}

static void on_theme_changed(GFileMonitor *m, GFile *f, GFile *o,
    GFileMonitorEvent ev, gpointer data) {
    (void)m; (void)f; (void)o; (void)ev;
    apply_theme(data);
}

static void render_picture(ImageApp *st) {
    if (!st->cur_pb) return;
    int w = gdk_pixbuf_get_width(st->cur_pb);
    int h = gdk_pixbuf_get_height(st->cur_pb);
    GdkTexture *tex = texture_from_pixbuf(st->cur_pb);
    if (!tex) return;
    gtk_picture_set_paintable(GTK_PICTURE(st->pic), GDK_PAINTABLE(tex));
    g_object_unref(tex);

    if (st->fit_mode) {
        gtk_picture_set_can_shrink(GTK_PICTURE(st->pic), TRUE);
        gtk_picture_set_content_fit(GTK_PICTURE(st->pic), GTK_CONTENT_FIT_CONTAIN);
        gtk_widget_set_size_request(st->pic, -1, -1);
    } else {
        gtk_picture_set_can_shrink(GTK_PICTURE(st->pic), FALSE);
        gtk_picture_set_content_fit(GTK_PICTURE(st->pic), GTK_CONTENT_FIT_FILL);
        gtk_widget_set_size_request(st->pic,
            (int)(w * st->zoom), (int)(h * st->zoom));
    }
    char *info = g_strdup_printf("%d × %d пкс · %s", w, h,
        st->fit_mode ? "По окну" : g_strdup_printf("%.0f%%", st->zoom * 100.0));
    gtk_label_set_text(GTK_LABEL(st->info_lbl), info);
    g_free(info);
}

static gboolean is_image_name(const char *name) {
    if (!name) return FALSE;
    const char *exts[] = { ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".svg", NULL };
    char *low = g_ascii_strdown(name, -1);
    gboolean ok = FALSE;
    for (int i = 0; exts[i]; i++) {
        if (g_str_has_suffix(low, exts[i])) { ok = TRUE; break; }
    }
    g_free(low);
    return ok;
}

static void scan_sibling_images(ImageApp *st, const char *path) {
    g_ptr_array_set_size(st->folder_files, 0);
    st->cur_index = -1;
    char *dir_path = g_path_get_dirname(path);
    GDir *d = g_dir_open(dir_path, 0, NULL);
    if (d) {
        const char *name;
        while ((name = g_dir_read_name(d)) != NULL) {
            if (!is_image_name(name)) continue;
            g_ptr_array_add(st->folder_files, g_build_filename(dir_path, name, NULL));
        }
        g_dir_close(d);
    }
    g_free(dir_path);
    for (guint i = 0; i < st->folder_files->len; i++) {
        if (g_strcmp0(g_ptr_array_index(st->folder_files, i), path) == 0) {
            st->cur_index = (int)i;
            break;
        }
    }
}

static void load_image_path(ImageApp *st, const char *path, gboolean rescan) {
    if (!path || !*path) return;
    GError *err = NULL;
    GdkPixbuf *pb = gdk_pixbuf_new_from_file(path, &err);
    if (!pb) {
        gtk_label_set_text(GTK_LABEL(st->info_lbl),
            err ? err->message : "Не удалось открыть изображение");
        g_clear_error(&err);
        return;
    }
    g_clear_object(&st->cur_pb);
    st->cur_pb = pb;
    st->fit_mode = TRUE;
    st->zoom = 1.0;

    char *base = g_path_get_basename(path);
    gtk_label_set_text(GTK_LABEL(st->title_lbl), base);
    gtk_window_set_title(GTK_WINDOW(st->win), base);
    g_free(base);

    if (rescan) scan_sibling_images(st, path);
    render_picture(st);
}

static void step_image(ImageApp *st, int delta) {
    if (!st->folder_files || st->folder_files->len == 0 || st->cur_index < 0) return;
    int n = (int)st->folder_files->len;
    st->cur_index = (st->cur_index + delta + n) % n;
    load_image_path(st, g_ptr_array_index(st->folder_files, st->cur_index), FALSE);
}

static void on_prev(GtkButton *b, gpointer d) { (void)b; step_image(d, -1); }
static void on_next(GtkButton *b, gpointer d) { (void)b; step_image(d, 1); }

static void on_zoom_in(GtkButton *b, gpointer d) {
    (void)b;
    ImageApp *st = d;
    st->fit_mode = FALSE;
    st->zoom = CLAMP(st->zoom * 1.25, 0.1, 8.0);
    render_picture(st);
}

static void on_zoom_out(GtkButton *b, gpointer d) {
    (void)b;
    ImageApp *st = d;
    st->fit_mode = FALSE;
    st->zoom = CLAMP(st->zoom / 1.25, 0.1, 8.0);
    render_picture(st);
}

static void on_zoom_fit(GtkButton *b, gpointer d) {
    (void)b;
    ImageApp *st = d;
    st->fit_mode = !st->fit_mode;
    st->zoom = 1.0;
    render_picture(st);
}

static void on_rotate(GtkButton *b, gpointer d) {
    (void)b;
    ImageApp *st = d;
    if (!st->cur_pb) return;
    GdkPixbuf *rot = gdk_pixbuf_rotate_simple(st->cur_pb, GDK_PIXBUF_ROTATE_CLOCKWISE);
    if (rot) {
        g_object_unref(st->cur_pb);
        st->cur_pb = rot;
        render_picture(st);
    }
}

static void on_open_done(GObject *src, GAsyncResult *res, gpointer d) {
    ImageApp *st = d;
    GFile *f = gtk_file_dialog_open_finish(GTK_FILE_DIALOG(src), res, NULL);
    if (f) {
        char *p = g_file_get_path(f);
        if (p) { load_image_path(st, p, TRUE); g_free(p); }
        g_object_unref(f);
    }
}

static void on_open_clicked(GtkButton *b, gpointer d) {
    (void)b;
    ImageApp *st = d;
    GtkFileDialog *dlg = gtk_file_dialog_new();
    gtk_file_dialog_set_title(dlg, "Открыть изображение");
    gtk_file_dialog_open(dlg, GTK_WINDOW(st->win), NULL, on_open_done, st);
    g_object_unref(dlg);
}

static gboolean on_key(GtkEventControllerKey *c, guint keyval, guint kc,
    GdkModifierType mod, gpointer d) {
    (void)c; (void)kc; (void)mod;
    ImageApp *st = d;
    if (keyval == GDK_KEY_Left) { step_image(st, -1); return TRUE; }
    if (keyval == GDK_KEY_Right) { step_image(st, 1); return TRUE; }
    if (keyval == GDK_KEY_plus || keyval == GDK_KEY_equal) { on_zoom_in(NULL, st); return TRUE; }
    if (keyval == GDK_KEY_minus) { on_zoom_out(NULL, st); return TRUE; }
    if (keyval == GDK_KEY_0 || keyval == GDK_KEY_f) { on_zoom_fit(NULL, st); return TRUE; }
    if (keyval == GDK_KEY_r) { on_rotate(NULL, st); return TRUE; }
    return FALSE;
}

static void on_win_min(GtkButton *b, gpointer w) { (void)b; gtk_window_minimize(GTK_WINDOW(w)); }
static void on_win_max(GtkButton *b, gpointer w) {
    (void)b;
    if (gtk_window_is_maximized(GTK_WINDOW(w))) gtk_window_unmaximize(GTK_WINDOW(w));
    else gtk_window_maximize(GTK_WINDOW(w));
}
static void on_win_close(GtkButton *b, gpointer w) { (void)b; gtk_window_close(GTK_WINDOW(w)); }

static void ensure_window(GtkApplication *app, ImageApp *st) {
    if (st->win) return;
    st->app = app;
    st->folder_files = g_ptr_array_new_with_free_func(g_free);
    st->cur_index = -1;
    st->zoom = 1.0;
    st->fit_mode = TRUE;

    st->css = gtk_css_provider_new();
    apply_theme(st);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(),
        GTK_STYLE_PROVIDER(st->css), GTK_STYLE_PROVIDER_PRIORITY_USER);

    char *cfg = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    GFile *gf = g_file_new_for_path(cfg);
    st->theme_mon = g_file_monitor_directory(gf, G_FILE_MONITOR_NONE, NULL, NULL);
    if (st->theme_mon) g_signal_connect(st->theme_mon, "changed", G_CALLBACK(on_theme_changed), st);
    g_object_unref(gf);
    g_free(cfg);

    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "pi-win");
    gtk_window_set_title(GTK_WINDOW(st->win), "Просмотр изображений — Plume");
    gtk_window_set_default_size(GTK_WINDOW(st->win), 920, 620);

    GtkWidget *hb = gtk_header_bar_new();
    gtk_header_bar_set_show_title_buttons(GTK_HEADER_BAR(hb), FALSE);
    st->title_lbl = gtk_label_new("Изображения Plume");
    gtk_label_set_ellipsize(GTK_LABEL(st->title_lbl), PANGO_ELLIPSIZE_MIDDLE);
    gtk_header_bar_set_title_widget(GTK_HEADER_BAR(hb), st->title_lbl);

    GtkWidget *b_open = gtk_button_new_with_label("Открыть…");
    GtkWidget *b_prev = gtk_button_new_from_icon_name("go-previous-symbolic");
    GtkWidget *b_next = gtk_button_new_from_icon_name("go-next-symbolic");
    GtkWidget *b_zout = gtk_button_new_from_icon_name("zoom-out-symbolic");
    GtkWidget *b_zfit = gtk_button_new_from_icon_name("zoom-fit-best-symbolic");
    GtkWidget *b_zin  = gtk_button_new_from_icon_name("zoom-in-symbolic");
    GtkWidget *b_rot  = gtk_button_new_from_icon_name("object-rotate-right-symbolic");
    GtkWidget *btns[] = { b_open, b_prev, b_next, b_zout, b_zfit, b_zin, b_rot };
    for (guint i = 0; i < G_N_ELEMENTS(btns); i++) {
        gtk_widget_add_css_class(btns[i], "pi-btn");
        gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), btns[i]);
    }
    g_signal_connect(b_open, "clicked", G_CALLBACK(on_open_clicked), st);
    g_signal_connect(b_prev, "clicked", G_CALLBACK(on_prev), st);
    g_signal_connect(b_next, "clicked", G_CALLBACK(on_next), st);
    g_signal_connect(b_zout, "clicked", G_CALLBACK(on_zoom_out), st);
    g_signal_connect(b_zfit, "clicked", G_CALLBACK(on_zoom_fit), st);
    g_signal_connect(b_zin,  "clicked", G_CALLBACK(on_zoom_in), st);
    g_signal_connect(b_rot,  "clicked", G_CALLBACK(on_rotate), st);

    GtkWidget *w_close = gtk_button_new_from_icon_name("window-close-symbolic");
    GtkWidget *w_max   = gtk_button_new_from_icon_name("window-maximize-symbolic");
    GtkWidget *w_min   = gtk_button_new_from_icon_name("window-minimize-symbolic");
    gtk_widget_add_css_class(w_close, "pi-wbtn");
    gtk_widget_add_css_class(w_close, "pi-close");
    gtk_widget_add_css_class(w_max, "pi-wbtn");
    gtk_widget_add_css_class(w_min, "pi-wbtn");
    g_signal_connect(w_close, "clicked", G_CALLBACK(on_win_close), st->win);
    g_signal_connect(w_max,   "clicked", G_CALLBACK(on_win_max),   st->win);
    g_signal_connect(w_min,   "clicked", G_CALLBACK(on_win_min),   st->win);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_close);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_max);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_min);
    gtk_window_set_titlebar(GTK_WINDOW(st->win), hb);

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    st->scroll = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(st->scroll, TRUE);
    gtk_widget_set_hexpand(st->scroll, TRUE);
    st->pic = gtk_picture_new();
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(st->scroll), st->pic);

    GtkWidget *bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    gtk_widget_add_css_class(bar, "pi-status");
    st->info_lbl = gtk_label_new("Открой изображение или выбери файл в Файлах Plume");
    gtk_widget_add_css_class(st->info_lbl, "pi-muted");
    gtk_label_set_xalign(GTK_LABEL(st->info_lbl), 0.0f);
    gtk_box_append(GTK_BOX(bar), st->info_lbl);

    gtk_box_append(GTK_BOX(root), st->scroll);
    gtk_box_append(GTK_BOX(root), bar);
    gtk_window_set_child(GTK_WINDOW(st->win), root);

    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(on_key), st);
    gtk_widget_add_controller(st->win, keys);
}

static void on_activate(GtkApplication *app, gpointer d) {
    ImageApp *st = d;
    ensure_window(app, st);
    gtk_window_present(GTK_WINDOW(st->win));
}

static void on_open(GtkApplication *app, GFile **files, int n_files,
    const char *hint, gpointer d) {
    (void)hint;
    ImageApp *st = d;
    ensure_window(app, st);
    if (n_files > 0) {
        char *p = g_file_get_path(files[0]);
        if (p) { load_image_path(st, p, TRUE); g_free(p); }
    }
    gtk_window_present(GTK_WINDOW(st->win));
}

int main(int argc, char **argv) {
    ImageApp st = {0};
    GtkApplication *app = gtk_application_new("org.ouvert.plume.image",
        G_APPLICATION_HANDLES_OPEN);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    g_signal_connect(app, "open", G_CALLBACK(on_open), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    g_clear_object(&st.cur_pb);
    if (st.folder_files) g_ptr_array_unref(st.folder_files);
    if (st.theme_mon) g_object_unref(st.theme_mon);
    if (st.css) g_object_unref(st.css);
    g_object_unref(app);
    return res;
}
