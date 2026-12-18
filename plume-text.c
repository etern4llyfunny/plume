#include "plume-ui.h"
#include <gio/gio.h>
#include <string.h>

typedef struct {
    GtkWidget *page;
    GtkWidget *view;
    GtkTextBuffer *buf;
    GtkWidget *tab_lbl;
    char *path;
    char *etag;
} TextTab;

typedef struct {
    GtkApplication *app;
    GtkWidget *win;
    GtkWidget *notebook;
    GtkWidget *find_bar;
    GtkWidget *find_entry;
    GtkWidget *replace_entry;
    GtkWidget *status_lbl;
    GPtrArray *tabs;
    TextTab *pending;
    enum { CLOSE_NONE, CLOSE_TAB, CLOSE_WINDOW } closing;
    guint close_index;
    gboolean opening;
} TextApp;

static TextTab *current_tab(TextApp *st) {
    int idx = gtk_notebook_get_current_page(GTK_NOTEBOOK(st->notebook));
    if (idx < 0 || idx >= (int)st->tabs->len) return NULL;
    return g_ptr_array_index(st->tabs, idx);
}

static void update_tab_title(TextTab *t) {
    char *base = t->path ? g_filename_display_basename(t->path) : g_strdup("Новый файл");
    char *lbl = g_strdup_printf("%s%s", gtk_text_buffer_get_modified(t->buf) ? "• " : "", base);
    g_autofree char *display = t->path ? g_filename_display_name(t->path) : NULL;
    gtk_widget_set_tooltip_text(t->tab_lbl, display ? display : base);
    gtk_label_set_text(GTK_LABEL(t->tab_lbl), lbl);
    g_free(lbl);
    g_free(base);
}

static void update_cursor_status(TextApp *st) {
    TextTab *t = current_tab(st);
    if (!t) return;
    GtkTextIter it;
    gtk_text_buffer_get_iter_at_mark(t->buf, &it, gtk_text_buffer_get_insert(t->buf));
    g_autofree char *name = t->path ? g_filename_display_name(t->path) : NULL;
    const char *home = g_get_home_dir();
    if (name && g_str_has_prefix(name, home) && name[strlen(home)] == '/') {
        char *short_name = g_strconcat("~", name + strlen(home), NULL);
        g_free(name);
        name = short_name;
    }
    char *msg = g_strdup_printf("Строка %d, столбец %d  ·  UTF-8%s%s",
        gtk_text_iter_get_line(&it) + 1, gtk_text_iter_get_line_offset(&it) + 1,
        name ? "  ·  " : "", name ? name : "");
    gtk_label_set_text(GTK_LABEL(st->status_lbl), msg);
    g_free(msg);
}

static void on_buf_changed(GtkTextBuffer *buf, gpointer data) {
    (void)buf;
    update_tab_title(data);
}

static void on_cursor_moved(GObject *buffer, GParamSpec *pspec, gpointer data) {
    (void)buffer; (void)pspec;
    update_cursor_status(data);
}

static void request_close(TextApp *st, TextTab *tab);
static void save_current(TextApp *st, gboolean save_as);

static void free_tab(gpointer data) {
    TextTab *tab = data;
    g_free(tab->path);
    g_free(tab->etag);
    g_free(tab);
}

static void on_page_switched(GtkNotebook *notebook, GtkWidget *page, guint index, gpointer data) {
    (void)notebook; (void)page; (void)index;
    update_cursor_status(data);
}

static void on_tab_close_clicked(GtkButton *button, gpointer data) {
    request_close(data, g_object_get_data(G_OBJECT(button), "tab"));
}

static gboolean on_window_close(GtkWindow *window, gpointer data) {
    (void)window;
    request_close(data, NULL);
    return TRUE;
}

