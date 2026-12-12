#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_CLIPS 30

typedef struct {
    gboolean is_image;
    char *data; /* text content or image path */
} ClipItem;

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
    GtkWidget *search;
    GtkWidget *list;
    GPtrArray *items;
} ClipState;

static char *cache_dir_path(void) {
    char *d = g_build_filename(g_get_user_cache_dir(), "plume", NULL);
    g_mkdir_with_parents(d, 0755);
    return d;
}

static char *history_file_path(void) {
    char *d = cache_dir_path();
    char *p = g_build_filename(d, "clipboard.ini", NULL);
    g_free(d);
    return p;
}

static void free_clip(gpointer p) {
    ClipItem *it = p;
    g_free(it->data);
    g_free(it);
}

static GPtrArray *load_history(void) {
    GPtrArray *arr = g_ptr_array_new_with_free_func(free_clip);
    char *path = history_file_path();
    GKeyFile *kf = g_key_file_new();
    if (g_key_file_load_from_file(kf, path, G_KEY_FILE_NONE, NULL)) {
        int n = g_key_file_get_integer(kf, "History", "count", NULL);
        for (int i = 0; i < n && i < MAX_CLIPS; i++) {
            char grp[32];
            g_snprintf(grp, sizeof(grp), "Item%d", i);
            gboolean img = g_key_file_get_boolean(kf, grp, "image", NULL);
            char *val = g_key_file_get_string(kf, grp, "data", NULL);
            if (val && *val) {
                ClipItem *it = g_new0(ClipItem, 1);
                it->is_image = img;
                it->data = val;
                g_ptr_array_add(arr, it);
            } else {
                g_free(val);
            }
        }
    }
    g_key_file_unref(kf);
    g_free(path);
    return arr;
}

static void save_history(GPtrArray *arr) {
    GKeyFile *kf = g_key_file_new();
    int n = (int)(arr->len < MAX_CLIPS ? arr->len : MAX_CLIPS);
    g_key_file_set_integer(kf, "History", "count", n);
    for (int i = 0; i < n; i++) {
        ClipItem *it = g_ptr_array_index(arr, i);
        char grp[32];
        g_snprintf(grp, sizeof(grp), "Item%d", i);
        g_key_file_set_boolean(kf, grp, "image", it->is_image);
        g_key_file_set_string(kf, grp, "data", it->data);
    }
    gsize len = 0;
    char *out = g_key_file_to_data(kf, &len, NULL);
    char *path = history_file_path();
    g_file_set_contents(path, out, (gssize)len, NULL);
    g_free(path);
    g_free(out);
    g_key_file_unref(kf);
}

static void push_history(gboolean is_image, const char *data) {
    if (!data || !*data) return;
    GPtrArray *arr = load_history();
    if (arr->len > 0) {
        ClipItem *top = g_ptr_array_index(arr, 0);
        if (top->is_image == is_image && g_strcmp0(top->data, data) == 0) {
            g_ptr_array_unref(arr);
            return;
        }
    }
    for (guint i = 0; i < arr->len; i++) {
        ClipItem *it = g_ptr_array_index(arr, i);
        if (it->is_image == is_image && g_strcmp0(it->data, data) == 0) {
            g_ptr_array_remove_index(arr, i);
            break;
        }
    }
    ClipItem *fresh = g_new0(ClipItem, 1);
    fresh->is_image = is_image;
    fresh->data = g_strdup(data);
    g_ptr_array_insert(arr, 0, fresh);
    while (arr->len > MAX_CLIPS) g_ptr_array_remove_index(arr, arr->len - 1);
    save_history(arr);
    g_ptr_array_unref(arr);
}

static int store_text_from_wl_paste(void) {
    GError *err = NULL;
    GSubprocess *p = g_subprocess_new(G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_SILENCE,
        &err, "wl-paste", "-n", "--type", "text/plain", NULL);
    if (!p) { g_clear_error(&err); return 1; }
    char *out = NULL;
    if (g_subprocess_communicate_utf8(p, NULL, NULL, &out, NULL, &err) &&
        g_subprocess_get_successful(p) && out && *out) {
        if (strlen(out) <= 65536 && g_utf8_validate(out, -1, NULL))
            push_history(FALSE, out);
    }
    g_free(out);
    g_clear_error(&err);
    g_object_unref(p);
    return 0;
}

