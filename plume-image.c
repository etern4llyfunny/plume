#include "plume-ui.h"
#include <gio/gio.h>
#include <string.h>

/* The viewport supplies the available space. Only manual zoom requests
 * a larger scrollable area. The texture is shared by all zoom levels. */
typedef struct {
    GtkWidget parent_instance;
    GdkTexture *texture;
    double zoom;
} ImageCanvas;

typedef GtkWidgetClass ImageCanvasClass;
G_DEFINE_TYPE(ImageCanvas, image_canvas, GTK_TYPE_WIDGET)

static void image_canvas_snapshot(GtkWidget *widget, GtkSnapshot *snapshot) {
    ImageCanvas *canvas = (ImageCanvas *)widget;
    if (!canvas->texture) return;
    int width = gtk_widget_get_width(widget);
    int height = gtk_widget_get_height(widget);
    double w = gdk_texture_get_width(canvas->texture);
    double h = gdk_texture_get_height(canvas->texture);
    double scale = canvas->zoom > 0 ? canvas->zoom : MIN(width / w, height / h);
    w *= scale;
    h *= scale;
    graphene_rect_t rect = GRAPHENE_RECT_INIT((width - w) / 2, (height - h) / 2, w, h);
    gtk_snapshot_append_texture(snapshot, canvas->texture, &rect);
}

static void image_canvas_dispose(GObject *object) {
    ImageCanvas *canvas = (ImageCanvas *)object;
    g_clear_object(&canvas->texture);
    G_OBJECT_CLASS(image_canvas_parent_class)->dispose(object);
}

static void image_canvas_class_init(ImageCanvasClass *klass) {
    GTK_WIDGET_CLASS(klass)->snapshot = image_canvas_snapshot;
    gtk_widget_class_set_accessible_role(GTK_WIDGET_CLASS(klass), GTK_ACCESSIBLE_ROLE_IMG);
    G_OBJECT_CLASS(klass)->dispose = image_canvas_dispose;
}

static void image_canvas_init(ImageCanvas *canvas) { (void)canvas; }

typedef struct {
    GtkApplication *app;
    GtkWidget *win;
    GtkWidget *title_lbl;
    GtkWidget *info_lbl;
    GtkWidget *pic;
    GtkWidget *scroll;
    GtkWidget *empty;
    GtkWidget *prev;
    GtkWidget *next;
    GtkWidget *tools;
    GtkWidget *wall_button;
    GtkWidget *index_lbl;
    GCancellable *loading;
    char *path;
    double center_x;
    double center_y;
    GPtrArray *folder_files;
    int cur_index;
    GdkPixbuf *cur_pb;
    double zoom;
    gboolean fit_mode;
} ImageApp;

static void render_picture(ImageApp *st) {
    gboolean loaded = st->cur_pb != NULL;
    gtk_widget_set_visible(st->empty, !loaded);
    gtk_widget_set_sensitive(st->prev, st->folder_files->len > 1);
    gtk_widget_set_sensitive(st->next, st->folder_files->len > 1);
    gtk_widget_set_sensitive(st->tools, loaded);
    gtk_widget_set_sensitive(st->wall_button, loaded);
    gtk_widget_set_visible(gtk_widget_get_parent(st->wall_button), loaded &&
        !gtk_window_is_fullscreen(GTK_WINDOW(st->win)));
    if (!loaded) return;

    int w = gdk_pixbuf_get_width(st->cur_pb);
    int h = gdk_pixbuf_get_height(st->cur_pb);
    ImageCanvas *canvas = (ImageCanvas *)st->pic;
    canvas->zoom = st->fit_mode ? 0 : st->zoom;
    gtk_widget_set_size_request(st->pic, st->fit_mode ? -1 : MAX(1, (int)(w * st->zoom)),
        st->fit_mode ? -1 : MAX(1, (int)(h * st->zoom)));
    gtk_widget_queue_draw(st->pic);

    g_autofree char *scale = st->fit_mode ? g_strdup("По размеру окна") :
        g_strdup_printf("%.0f %%", st->zoom * 100.0);
    g_autofree char *info = g_strdup_printf("%d × %d пикс.  ·  %s", w, h, scale);
    gtk_label_set_text(GTK_LABEL(st->info_lbl), info);
    g_autofree char *index = st->cur_index >= 0 && st->folder_files->len > 1 ?
        g_strdup_printf("%d из %u", st->cur_index + 1, st->folder_files->len) : NULL;
    gtk_label_set_text(GTK_LABEL(st->index_lbl), index);
}