static TextTab *add_tab(TextApp *st, const char *path, const char *text) {
    TextTab *t = g_new0(TextTab, 1);
    t->path = path ? g_strdup(path) : NULL;

    GtkWidget *scroll = gtk_scrolled_window_new();
    t->view = gtk_text_view_new();
    gtk_widget_add_css_class(t->view, "pt-editor");
    gtk_text_view_set_monospace(GTK_TEXT_VIEW(t->view), TRUE);
    gtk_text_view_set_wrap_mode(GTK_TEXT_VIEW(t->view), GTK_WRAP_WORD_CHAR);
    t->buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(t->view));
    gtk_text_buffer_set_enable_undo(t->buf, FALSE);
    if (text) gtk_text_buffer_set_text(t->buf, text, -1);
    GtkTextIter start;
    gtk_text_buffer_get_start_iter(t->buf, &start);
    gtk_text_buffer_place_cursor(t->buf, &start);
    gtk_text_buffer_set_enable_undo(t->buf, TRUE);
    gtk_text_buffer_set_modified(t->buf, FALSE);
    g_signal_connect(t->buf, "modified-changed", G_CALLBACK(on_buf_changed), t);
    g_signal_connect(t->buf, "notify::cursor-position", G_CALLBACK(on_cursor_moved), st);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), t->view);
    t->page = scroll;

    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    t->tab_lbl = gtk_label_new("");
    gtk_label_set_width_chars(GTK_LABEL(t->tab_lbl), 18);
    gtk_label_set_max_width_chars(GTK_LABEL(t->tab_lbl), 25);
    gtk_label_set_ellipsize(GTK_LABEL(t->tab_lbl), PANGO_ELLIPSIZE_MIDDLE);
    GtkWidget *x = plume_icon_button("window-close-symbolic", "Закрыть вкладку");
    g_object_set_data(G_OBJECT(x), "tab", t);
    g_signal_connect(x, "clicked", G_CALLBACK(on_tab_close_clicked), st);
    gtk_box_append(GTK_BOX(head), t->tab_lbl);
    gtk_box_append(GTK_BOX(head), x);
    update_tab_title(t);

    g_ptr_array_add(st->tabs, t);
    int idx = gtk_notebook_append_page(GTK_NOTEBOOK(st->notebook), scroll, head);
    gtk_notebook_set_current_page(GTK_NOTEBOOK(st->notebook), idx);
    gtk_widget_grab_focus(t->view);
    update_cursor_status(st);
    return t;
}

static void show_error(TextApp *st, const char *title, const char *message) {
    g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("%s", title);
    gtk_alert_dialog_set_detail(alert, message);
    gtk_alert_dialog_show(alert, GTK_WINDOW(st->win));
}

static void open_file(TextApp *st, GFile *file) {
    g_autofree char *path = g_file_get_path(file);
    if (!path) {
        show_error(st, "Не удалось открыть документ", "Выбери файл на подключённом диске.");
        return;
    }
    for (guint i = 0; i < st->tabs->len; i++) {
        TextTab *tab = g_ptr_array_index(st->tabs, i);
        if (g_strcmp0(tab->path, path) == 0) {
            gtk_notebook_set_current_page(GTK_NOTEBOOK(st->notebook), i);
            gtk_widget_grab_focus(tab->view);
            return;
        }
    }
    g_autofree char *contents = NULL;
    g_autofree char *etag = NULL;
    g_autoptr(GError) error = NULL;
    gsize size = 0;
    if (!g_file_load_contents(file, NULL, &contents, &size, &etag, &error)) {
        show_error(st, "Не удалось открыть документ", error->message);
        return;
    }
    if (size > G_MAXINT || !g_utf8_validate(contents, (gssize)size, NULL)) {
        show_error(st, "Не удалось открыть документ", "Нужен текстовый файл в кодировке UTF-8.");
        return;
    }
    TextTab *tab = add_tab(st, path, contents);
    tab->etag = g_steal_pointer(&etag);
}

static gboolean save_tab(TextApp *st, TextTab *tab, GFile *file) {
    g_autofree char *path = g_file_get_path(file);
    if (!path) {
        show_error(st, "Не удалось сохранить документ", "Выбери папку на подключённом диске.");
        return FALSE;
    }
    GtkTextIter start, end;
    gtk_text_buffer_get_bounds(tab->buf, &start, &end);
    g_autofree char *text = gtk_text_buffer_get_text(tab->buf, &start, &end, TRUE);
    const char *expected = g_strcmp0(path, tab->path) == 0 ? tab->etag : NULL;
    g_autofree char *new_etag = NULL;
    g_autoptr(GError) error = NULL;
    if (!g_file_replace_contents(file, text, strlen(text), expected, FALSE,
            G_FILE_CREATE_NONE, &new_etag, NULL, &error)) {
        if (g_error_matches(error, G_IO_ERROR, G_IO_ERROR_WRONG_ETAG))
            show_error(st, "Файл изменился на диске",
                "Сохрани свою версию под другим именем с помощью Ctrl+Shift+S.");
        else show_error(st, "Не удалось сохранить документ", error->message);
        return FALSE;
    }
    g_free(tab->path);
    tab->path = g_steal_pointer(&path);
    g_free(tab->etag);
    tab->etag = g_steal_pointer(&new_etag);
    gtk_text_buffer_set_modified(tab->buf, FALSE);
    update_tab_title(tab);
    update_cursor_status(st);
    return TRUE;
}