static int store_image_from_wl_paste(void) {
    char *dir = cache_dir_path();
    char *path = g_strdup_printf("%s/clip-%" G_GINT64_FORMAT ".png", dir, g_get_real_time());
    g_free(dir);
    GError *err = NULL;
    GSubprocess *p = g_subprocess_new(G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_SILENCE,
        &err, "wl-paste", "--type", "image/png", NULL);
    if (!p) { g_clear_error(&err); g_free(path); return 1; }
    GBytes *bytes = NULL;
    if (g_subprocess_communicate(p, NULL, NULL, &bytes, NULL, &err) &&
        g_subprocess_get_successful(p) && bytes && g_bytes_get_size(bytes) > 0) {
        gsize sz = 0;
        const void *raw = g_bytes_get_data(bytes, &sz);
        if (g_file_set_contents(path, raw, (gssize)sz, NULL))
            push_history(TRUE, path);
    }
    if (bytes) g_bytes_unref(bytes);
    g_clear_error(&err);
    g_object_unref(p);
    g_free(path);
    return 0;
}

static void on_item_clicked(GtkButton *b, gpointer data) {
    ClipState *st = data;
    ClipItem *it = g_object_get_data(G_OBJECT(b), "clip");
    if (!it) return;
    if (it->is_image) {
        char *cmd = g_strdup_printf("wl-copy --type image/png < '%s'", it->data);
        char *argv[] = { "sh", "-c", cmd, NULL };
        g_spawn_async(NULL, argv, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, NULL, NULL);
        g_free(cmd);
    } else {
        GError *err = NULL;
        GSubprocess *p = g_subprocess_new(G_SUBPROCESS_FLAGS_STDIN_PIPE,
            &err, "wl-copy", NULL);
        if (p) {
            g_subprocess_communicate_utf8(p, it->data, NULL, NULL, NULL, NULL);
            g_object_unref(p);
        }
        g_clear_error(&err);
    }
    gtk_window_close(GTK_WINDOW(st->win));
}

static void rebuild_list(ClipState *st) {
    GtkWidget *ch;
    while ((ch = gtk_widget_get_first_child(st->list)) != NULL)
        gtk_box_remove(GTK_BOX(st->list), ch);

    const char *q_raw = gtk_editable_get_text(GTK_EDITABLE(st->search));
    char *q = (q_raw && *q_raw) ? g_utf8_casefold(q_raw, -1) : NULL;
    guint shown = 0;
    for (guint i = 0; i < st->items->len; i++) {
        ClipItem *it = g_ptr_array_index(st->items, i);
        if (q && !it->is_image) {
            char *low = g_utf8_casefold(it->data, -1);
            gboolean ok = strstr(low, q) != NULL;
            g_free(low);
            if (!ok) continue;
        }
        GtkWidget *btn = gtk_button_new();
        gtk_widget_add_css_class(btn, "clip-item");
        if (it->is_image && g_file_test(it->data, G_FILE_TEST_IS_REGULAR)) {
            GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
            GtkWidget *img = gtk_image_new_from_file(it->data);
            gtk_image_set_pixel_size(GTK_IMAGE(img), 42);
            GtkWidget *lbl = gtk_label_new("Изображение PNG");
            gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
            gtk_box_append(GTK_BOX(row), img);
            gtk_box_append(GTK_BOX(row), lbl);
            gtk_button_set_child(GTK_BUTTON(btn), row);
        } else {
            char *clean = g_strdup(it->data);
            for (char *p = clean; *p; p++) if (*p == '\n' || *p == '\r' || *p == '\t') *p = ' ';
            GtkWidget *lbl = gtk_label_new(clean);
            gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
            gtk_label_set_ellipsize(GTK_LABEL(lbl), PANGO_ELLIPSIZE_END);
            gtk_label_set_max_width_chars(GTK_LABEL(lbl), 46);
            gtk_button_set_child(GTK_BUTTON(btn), lbl);
            g_free(clean);
        }
        g_object_set_data(G_OBJECT(btn), "clip", it);
        g_signal_connect(btn, "clicked", G_CALLBACK(on_item_clicked), st);
        gtk_box_append(GTK_BOX(st->list), btn);
        shown++;
    }
    if (!shown) {
        GtkWidget *empty = gtk_label_new("История буфера обмена пуста");
        gtk_widget_add_css_class(empty, "clip-muted");
        gtk_box_append(GTK_BOX(st->list), empty);
    }
    g_free(q);
}