static void fullscreen_changed(GObject *window, GParamSpec *spec, gpointer data) {
    (void)window; (void)spec;
    render_picture(data);
}

static void update_texture(ImageApp *st) {
    ImageCanvas *canvas = (ImageCanvas *)st->pic;
    g_clear_object(&canvas->texture);
    canvas->texture = plume_texture_from_pixbuf(st->cur_pb);
    render_picture(st);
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

typedef struct {
    char *path;
    gboolean rescan;
    GPtrArray *siblings;
} LoadRequest;

static void free_load_request(gpointer data) {
    LoadRequest *request = data;
    g_clear_pointer(&request->siblings, g_ptr_array_unref);
    g_free(request->path);
    g_free(request);
}

static gint compare_filenames(gconstpointer a, gconstpointer b) {
    const char *left = *(char *const *)a, *right = *(char *const *)b;
    g_autofree char *lkey = g_utf8_collate_key_for_filename(left, -1);
    g_autofree char *rkey = g_utf8_collate_key_for_filename(right, -1);
    return strcmp(lkey, rkey);
}

static void read_image(GTask *task, gpointer source, gpointer data, GCancellable *cancel) {
    (void)source;
    LoadRequest *request = data;
    if (g_task_return_error_if_cancelled(task)) return;
    GError *error = NULL;
    g_autoptr(GdkPixbuf) image = plume_load_image(request->path, &error);
    if (!image) {
        g_task_return_error(task, error);
        return;
    }
    if (request->rescan && !g_cancellable_is_cancelled(cancel)) {
        request->siblings = g_ptr_array_new_with_free_func(g_free);
        g_autofree char *folder = g_path_get_dirname(request->path);
        g_autoptr(GDir) dir = g_dir_open(folder, 0, NULL);
        const char *name;
        while (dir && !g_cancellable_is_cancelled(cancel) && (name = g_dir_read_name(dir))) {
            if (*name == '.' || !is_image_name(name) || !g_utf8_validate(name, -1, NULL)) continue;
            g_autofree char *path = g_build_filename(folder, name, NULL);
            if (g_file_test(path, G_FILE_TEST_IS_REGULAR))
                g_ptr_array_add(request->siblings, g_steal_pointer(&path));
        }
        g_ptr_array_sort(request->siblings, compare_filenames);
    }
    g_task_return_pointer(task, g_steal_pointer(&image), g_object_unref);
}

static void image_loaded(GObject *source, GAsyncResult *result, gpointer data) {
    (void)source;
    ImageApp *st = data;
    GTask *task = G_TASK(result);
    if (!st->win || st->loading != g_task_get_cancellable(task)) return;
    g_clear_object(&st->loading);
    LoadRequest *request = g_task_get_task_data(task);
    g_autoptr(GError) error = NULL;
    g_autoptr(GdkPixbuf) image = g_task_propagate_pointer(task, &error);
    if (!image) {
        gtk_label_set_text(GTK_LABEL(st->info_lbl), "Не удалось открыть изображение");
        gtk_widget_set_tooltip_text(st->info_lbl, error->message);
        g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("Не удалось открыть изображение");
        gtk_alert_dialog_set_detail(alert, error->message);
        gtk_alert_dialog_show(alert, GTK_WINDOW(st->win));
        return;
    }
    if (request->siblings) {
        g_ptr_array_unref(st->folder_files);
        st->folder_files = g_steal_pointer(&request->siblings);
        st->cur_index = -1;
        for (guint i = 0; i < st->folder_files->len; i++) {
            if (g_str_equal(g_ptr_array_index(st->folder_files, i), request->path)) {
                st->cur_index = i;
                break;
            }
        }
        if (st->cur_index < 0) {
            g_ptr_array_insert(st->folder_files, 0, g_strdup(request->path));
            st->cur_index = 0;
        }
    }
    g_set_object(&st->cur_pb, image);
    g_free(st->path);
    st->path = g_strdup(request->path);
    st->fit_mode = TRUE;
    st->zoom = 1.0;
    g_autofree char *base = g_filename_display_basename(request->path);
    gtk_label_set_text(GTK_LABEL(st->title_lbl), base);
    gtk_window_set_title(GTK_WINDOW(st->win), base);
    gtk_accessible_update_property(GTK_ACCESSIBLE(st->pic), GTK_ACCESSIBLE_PROPERTY_LABEL, base, -1);
    gtk_widget_set_tooltip_text(st->info_lbl, NULL);
    update_texture(st);
}

static void load_image_path(ImageApp *st, const char *path, gboolean rescan) {
    if (!path || !*path) return;
    if (st->loading) g_cancellable_cancel(st->loading);
    g_clear_object(&st->loading);
    st->loading = g_cancellable_new();
    LoadRequest *request = g_new0(LoadRequest, 1);
    request->path = g_strdup(path);
    request->rescan = rescan;
    g_autoptr(GTask) task = g_task_new(NULL, st->loading, image_loaded, st);
    g_task_set_task_data(task, request, free_load_request);
    gtk_label_set_text(GTK_LABEL(st->info_lbl), "Загрузка…");
    g_task_run_in_thread(task, read_image);
}

static void step_image(ImageApp *st, int delta) {
    if (!st->folder_files || st->folder_files->len == 0 || st->cur_index < 0) return;
    int n = (int)st->folder_files->len;
    st->cur_index = (st->cur_index + delta + n) % n;
    load_image_path(st, g_ptr_array_index(st->folder_files, st->cur_index), FALSE);
}

static void on_prev(GtkButton *b, gpointer d) { (void)b; step_image(d, -1); }
static void on_next(GtkButton *b, gpointer d) { (void)b; step_image(d, 1); }

static double view_center(GtkAdjustment *adjustment) {
    double upper = gtk_adjustment_get_upper(adjustment);
    return upper > 0 ? (gtk_adjustment_get_value(adjustment) +
        gtk_adjustment_get_page_size(adjustment) * 0.5) / upper : 0.5;
}

static void preserve_center(GtkAdjustment *adjustment, gpointer data) {
    double *center = data;
    if (*center <= 0) return;
    gtk_adjustment_set_value(adjustment, *center * gtk_adjustment_get_upper(adjustment) -
        0.5 * gtk_adjustment_get_page_size(adjustment));
    *center = 0;
}

static void change_zoom(ImageApp *st, double factor) {
    if (!st->cur_pb) return;
    GtkScrolledWindow *scroll = GTK_SCROLLED_WINDOW(st->scroll);
    st->center_x = view_center(gtk_scrolled_window_get_hadjustment(scroll));
    st->center_y = view_center(gtk_scrolled_window_get_vadjustment(scroll));
    if (st->fit_mode) {
        double w = gdk_pixbuf_get_width(st->cur_pb);
        double h = gdk_pixbuf_get_height(st->cur_pb);
        st->zoom = MIN(gtk_widget_get_width(st->pic) / w, gtk_widget_get_height(st->pic) / h);
    }
    st->fit_mode = FALSE;
    st->zoom = factor ? CLAMP(st->zoom * factor, 0.01, 32.0) : 1.0;
    render_picture(st);
}

static void on_zoom_in(GtkButton *button, gpointer data) {
    (void)button;
    change_zoom(data, 1.25);
}

static void on_zoom_out(GtkButton *button, gpointer data) {
    (void)button;
    change_zoom(data, 0.8);
}

static void on_zoom_fit(GtkButton *button, gpointer data) {
    (void)button;
    ImageApp *st = data;
    st->fit_mode = TRUE;
    render_picture(st);
}

static gboolean on_scroll(GtkEventControllerScroll *controller, double dx, double dy, gpointer data) {
    (void)dx;
    GdkModifierType mod = gtk_event_controller_get_current_event_state(GTK_EVENT_CONTROLLER(controller));
    if (!(mod & GDK_CONTROL_MASK) || !dy) return FALSE;
    change_zoom(data, dy < 0 ? 1.25 : 0.8);
    return TRUE;
}

static void on_wallpaper(GtkButton *button, gpointer data) {
    (void)button;
    ImageApp *st = data;
    if (!st->path || st->loading) return;
    g_autoptr(GError) error = NULL;
    if (plume_set_wallpaper(st->path, &error))
        gtk_label_set_text(GTK_LABEL(st->info_lbl), "Фон рабочего стола изменён");
    else {
        g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("Не удалось изменить фон");
        gtk_alert_dialog_set_detail(alert, error->message);
        gtk_alert_dialog_show(alert, GTK_WINDOW(st->win));
    }
}

static gboolean on_file_drop(GtkDropTarget *target, const GValue *value,
    double x, double y, gpointer data) {
    (void)target; (void)x; (void)y;
    g_autofree char *path = g_file_get_path(g_value_get_object(value));
    if (!path) return FALSE;
    load_image_path(data, path, TRUE);
    return TRUE;
}

static void on_rotate(GtkButton *b, gpointer d) {
    (void)b;
    ImageApp *st = d;
    if (!st->cur_pb) return;
    GdkPixbuf *rot = gdk_pixbuf_rotate_simple(st->cur_pb, GDK_PIXBUF_ROTATE_CLOCKWISE);
    if (rot) {
        g_object_unref(st->cur_pb);
        st->cur_pb = rot;
        update_texture(st);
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
    g_autoptr(GtkFileFilter) filter = gtk_file_filter_new();
    gtk_file_filter_set_name(filter, "Изображения");
    gtk_file_filter_add_mime_type(filter, "image/*");
    g_autoptr(GListStore) filters = g_list_store_new(GTK_TYPE_FILE_FILTER);
    g_list_store_append(filters, filter);
    gtk_file_dialog_set_filters(dlg, G_LIST_MODEL(filters));
    gtk_file_dialog_open(dlg, GTK_WINDOW(st->win), NULL, on_open_done, st);
    g_object_unref(dlg);
}

static gboolean on_key(GtkEventControllerKey *c, guint keyval, guint kc,
    GdkModifierType mod, gpointer d) {
    (void)c; (void)kc;
    ImageApp *st = d;
    if (mod & (GDK_ALT_MASK | GDK_SUPER_MASK)) return FALSE;
    keyval = gdk_keyval_to_lower(keyval);
    if ((mod & GDK_CONTROL_MASK) && (keyval == GDK_KEY_o || keyval == GDK_KEY_Cyrillic_shcha)) {
        on_open_clicked(NULL, st);
        return TRUE;
    }
    if (keyval == GDK_KEY_1) { change_zoom(st, 0); return TRUE; }
    if (keyval == GDK_KEY_F11 || (keyval == GDK_KEY_Escape &&
        gtk_window_is_fullscreen(GTK_WINDOW(st->win)))) {
        if (gtk_window_is_fullscreen(GTK_WINDOW(st->win))) gtk_window_unfullscreen(GTK_WINDOW(st->win));
        else gtk_window_fullscreen(GTK_WINDOW(st->win));
        return TRUE;
    }
    if (keyval == GDK_KEY_Left) { step_image(st, -1); return TRUE; }
    if (keyval == GDK_KEY_Right) { step_image(st, 1); return TRUE; }
    if (keyval == GDK_KEY_plus || keyval == GDK_KEY_equal) { on_zoom_in(NULL, st); return TRUE; }
    if (keyval == GDK_KEY_minus) { on_zoom_out(NULL, st); return TRUE; }
    if (keyval == GDK_KEY_0 || keyval == GDK_KEY_f || keyval == GDK_KEY_Cyrillic_a) {
        on_zoom_fit(NULL, st);
        return TRUE;
    }
    if (keyval == GDK_KEY_r || keyval == GDK_KEY_Cyrillic_ka) { on_rotate(NULL, st); return TRUE; }
    return FALSE;
}

static void ensure_window(GtkApplication *app, ImageApp *st) {
    if (st->win) return;
    st->app = app;
    st->folder_files = g_ptr_array_new_with_free_func(g_free);
    st->cur_index = -1;
    st->zoom = 1.0;
    st->fit_mode = TRUE;

    st->win = plume_app_window(app);
    g_object_add_weak_pointer(G_OBJECT(st->win), (gpointer *)&st->win);
    gtk_widget_add_css_class(st->win, "pi-win");
    gtk_window_set_title(GTK_WINDOW(st->win), "Просмотр изображений — Plume");
    gtk_window_set_default_size(GTK_WINDOW(st->win), 920, 620);

    GtkWidget *hb = plume_header_bar();
    st->title_lbl = plume_label("Изображения Plume", "title");
    gtk_label_set_ellipsize(GTK_LABEL(st->title_lbl), PANGO_ELLIPSIZE_MIDDLE);
    gtk_header_bar_set_title_widget(GTK_HEADER_BAR(hb), st->title_lbl);

    GtkWidget *b_open = plume_icon_button("document-open-symbolic", "Открыть изображение (Ctrl+O)");
    st->prev = plume_icon_button("go-previous-symbolic", "Предыдущее (←)");
    st->next = plume_icon_button("go-next-symbolic", "Следующее (→)");
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), b_open);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), st->prev);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), st->next);
    st->tools = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 3);
    GtkWidget *b_zout = plume_icon_button("zoom-out-symbolic", "Уменьшить (−)");
    GtkWidget *b_zfit = plume_icon_button("zoom-fit-best-symbolic", "По размеру окна (0)");
    GtkWidget *b_zin = plume_icon_button("zoom-in-symbolic", "Увеличить (+)");
    GtkWidget *b_rot = plume_icon_button("object-rotate-right-symbolic", "Повернуть для просмотра (R)");
    gtk_box_append(GTK_BOX(st->tools), b_zout);
    gtk_box_append(GTK_BOX(st->tools), b_zfit);
    gtk_box_append(GTK_BOX(st->tools), b_zin);
    gtk_box_append(GTK_BOX(st->tools), b_rot);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), st->tools);
    g_signal_connect(b_open, "clicked", G_CALLBACK(on_open_clicked), st);
    g_signal_connect(st->prev, "clicked", G_CALLBACK(on_prev), st);
    g_signal_connect(st->next, "clicked", G_CALLBACK(on_next), st);
    g_signal_connect(b_zout, "clicked", G_CALLBACK(on_zoom_out), st);
    g_signal_connect(b_zfit, "clicked", G_CALLBACK(on_zoom_fit), st);
    g_signal_connect(b_zin,  "clicked", G_CALLBACK(on_zoom_in), st);
    g_signal_connect(b_rot,  "clicked", G_CALLBACK(on_rotate), st);

    gtk_window_set_titlebar(GTK_WINDOW(st->win), hb);

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    st->scroll = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(st->scroll, TRUE);
    gtk_widget_set_hexpand(st->scroll, TRUE);
    st->pic = g_object_new(image_canvas_get_type(), NULL);
    GtkScrolledWindow *scroll = GTK_SCROLLED_WINDOW(st->scroll);
    gtk_scrolled_window_set_child(scroll, st->pic);
    g_signal_connect(gtk_scrolled_window_get_hadjustment(scroll), "changed",
        G_CALLBACK(preserve_center), &st->center_x);
    g_signal_connect(gtk_scrolled_window_get_vadjustment(scroll), "changed",
        G_CALLBACK(preserve_center), &st->center_y);
    GtkEventController *wheel = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_VERTICAL);
    gtk_event_controller_set_propagation_phase(wheel, GTK_PHASE_CAPTURE);
    g_signal_connect(wheel, "scroll", G_CALLBACK(on_scroll), st);
    gtk_widget_add_controller(st->scroll, wheel);
    GtkWidget *overlay = gtk_overlay_new();
    gtk_overlay_set_child(GTK_OVERLAY(overlay), st->scroll);
    st->empty = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_set_valign(st->empty, GTK_ALIGN_CENTER);
    gtk_widget_set_halign(st->empty, GTK_ALIGN_CENTER);
    GtkWidget *illustration = gtk_image_new_from_icon_name("image-x-generic-symbolic");
    gtk_image_set_pixel_size(GTK_IMAGE(illustration), 56);
    gtk_widget_add_css_class(illustration, "plume-muted");
    gtk_box_append(GTK_BOX(st->empty), illustration);
    gtk_box_append(GTK_BOX(st->empty), plume_label("Перетащи изображение в окно", "plume-heading"));
    GtkWidget *choose = gtk_button_new_with_label("Выбрать файл…");
    gtk_widget_set_halign(choose, GTK_ALIGN_CENTER);
    gtk_widget_add_css_class(choose, "pt-primary");
    g_signal_connect(choose, "clicked", G_CALLBACK(on_open_clicked), st);
    gtk_box_append(GTK_BOX(st->empty), choose);
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), st->empty);
    GtkDropTarget *drop = gtk_drop_target_new(G_TYPE_FILE, GDK_ACTION_COPY);
    g_signal_connect(drop, "drop", G_CALLBACK(on_file_drop), st);
    gtk_widget_add_controller(overlay, GTK_EVENT_CONTROLLER(drop));

    GtkWidget *bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    gtk_widget_add_css_class(bar, "pi-status");
    g_signal_connect(st->win, "notify::fullscreened", G_CALLBACK(fullscreen_changed), st);
    st->info_lbl = gtk_label_new(NULL);
    gtk_widget_set_hexpand(st->info_lbl, TRUE);
    gtk_label_set_ellipsize(GTK_LABEL(st->info_lbl), PANGO_ELLIPSIZE_END);
    gtk_widget_add_css_class(st->info_lbl, "pi-muted");
    gtk_label_set_xalign(GTK_LABEL(st->info_lbl), 0.0f);
    gtk_box_append(GTK_BOX(bar), st->info_lbl);

    st->index_lbl = plume_label(NULL, "pi-muted");
    gtk_box_append(GTK_BOX(bar), st->index_lbl);
    st->wall_button = gtk_button_new_with_label("Сделать фоном");
    gtk_widget_set_tooltip_text(st->wall_button, "Установить исходный файл как фон рабочего стола");
    gtk_widget_add_css_class(st->wall_button, "pi-btn");
    g_signal_connect(st->wall_button, "clicked", G_CALLBACK(on_wallpaper), st);
    gtk_box_append(GTK_BOX(bar), st->wall_button);
    render_picture(st);
    gtk_box_append(GTK_BOX(root), overlay);
    gtk_box_append(GTK_BOX(root), bar);
    gtk_window_set_child(GTK_WINDOW(st->win), root);

    GtkEventController *keys = gtk_event_controller_key_new();
    gtk_event_controller_set_propagation_phase(keys, GTK_PHASE_CAPTURE);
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
    if (n_files > 1) {
        g_ptr_array_set_size(st->folder_files, 0);
        for (int i = 0; i < n_files; i++) {
            char *path = g_file_get_path(files[i]);
            if (path) g_ptr_array_add(st->folder_files, path);
        }
        if (st->folder_files->len) {
            st->cur_index = 0;
            load_image_path(st, g_ptr_array_index(st->folder_files, 0), FALSE);
        }
    } else if (n_files > 0) {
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
    if (st.loading) g_cancellable_cancel(st.loading);
    g_clear_object(&st.loading);
    g_free(st.path);
    g_clear_object(&st.cur_pb);
    if (st.folder_files) g_ptr_array_unref(st.folder_files);
    g_object_unref(app);
    return res;
}