static void cancel_operation(TextApp *st) {
    st->pending = NULL;
    st->closing = CLOSE_NONE;
}

static void confirm_close(TextApp *st);

static void finish_operation(TextApp *st, gboolean success) {
    if (!success || st->closing == CLOSE_NONE) {
        cancel_operation(st);
        return;
    }
    if (st->closing == CLOSE_WINDOW) {
        /* Keep discarded tabs intact until every decision is confirmed. */
        st->close_index++;
        confirm_close(st);
        return;
    }
    TextTab *tab = st->pending;
    int page = gtk_notebook_page_num(GTK_NOTEBOOK(st->notebook), tab->page);
    cancel_operation(st);
    if (page < 0) return;
    g_ptr_array_steal_index(st->tabs, page);
    gtk_notebook_remove_page(GTK_NOTEBOOK(st->notebook), page);
    free_tab(tab);
    update_cursor_status(st);
    if (current_tab(st)) gtk_widget_grab_focus(current_tab(st)->view);
}

static void on_save_as_done(GObject *source, GAsyncResult *result, gpointer data) {
    TextApp *st = data;
    g_autoptr(GError) error = NULL;
    g_autoptr(GFile) file = gtk_file_dialog_save_finish(GTK_FILE_DIALOG(source), result, &error);
    if (!file && g_error_matches(error, GTK_DIALOG_ERROR, GTK_DIALOG_ERROR_FAILED))
        show_error(st, "Не удалось выбрать файл", error->message);
    finish_operation(st, file && save_tab(st, st->pending, file));
}

static void save_pending(TextApp *st, gboolean save_as) {
    TextTab *tab = st->pending;
    g_autoptr(GFile) file = tab->path ? g_file_new_for_path(tab->path) : NULL;
    if (file && !save_as) {
        finish_operation(st, save_tab(st, tab, file));
        return;
    }
    g_autoptr(GtkFileDialog) dialog = gtk_file_dialog_new();
    gtk_file_dialog_set_title(dialog, "Сохранить как");
    if (file) gtk_file_dialog_set_initial_file(dialog, file);
    else gtk_file_dialog_set_initial_name(dialog, "Новый файл.txt");
    gtk_file_dialog_save(dialog, GTK_WINDOW(st->win), NULL, on_save_as_done, st);
}

static void save_current(TextApp *st, gboolean save_as) {
    if (st->pending || !current_tab(st)) return;
    st->pending = current_tab(st);
    save_pending(st, save_as);
}

static void on_close_decision(GObject *source, GAsyncResult *result, gpointer data) {
    TextApp *st = data;
    int choice = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(source), result, NULL);
    if (choice == 2) save_pending(st, FALSE);
    else finish_operation(st, choice == 1);
}

static void confirm_close(TextApp *st) {
    if (st->closing == CLOSE_WINDOW) {
        while (st->close_index < st->tabs->len) {
            TextTab *tab = g_ptr_array_index(st->tabs, st->close_index);
            if (gtk_text_buffer_get_modified(tab->buf)) {
                st->pending = tab;
                break;
            }
            st->close_index++;
        }
        if (st->close_index == st->tabs->len) {
            cancel_operation(st);
            gtk_window_destroy(GTK_WINDOW(st->win));
            return;
        }
    }
    TextTab *tab = st->pending;
    if (!gtk_text_buffer_get_modified(tab->buf)) {
        finish_operation(st, TRUE);
        return;
    }
    GtkNotebook *book = GTK_NOTEBOOK(st->notebook);
    gtk_notebook_set_current_page(book, gtk_notebook_page_num(book, tab->page));
    g_autofree char *name = tab->path ? g_filename_display_basename(tab->path) :
        g_strdup("Новый файл");
    g_autoptr(GtkAlertDialog) dialog = gtk_alert_dialog_new("Сохранить изменения в «%s»?", name);
    const char *buttons[] = { "Отмена", "Не сохранять", "Сохранить", NULL };
    gtk_alert_dialog_set_detail(dialog, "Несохранённые изменения будут потеряны.");
    gtk_alert_dialog_set_buttons(dialog, buttons);
    gtk_alert_dialog_set_cancel_button(dialog, 0);
    gtk_alert_dialog_set_default_button(dialog, 2);
    gtk_alert_dialog_choose(dialog, GTK_WINDOW(st->win), NULL, on_close_decision, st);
}