static void on_search_changed(GtkSearchEntry *e, gpointer d) {
    (void)e;
    rebuild_list(d);
}

static void on_clear_clicked(GtkButton *b, gpointer d) {
    (void)b;
    ClipState *st = d;
    g_ptr_array_set_size(st->items, 0);
    save_history(st->items);
    rebuild_list(st);
}

static gboolean on_key(GtkEventControllerKey *c, guint kv, guint kc,
    GdkModifierType m, gpointer data) {
    (void)c; (void)kc; (void)m;
    if (kv == GDK_KEY_Escape) {
        gtk_window_close(GTK_WINDOW(((ClipState *)data)->win));
        return TRUE;
    }
    return FALSE;
}

static void on_backdrop(GtkGestureClick *g, int n, double x, double y, gpointer data) {
    (void)g; (void)n;
    ClipState *st = data;
    graphene_rect_t b;
    if (gtk_widget_compute_bounds(st->card, st->win, &b)) {
        if (x >= b.origin.x && x <= b.origin.x + b.size.width &&
            y >= b.origin.y && y <= b.origin.y + b.size.height)
            return;
    }
    gtk_window_close(GTK_WINDOW(st->win));
}

static void on_activate(GtkApplication *app, gpointer data) {
    ClipState *st = data;
    if (st->win) { gtk_window_present(GTK_WINDOW(st->win)); return; }
    st->items = load_history();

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
        "window.clip-win { background: transparent; }"
        "box.clip-card { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 12px; padding: 14px; min-width: 390px; min-height: 400px;"
        " font-family: 'Onest', 'Sora', sans-serif; font-size: 13px; }"
        "label.clip-title { font-size: 16px; font-weight: 700; }"
        "label.clip-muted { color: %s; font-size: 12px; }"
        "entry.clip-entry { background: %s; color: %s; border: 1px solid %s; border-radius: 6px; padding: 5px 10px; }"
        "button.clip-item, button.clip-btn { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 6px; padding: 8px 10px; background-image: none; box-shadow: none; }"
        "button.clip-item:hover, button.clip-btn:hover { border-color: %s; background: %s; }",
        light ? "#f3f5f9" : "#171a21",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#667185" : "#8b96a8",
        light ? "#ffffff" : "#13161c",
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
    gtk_widget_add_css_class(st->win, "clip-win");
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
    gtk_widget_add_css_class(st->card, "clip-card");
    gtk_widget_set_halign(st->card, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(st->card, GTK_ALIGN_CENTER);
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), st->card);

    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *title = gtk_label_new("Буфер обмена");
    gtk_widget_add_css_class(title, "clip-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_widget_set_hexpand(title, TRUE);
    GtkWidget *clr = gtk_button_new_with_label("Очистить");
    gtk_widget_add_css_class(clr, "clip-btn");
    g_signal_connect(clr, "clicked", G_CALLBACK(on_clear_clicked), st);
    gtk_box_append(GTK_BOX(head), title);
    gtk_box_append(GTK_BOX(head), clr);
    gtk_box_append(GTK_BOX(st->card), head);

    st->search = gtk_search_entry_new();
    gtk_widget_add_css_class(st->search, "clip-entry");
    g_object_set(st->search, "placeholder-text", "Поиск по буферу…", NULL);
    g_signal_connect(st->search, "search-changed", G_CALLBACK(on_search_changed), st);
    gtk_box_append(GTK_BOX(st->card), st->search);

    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(scroll, TRUE);
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scroll),
        GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    st->list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 5);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), st->list);
    gtk_box_append(GTK_BOX(st->card), scroll);

    rebuild_list(st);
    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(on_key), st);
    gtk_widget_add_controller(st->win, keys);
    gtk_window_present(GTK_WINDOW(st->win));
}

int main(int argc, char **argv) {
    if (argc > 1 && g_strcmp0(argv[1], "--store") == 0)
        return store_text_from_wl_paste();
    if (argc > 1 && g_strcmp0(argv[1], "--store-image") == 0)
        return store_image_from_wl_paste();

    ClipState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Clipboard", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    if (st.items) g_ptr_array_unref(st.items);
    g_object_unref(app);
    return res;
}
