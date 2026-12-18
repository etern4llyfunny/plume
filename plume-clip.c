#include "plume-popup.h"
#include "plume-history.h"
#include <string.h>

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
    GtkWidget *search;
    GtkWidget *list;
    GtkWidget *first, *clear, *status;
    gboolean confirm;
    GPtrArray *items;
} ClipState;

static void rebuild_list(ClipState *st);

static void result(ClipState *st, const char *text) {
    gtk_label_set_text(GTK_LABEL(st->status), text);
    gtk_widget_set_visible(st->status, text && *text);
}

static void copied(GObject *object, GAsyncResult *res, gpointer data) {
    ClipState *st = data;
    gboolean ok = g_subprocess_communicate_finish(G_SUBPROCESS(object), res, NULL, NULL, NULL) &&
        g_subprocess_get_successful(G_SUBPROCESS(object));
    if (!st->win) return;
    if (ok) gtk_window_close(GTK_WINDOW(st->win));
    else {
        gtk_widget_set_sensitive(st->card, TRUE);
        result(st, "Не удалось поместить запись в буфер");
    }
}

static void on_item_clicked(GtkButton *button, gpointer data) {
    ClipState *st = data;
    ClipItem *item = g_object_get_data(G_OBJECT(button), "clip");
    g_autoptr(GBytes) bytes = plume_history_bytes(item);
    if (!bytes) {
        result(st, "Запись больше недоступна");
        return;
    }
    g_autoptr(GSubprocess) copy = g_subprocess_new(G_SUBPROCESS_FLAGS_STDIN_PIPE, NULL,
        "wl-copy", "--type", item->is_image ? "image/png" : "text/plain;charset=utf-8", NULL);
    if (!copy) {
        result(st, "Для копирования нужен wl-copy");
        return;
    }
    gtk_widget_set_sensitive(st->card, FALSE);
    g_subprocess_communicate_async(copy, bytes, NULL, copied, st);
}

static void remove_items(ClipState *st, ClipItem *item) {
    if (!plume_history_remove(item)) {
        result(st, "Не удалось обновить историю");
        return;
    }
    g_ptr_array_unref(st->items);
    st->items = plume_history_read();
    rebuild_list(st);
}

static void remove_item(GtkButton *button, gpointer data) {
    remove_items(data, g_object_get_data(G_OBJECT(button), "clip"));
}

static void activate_first(GtkSearchEntry *entry, gpointer data) {
    (void)entry;
    ClipState *st = data;
    if (st->first && gtk_widget_is_sensitive(st->card))
        on_item_clicked(GTK_BUTTON(st->first), st);
}

static void open_preferences(GtkButton *button, gpointer data) {
    (void)button;
    ClipState *st = data;
    if (plume_start("plume-settings", "--page=privacy"))
        gtk_window_close(GTK_WINDOW(st->win));
}