static void request_close(TextApp *st, TextTab *tab) {
    if (st->pending || st->opening) return;
    st->closing = tab && st->tabs->len > 1 ? CLOSE_TAB : CLOSE_WINDOW;
    st->close_index = 0;
    st->pending = tab;
    confirm_close(st);
}

static void on_open_done(GObject *source, GAsyncResult *result, gpointer data) {
    TextApp *st = data;
    st->opening = FALSE;
    g_autoptr(GError) error = NULL;
    g_autoptr(GFile) file = gtk_file_dialog_open_finish(GTK_FILE_DIALOG(source), result, &error);
    if (file) open_file(st, file);
    else if (g_error_matches(error, GTK_DIALOG_ERROR, GTK_DIALOG_ERROR_FAILED))
        show_error(st, "Не удалось выбрать файл", error->message);
}

static void on_new_btn(GtkButton *b, gpointer d) { (void)b; add_tab(d, NULL, ""); }
static void on_open_btn(GtkButton *b, gpointer d) {
    (void)b;
    TextApp *st = d;
    if (st->opening || st->pending) return;
    st->opening = TRUE;
    GtkFileDialog *dlg = gtk_file_dialog_new();
    gtk_file_dialog_set_title(dlg, "Открыть файл");
    gtk_file_dialog_open(dlg, GTK_WINDOW(st->win), NULL, on_open_done, st);
    g_object_unref(dlg);
}
static void on_save_btn(GtkButton *b, gpointer d) { (void)b; save_current(d, FALSE); }

static void on_find_next(GtkButton *b, gpointer d) {
    (void)b;
    TextApp *st = d;
    TextTab *t = current_tab(st);
    const char *q = gtk_editable_get_text(GTK_EDITABLE(st->find_entry));
    gtk_widget_remove_css_class(st->find_entry, "error");
    if (!t || !q || !*q) return;
    GtkTextIter cur, m_start, m_end;
    gtk_text_buffer_get_iter_at_mark(t->buf, &cur, gtk_text_buffer_get_insert(t->buf));
    if (!gtk_text_iter_forward_search(&cur, q, GTK_TEXT_SEARCH_CASE_INSENSITIVE,
            &m_start, &m_end, NULL)) {
        gtk_text_buffer_get_start_iter(t->buf, &cur);
        if (!gtk_text_iter_forward_search(&cur, q, GTK_TEXT_SEARCH_CASE_INSENSITIVE,
                &m_start, &m_end, NULL)) {
            gtk_widget_add_css_class(st->find_entry, "error");
            return;
        }
    }
    gtk_text_buffer_select_range(t->buf, &m_end, &m_start);
    gtk_text_view_scroll_to_iter(GTK_TEXT_VIEW(t->view), &m_start, 0.15, FALSE, 0, 0);
}

static void on_replace_one(GtkButton *b, gpointer d) {
    (void)b;
    TextApp *st = d;
    TextTab *t = current_tab(st);
    if (!t) return;
    GtkTextIter s, e, match_start, match_end;
    const char *query = gtk_editable_get_text(GTK_EDITABLE(st->find_entry));
    if (!*query) return;
    if (gtk_text_buffer_get_selection_bounds(t->buf, &s, &e) &&
        gtk_text_iter_forward_search(&s, query, GTK_TEXT_SEARCH_CASE_INSENSITIVE,
            &match_start, &match_end, &e) && gtk_text_iter_equal(&s, &match_start) &&
        gtk_text_iter_equal(&e, &match_end)) {
        const char *rep = gtk_editable_get_text(GTK_EDITABLE(st->replace_entry));
        gtk_text_buffer_begin_user_action(t->buf);
        gtk_text_buffer_delete(t->buf, &s, &e);
        gtk_text_buffer_insert(t->buf, &s, rep ? rep : "", -1);
        gtk_text_buffer_end_user_action(t->buf);
    }
    on_find_next(NULL, st);
}