static void rebuild_list(ClipState *st) {
    GtkWidget *ch;
    while ((ch = gtk_widget_get_first_child(st->list)) != NULL)
        gtk_box_remove(GTK_BOX(st->list), ch);

    st->first = NULL;
    st->confirm = FALSE;
    gtk_button_set_label(GTK_BUTTON(st->clear), "Очистить");
    gtk_widget_remove_css_class(st->clear, "destructive");
    gtk_widget_set_sensitive(st->clear, st->items->len > 0);
    result(st, plume_history_enabled() ? "" : "Запись истории отключена");
    const char *q_raw = gtk_editable_get_text(GTK_EDITABLE(st->search));
    char *q = (q_raw && *q_raw) ? g_utf8_casefold(q_raw, -1) : NULL;
    guint shown = 0;
    for (guint i = 0; i < st->items->len; i++) {
        ClipItem *it = g_ptr_array_index(st->items, i);
        if (q) {
            char *low = g_utf8_casefold(it->is_image ? "изображение png" : it->data, -1);
            gboolean ok = strstr(low, q) != NULL;
            g_free(low);
            if (!ok) continue;
        }
        GtkWidget *btn = gtk_button_new();
        gtk_widget_add_css_class(btn, "clip-item");
        if (it->is_image) {
            GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
            g_autoptr(GdkPixbuf) thumb = gdk_pixbuf_new_from_file_at_scale(it->data, 84, 84, TRUE, NULL);
            g_autoptr(GdkTexture) texture = plume_texture_from_pixbuf(thumb);
            GtkWidget *img = texture ? gtk_image_new_from_paintable(GDK_PAINTABLE(texture)) :
                gtk_image_new_from_icon_name("image-x-generic-symbolic");
            gtk_image_set_pixel_size(GTK_IMAGE(img), 40);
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
            gtk_label_set_max_width_chars(GTK_LABEL(lbl), 35);
            gtk_button_set_child(GTK_BUTTON(btn), lbl);
            g_free(clean);
        }
        g_object_set_data(G_OBJECT(btn), "clip", it);
        g_signal_connect(btn, "clicked", G_CALLBACK(on_item_clicked), st);
        GtkWidget *line = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
        gtk_widget_set_hexpand(btn, TRUE);
        gtk_box_append(GTK_BOX(line), btn);
        GtkWidget *forget = plume_icon_button("window-close-symbolic", "Удалить запись");
        g_object_set_data(G_OBJECT(forget), "clip", it);
        g_signal_connect(forget, "clicked", G_CALLBACK(remove_item), st);
        gtk_box_append(GTK_BOX(line), forget);
        gtk_box_append(GTK_BOX(st->list), line);
        if (!shown) st->first = btn;
        shown++;
    }
    if (!shown) {
        GtkWidget *empty = gtk_label_new(q ? "Ничего не найдено" :
            plume_history_enabled() ? "Скопированный текст и изображения появятся здесь" :
            "История пуста");
        gtk_label_set_wrap(GTK_LABEL(empty), TRUE);
        gtk_label_set_justify(GTK_LABEL(empty), GTK_JUSTIFY_CENTER);
        gtk_label_set_max_width_chars(GTK_LABEL(empty), 34);
        gtk_widget_set_margin_top(empty, 44);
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
    ClipState *st = d;
    if (st->confirm) {
        remove_items(st, NULL);
    } else {
        st->confirm = TRUE;
        gtk_button_set_label(b, "Удалить всё");
        gtk_widget_add_css_class(st->clear, "destructive");
        result(st, "Все записи истории будут удалены");
    }
}

static void on_activate(GtkApplication *app, gpointer data) {
    ClipState *st = data;
    if (st->win) { gtk_window_close(GTK_WINDOW(st->win)); return; }
    st->items = plume_history_read();

    plume_style_install(app);
    st->win = gtk_application_window_new(app);
    g_object_add_weak_pointer(G_OBJECT(st->win), (gpointer *)&st->win);
    st->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(st->card, "clip-card");
    plume_popup_init(st->win, st->card, "plume-clip");
    plume_popup_place(st->card, PLUME_CENTER);

    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *title = gtk_label_new("Буфер обмена");
    gtk_widget_add_css_class(title, "clip-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_widget_set_hexpand(title, TRUE);
    GtkWidget *clr = gtk_button_new_with_label("Очистить");
    st->clear = clr;
    g_signal_connect(clr, "clicked", G_CALLBACK(on_clear_clicked), st);
    gtk_box_append(GTK_BOX(head), title);
    GtkWidget *settings = plume_icon_button("preferences-system-symbolic", "Настройки истории");
    g_signal_connect(settings, "clicked", G_CALLBACK(open_preferences), st);
    gtk_box_append(GTK_BOX(head), settings);
    gtk_box_append(GTK_BOX(head), clr);
    gtk_box_append(GTK_BOX(st->card), head);

    st->search = gtk_search_entry_new();
    gtk_widget_add_css_class(st->search, "clip-entry");
    g_object_set(st->search, "placeholder-text", "Поиск по истории", NULL);
    g_signal_connect(st->search, "changed", G_CALLBACK(on_search_changed), st);
    g_signal_connect(st->search, "activate", G_CALLBACK(activate_first), st);
    g_signal_connect_swapped(st->search, "stop-search", G_CALLBACK(gtk_window_close), st->win);
    gtk_box_append(GTK_BOX(st->card), st->search);
    st->status = plume_label(NULL, "plume-muted");
    gtk_box_append(GTK_BOX(st->card), st->status);

    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(scroll, TRUE);
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scroll),
        GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_min_content_height(GTK_SCROLLED_WINDOW(scroll), 124);
    gtk_scrolled_window_set_max_content_height(GTK_SCROLLED_WINDOW(scroll), 280);
    gtk_scrolled_window_set_propagate_natural_height(GTK_SCROLLED_WINDOW(scroll), TRUE);
    st->list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), st->list);
    gtk_box_append(GTK_BOX(st->card), scroll);

    rebuild_list(st);
    gtk_widget_set_visible(st->win, TRUE);
    gtk_widget_grab_focus(st->search);
}

int main(int argc, char **argv) {
    if (argc > 1 && g_strcmp0(argv[1], "--store") == 0)
        return plume_history_store(FALSE) ? 0 : 1;
    if (argc > 1 && g_strcmp0(argv[1], "--store-image") == 0)
        return plume_history_store(TRUE) ? 0 : 1;

    ClipState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Clipboard", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    if (st.items) g_ptr_array_unref(st.items);
    g_object_unref(app);
    return res;
}