static void set_find_bar(TextApp *st, gboolean visible) {
    gtk_widget_set_visible(st->find_bar, visible);
    if (visible) {
        gtk_widget_grab_focus(st->find_entry);
        gtk_editable_select_region(GTK_EDITABLE(st->find_entry), 0, -1);
    } else if (current_tab(st)) gtk_widget_grab_focus(current_tab(st)->view);
}

static void on_find_btn(GtkButton *button, gpointer data) {
    (void)button;
    TextApp *st = data;
    set_find_bar(st, !gtk_widget_get_visible(st->find_bar));
}

static void on_save_as_btn(GtkButton *button, gpointer data) {
    (void)button;
    save_current(data, TRUE);
}

static gboolean on_key(GtkEventControllerKey *controller, guint keyval, guint keycode,
    GdkModifierType mod, gpointer data) {
    (void)controller; (void)keycode;
    TextApp *st = data;
    if (st->pending || st->opening) return FALSE;
    if (keyval == GDK_KEY_Escape && gtk_widget_get_visible(st->find_bar)) {
        set_find_bar(st, FALSE);
        return TRUE;
    }
    if (!(mod & GDK_CONTROL_MASK) || mod & (GDK_ALT_MASK | GDK_SUPER_MASK)) return FALSE;
    switch (gdk_keyval_to_lower(keyval)) {
        case GDK_KEY_n: case GDK_KEY_Cyrillic_te: add_tab(st, NULL, ""); break;
        case GDK_KEY_o: case GDK_KEY_Cyrillic_shcha: on_open_btn(NULL, st); break;
        case GDK_KEY_s: case GDK_KEY_Cyrillic_yeru: save_current(st, mod & GDK_SHIFT_MASK); break;
        case GDK_KEY_f: case GDK_KEY_Cyrillic_a: set_find_bar(st, TRUE); break;
        case GDK_KEY_w: case GDK_KEY_Cyrillic_tse: request_close(st, current_tab(st)); break;
        default: return FALSE;
    }
    return TRUE;
}

static void ensure_window(GtkApplication *app, TextApp *st) {
    if (st->win) return;
    st->app = app;
    st->tabs = g_ptr_array_new_with_free_func(free_tab);

    st->win = plume_app_window(app);
    g_signal_connect(st->win, "close-request", G_CALLBACK(on_window_close), st);
    gtk_widget_add_css_class(st->win, "pt-win");
    gtk_window_set_title(GTK_WINDOW(st->win), "Текстовый редактор — Plume");
    gtk_window_set_default_size(GTK_WINDOW(st->win), 900, 620);

    GtkWidget *hb = plume_header_bar();
    GtkWidget *title = plume_label("Редактор Plume", "title");
    gtk_label_set_ellipsize(GTK_LABEL(title), PANGO_ELLIPSIZE_END);
    gtk_header_bar_set_title_widget(GTK_HEADER_BAR(hb), title);

    GtkWidget *b_new = plume_icon_button("document-new-symbolic", "Новый документ (Ctrl+N)");
    GtkWidget *b_open = plume_icon_button("document-open-symbolic", "Открыть документ (Ctrl+O)");
    GtkWidget *b_save = gtk_button_new_with_label("Сохранить");
    gtk_widget_add_css_class(b_save, "pt-btn");
    g_signal_connect(b_new,  "clicked", G_CALLBACK(on_new_btn), st);
    g_signal_connect(b_open, "clicked", G_CALLBACK(on_open_btn), st);
    g_signal_connect(b_save, "clicked", G_CALLBACK(on_save_btn), st);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), b_new);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), b_open);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), b_save);
    gtk_widget_set_tooltip_text(b_save, "Сохранить (Ctrl+S)");
    GtkWidget *find = plume_icon_button("edit-find-symbolic", "Найти и заменить (Ctrl+F)");
    GtkWidget *save_as = plume_icon_button("document-save-as-symbolic", "Сохранить как… (Ctrl+Shift+S)");
    g_signal_connect(find, "clicked", G_CALLBACK(on_find_btn), st);
    g_signal_connect(save_as, "clicked", G_CALLBACK(on_save_as_btn), st);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), find);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), save_as);

    gtk_window_set_titlebar(GTK_WINDOW(st->win), hb);

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    st->find_bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_add_css_class(st->find_bar, "pt-findbar");
    gtk_widget_set_visible(st->find_bar, FALSE);
    st->find_entry = gtk_entry_new();
    gtk_editable_set_width_chars(GTK_EDITABLE(st->find_entry), 6);
    gtk_widget_add_css_class(st->find_entry, "pt-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(st->find_entry), "Найти");
    st->replace_entry = gtk_entry_new();
    gtk_editable_set_width_chars(GTK_EDITABLE(st->replace_entry), 6);
    gtk_widget_add_css_class(st->replace_entry, "pt-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(st->replace_entry), "Заменить на");
    GtkWidget *b_find = gtk_button_new_with_label("Далее");
    GtkWidget *b_rep  = gtk_button_new_with_label("Заменить");
    gtk_widget_add_css_class(b_find, "pt-btn");
    gtk_widget_add_css_class(b_rep, "pt-btn");
    g_signal_connect(b_find, "clicked", G_CALLBACK(on_find_next), st);
    g_signal_connect(b_rep,  "clicked", G_CALLBACK(on_replace_one), st);
    g_signal_connect(st->find_entry, "activate", G_CALLBACK(on_find_next), st);
    g_signal_connect(st->replace_entry, "activate", G_CALLBACK(on_replace_one), st);
    gtk_widget_set_hexpand(st->find_entry, TRUE);
    gtk_widget_set_hexpand(st->replace_entry, TRUE);
    gtk_box_append(GTK_BOX(st->find_bar), st->find_entry);
    gtk_box_append(GTK_BOX(st->find_bar), st->replace_entry);
    gtk_box_append(GTK_BOX(st->find_bar), b_find);
    gtk_box_append(GTK_BOX(st->find_bar), b_rep);

    GtkWidget *hide_find = plume_icon_button("window-close-symbolic", "Закрыть поиск (Esc)");
    g_signal_connect(hide_find, "clicked", G_CALLBACK(on_find_btn), st);
    gtk_box_append(GTK_BOX(st->find_bar), hide_find);

    st->notebook = gtk_notebook_new();
    g_signal_connect_after(st->notebook, "switch-page", G_CALLBACK(on_page_switched), st);
    gtk_widget_set_vexpand(st->notebook, TRUE);
    gtk_notebook_set_scrollable(GTK_NOTEBOOK(st->notebook), TRUE);

    GtkWidget *sbar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_add_css_class(sbar, "pt-status");
    st->status_lbl = gtk_label_new("Готов");
    gtk_label_set_xalign(GTK_LABEL(st->status_lbl), 0.0f);
    gtk_label_set_ellipsize(GTK_LABEL(st->status_lbl), PANGO_ELLIPSIZE_MIDDLE);
    gtk_box_append(GTK_BOX(sbar), st->status_lbl);

    gtk_box_append(GTK_BOX(root), st->find_bar);
    gtk_box_append(GTK_BOX(root), st->notebook);
    gtk_box_append(GTK_BOX(root), sbar);
    gtk_window_set_child(GTK_WINDOW(st->win), root);

    GtkEventController *keys = gtk_event_controller_key_new();
    gtk_event_controller_set_propagation_phase(keys, GTK_PHASE_CAPTURE);
    g_signal_connect(keys, "key-pressed", G_CALLBACK(on_key), st);
    gtk_widget_add_controller(st->win, keys);
}

static void on_activate(GtkApplication *app, gpointer d) {
    TextApp *st = d;
    ensure_window(app, st);
    if (st->tabs->len == 0) add_tab(st, NULL, "");
    gtk_window_present(GTK_WINDOW(st->win));
}

static void on_open(GtkApplication *app, GFile **files, int n_files,
    const char *hint, gpointer d) {
    (void)hint;
    TextApp *st = d;
    ensure_window(app, st);
    if (st->closing == CLOSE_WINDOW) st->closing = CLOSE_NONE;
    for (int i = 0; i < n_files; i++) open_file(st, files[i]);
    if (st->tabs->len == 0) add_tab(st, NULL, "");
    gtk_window_present(GTK_WINDOW(st->win));
}

int main(int argc, char **argv) {
    TextApp st = {0};
    GtkApplication *app = gtk_application_new("org.ouvert.plume.text",
        G_APPLICATION_HANDLES_OPEN);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    g_signal_connect(app, "open", G_CALLBACK(on_open), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    if (st.tabs) g_ptr_array_unref(st.tabs);
    g_object_unref(app);
    return res;
}
