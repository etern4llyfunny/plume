#include <gtk/gtk.h>
#include <gio/gio.h>
#include <string.h>

typedef struct {
    GtkWidget *page;
    GtkWidget *view;
    GtkTextBuffer *buf;
    GtkWidget *tab_lbl;
    char *path;
    gboolean modified;
} TextTab;

typedef struct {
    GtkApplication *app;
    GtkWidget *win;
    GtkWidget *notebook;
    GtkWidget *find_bar;
    GtkWidget *find_entry;
    GtkWidget *replace_entry;
    GtkWidget *status_lbl;
    GtkCssProvider *css;
    GFileMonitor *theme_mon;
    GPtrArray *tabs;
} TextApp;

static void apply_theme(TextApp *st) {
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
        "window.pt-win, window.background.pt-win { background: %s; color: %s;"
        " font-family: 'Onest', 'Sora', sans-serif; font-size: 13px; }"
        "window.pt-win headerbar { background: %s; color: %s; border-bottom: 1px solid %s;"
        " box-shadow: none; min-height: 34px; padding: 0 6px; border-radius: 0; }"
        "button.pt-btn { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 6px; padding: 4px 9px; background-image: none; box-shadow: none; }"
        "button.pt-btn:hover { border-color: %s; }"
        "button.pt-primary { background: %s; color: #fff; border: 1px solid %s;"
        " border-radius: 6px; padding: 4px 9px; background-image: none; box-shadow: none; }"
        "button.pt-wbtn { min-width: 32px; min-height: 26px; padding: 0; margin: 4px 1px;"
        " background: transparent; border: 1px solid transparent; border-radius: 5px; box-shadow: none; }"
        "button.pt-wbtn:hover { background: %s; border-color: %s; }"
        "button.pt-wbtn.pt-close:hover { background: #e04f3e; border-color: #e04f3e; color: #fff; }"
        "textview.pt-editor, textview.pt-editor text { background: %s; color: %s;"
        " font-family: 'JetBrainsMono Nerd Font', monospace; font-size: 13px; padding: 8px; }"
        "notebook > header { background: %s; border-bottom: 1px solid %s; }"
        "notebook > header tab { padding: 5px 10px; color: %s; }"
        "notebook > header tab:checked { background: %s; color: %s; box-shadow: inset 0 -2px %s; }"
        "box.pt-findbar { background: %s; border-bottom: 1px solid %s; padding: 6px 10px; }"
        "entry.pt-entry { background: %s; color: %s; border: 1px solid %s; border-radius: 6px; padding: 4px 8px; }"
        "box.pt-status { background: %s; border-top: 1px solid %s; padding: 5px 12px; color: %s; font-size: 12px; }",
        bg, fg, bg_alt, fg, border,
        bg_hov, fg, border, accent,
        accent, accent,
        bg_hov, border,
        bg, fg,
        bg_alt, border, muted, bg, fg, accent,
        bg_alt, border, bg, fg, border, bg_alt, border, muted);
    gtk_css_provider_load_from_string(st->css, css);
    g_free(css);
}

static void on_theme_changed(GFileMonitor *m, GFile *f, GFile *o,
    GFileMonitorEvent ev, gpointer data) {
    (void)m; (void)f; (void)o; (void)ev;
    apply_theme(data);
}

static TextTab *current_tab(TextApp *st) {
    int idx = gtk_notebook_get_current_page(GTK_NOTEBOOK(st->notebook));
    if (idx < 0 || idx >= (int)st->tabs->len) return NULL;
    return g_ptr_array_index(st->tabs, idx);
}

static void update_tab_title(TextTab *t) {
    char *base = t->path ? g_path_get_basename(t->path) : g_strdup("Новый файл");
    char *lbl = g_strdup_printf("%s%s", t->modified ? "• " : "", base);
    gtk_label_set_text(GTK_LABEL(t->tab_lbl), lbl);
    g_free(lbl);
    g_free(base);
}

static void update_cursor_status(TextApp *st) {
    TextTab *t = current_tab(st);
    if (!t) return;
    GtkTextIter it;
    gtk_text_buffer_get_iter_at_mark(t->buf, &it, gtk_text_buffer_get_insert(t->buf));
    char *msg = g_strdup_printf("Стр %d, Стлб %d%s%s",
        gtk_text_iter_get_line(&it) + 1,
        gtk_text_iter_get_line_offset(&it) + 1,
        t->path ? " · " : "",
        t->path ? t->path : "");
    gtk_label_set_text(GTK_LABEL(st->status_lbl), msg);
    g_free(msg);
}

static void on_buf_changed(GtkTextBuffer *buf, gpointer data) {
    (void)buf;
    TextTab *t = data;
    if (!t->modified) {
        t->modified = TRUE;
        update_tab_title(t);
    }
}

static void on_mark_set(GtkTextBuffer *buf, const GtkTextIter *loc,
    GtkTextMark *mark, gpointer data) {
    (void)buf; (void)loc; (void)mark;
    update_cursor_status(data);
}

static void on_tab_close_clicked(GtkButton *b, gpointer data) {
    TextApp *st = data;
    TextTab *t = g_object_get_data(G_OBJECT(b), "tab");
    int idx = gtk_notebook_page_num(GTK_NOTEBOOK(st->notebook), t->page);
    if (idx >= 0) {
        gtk_notebook_remove_page(GTK_NOTEBOOK(st->notebook), idx);
        g_ptr_array_remove(st->tabs, t);
        g_free(t->path);
        g_free(t);
    }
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
    if (text) gtk_text_buffer_set_text(t->buf, text, -1);
    g_signal_connect(t->buf, "changed", G_CALLBACK(on_buf_changed), t);
    g_signal_connect(t->buf, "mark-set", G_CALLBACK(on_mark_set), st);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), t->view);
    t->page = scroll;

    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    t->tab_lbl = gtk_label_new("");
    GtkWidget *x = gtk_button_new_from_icon_name("window-close-symbolic");
    gtk_widget_add_css_class(x, "pt-wbtn");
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

static void open_file_path(TextApp *st, const char *path) {
    char *contents = NULL;
    gsize len = 0;
    GError *err = NULL;
    if (!g_file_get_contents(path, &contents, &len, &err)) {
        gtk_label_set_text(GTK_LABEL(st->status_lbl),
            err ? err->message : "Не удалось прочитать файл");
        g_clear_error(&err);
        return;
    }
    if (!g_utf8_validate(contents, (gssize)len, NULL)) {
        g_free(contents);
        gtk_label_set_text(GTK_LABEL(st->status_lbl), "Файл не является текстом UTF-8");
        return;
    }
    add_tab(st, path, contents);
    g_free(contents);
}

static void save_tab_to_path(TextApp *st, TextTab *t, const char *path) {
    GtkTextIter s, e;
    gtk_text_buffer_get_bounds(t->buf, &s, &e);
    char *txt = gtk_text_buffer_get_text(t->buf, &s, &e, FALSE);
    GError *err = NULL;
    if (g_file_set_contents(path, txt, -1, &err)) {
        g_free(t->path);
        t->path = g_strdup(path);
        t->modified = FALSE;
        update_tab_title(t);
        update_cursor_status(st);
    } else {
        gtk_label_set_text(GTK_LABEL(st->status_lbl),
            err ? err->message : "Ошибка сохранения");
        g_clear_error(&err);
    }
    g_free(txt);
}

static void on_save_as_done(GObject *src, GAsyncResult *res, gpointer d) {
    TextApp *st = d;
    GFile *f = gtk_file_dialog_save_finish(GTK_FILE_DIALOG(src), res, NULL);
    if (f) {
        char *p = g_file_get_path(f);
        TextTab *t = current_tab(st);
        if (p && t) save_tab_to_path(st, t, p);
        g_free(p);
        g_object_unref(f);
    }
}

static void save_current(TextApp *st, gboolean save_as) {
    TextTab *t = current_tab(st);
    if (!t) return;
    if (!save_as && t->path) {
        save_tab_to_path(st, t, t->path);
        return;
    }
    GtkFileDialog *dlg = gtk_file_dialog_new();
    gtk_file_dialog_set_title(dlg, "Сохранить файл");
    gtk_file_dialog_save(dlg, GTK_WINDOW(st->win), NULL, on_save_as_done, st);
    g_object_unref(dlg);
}

static void on_open_done(GObject *src, GAsyncResult *res, gpointer d) {
    TextApp *st = d;
    GFile *f = gtk_file_dialog_open_finish(GTK_FILE_DIALOG(src), res, NULL);
    if (f) {
        char *p = g_file_get_path(f);
        if (p) { open_file_path(st, p); g_free(p); }
        g_object_unref(f);
    }
}

static void on_new_btn(GtkButton *b, gpointer d) { (void)b; add_tab(d, NULL, ""); }
static void on_open_btn(GtkButton *b, gpointer d) {
    (void)b;
    TextApp *st = d;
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
    if (!t || !q || !*q) return;
    GtkTextIter cur, m_start, m_end;
    gtk_text_buffer_get_iter_at_mark(t->buf, &cur, gtk_text_buffer_get_insert(t->buf));
    if (!gtk_text_iter_forward_search(&cur, q, GTK_TEXT_SEARCH_CASE_INSENSITIVE,
            &m_start, &m_end, NULL)) {
        gtk_text_buffer_get_start_iter(t->buf, &cur);
        if (!gtk_text_iter_forward_search(&cur, q, GTK_TEXT_SEARCH_CASE_INSENSITIVE,
                &m_start, &m_end, NULL))
            return;
    }
    gtk_text_buffer_select_range(t->buf, &m_end, &m_start);
    gtk_text_view_scroll_to_iter(GTK_TEXT_VIEW(t->view), &m_start, 0.15, FALSE, 0, 0);
}

static void on_replace_one(GtkButton *b, gpointer d) {
    (void)b;
    TextApp *st = d;
    TextTab *t = current_tab(st);
    if (!t) return;
    GtkTextIter s, e;
    if (gtk_text_buffer_get_selection_bounds(t->buf, &s, &e)) {
        const char *rep = gtk_editable_get_text(GTK_EDITABLE(st->replace_entry));
        gtk_text_buffer_begin_user_action(t->buf);
        gtk_text_buffer_delete(t->buf, &s, &e);
        gtk_text_buffer_insert(t->buf, &s, rep ? rep : "", -1);
        gtk_text_buffer_end_user_action(t->buf);
    }
    on_find_next(NULL, st);
}

static gboolean on_key(GtkEventControllerKey *c, guint keyval, guint kc,
    GdkModifierType mod, gpointer d) {
    (void)c; (void)kc;
    TextApp *st = d;
    gboolean ctrl = (mod & GDK_CONTROL_MASK) != 0;
    gboolean shift = (mod & GDK_SHIFT_MASK) != 0;
    if (ctrl && keyval == GDK_KEY_n) { add_tab(st, NULL, ""); return TRUE; }
    if (ctrl && keyval == GDK_KEY_o) { on_open_btn(NULL, st); return TRUE; }
    if (ctrl && keyval == GDK_KEY_s) { save_current(st, shift); return TRUE; }
    if (ctrl && keyval == GDK_KEY_f) {
        gboolean vis = !gtk_widget_get_visible(st->find_bar);
        gtk_widget_set_visible(st->find_bar, vis);
        if (vis) gtk_widget_grab_focus(st->find_entry);
        return TRUE;
    }
    if (keyval == GDK_KEY_Escape && gtk_widget_get_visible(st->find_bar)) {
        gtk_widget_set_visible(st->find_bar, FALSE);
        return TRUE;
    }
    return FALSE;
}

static void on_win_min(GtkButton *b, gpointer w) { (void)b; gtk_window_minimize(GTK_WINDOW(w)); }
static void on_win_max(GtkButton *b, gpointer w) {
    (void)b;
    if (gtk_window_is_maximized(GTK_WINDOW(w))) gtk_window_unmaximize(GTK_WINDOW(w));
    else gtk_window_maximize(GTK_WINDOW(w));
}
static void on_win_close(GtkButton *b, gpointer w) { (void)b; gtk_window_close(GTK_WINDOW(w)); }

static void ensure_window(GtkApplication *app, TextApp *st) {
    if (st->win) return;
    st->app = app;
    st->tabs = g_ptr_array_new();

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
    gtk_widget_add_css_class(st->win, "pt-win");
    gtk_window_set_title(GTK_WINDOW(st->win), "Текстовый редактор — Plume");
    gtk_window_set_default_size(GTK_WINDOW(st->win), 900, 620);

    GtkWidget *hb = gtk_header_bar_new();
    gtk_header_bar_set_show_title_buttons(GTK_HEADER_BAR(hb), FALSE);
    gtk_header_bar_set_title_widget(GTK_HEADER_BAR(hb), gtk_label_new("Редактор Plume"));

    GtkWidget *b_new  = gtk_button_new_with_label("Новый");
    GtkWidget *b_open = gtk_button_new_with_label("Открыть…");
    GtkWidget *b_save = gtk_button_new_with_label("Сохранить");
    gtk_widget_add_css_class(b_new, "pt-btn");
    gtk_widget_add_css_class(b_open, "pt-btn");
    gtk_widget_add_css_class(b_save, "pt-primary");
    g_signal_connect(b_new,  "clicked", G_CALLBACK(on_new_btn), st);
    g_signal_connect(b_open, "clicked", G_CALLBACK(on_open_btn), st);
    g_signal_connect(b_save, "clicked", G_CALLBACK(on_save_btn), st);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), b_new);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), b_open);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), b_save);

    GtkWidget *w_close = gtk_button_new_from_icon_name("window-close-symbolic");
    GtkWidget *w_max   = gtk_button_new_from_icon_name("window-maximize-symbolic");
    GtkWidget *w_min   = gtk_button_new_from_icon_name("window-minimize-symbolic");
    gtk_widget_add_css_class(w_close, "pt-wbtn");
    gtk_widget_add_css_class(w_close, "pt-close");
    gtk_widget_add_css_class(w_max, "pt-wbtn");
    gtk_widget_add_css_class(w_min, "pt-wbtn");
    g_signal_connect(w_close, "clicked", G_CALLBACK(on_win_close), st->win);
    g_signal_connect(w_max,   "clicked", G_CALLBACK(on_win_max),   st->win);
    g_signal_connect(w_min,   "clicked", G_CALLBACK(on_win_min),   st->win);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_close);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_max);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_min);
    gtk_window_set_titlebar(GTK_WINDOW(st->win), hb);

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    st->find_bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    gtk_widget_add_css_class(st->find_bar, "pt-findbar");
    gtk_widget_set_visible(st->find_bar, FALSE);
    st->find_entry = gtk_entry_new();
    gtk_widget_add_css_class(st->find_entry, "pt-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(st->find_entry), "Найти…");
    st->replace_entry = gtk_entry_new();
    gtk_widget_add_css_class(st->replace_entry, "pt-entry");
    gtk_entry_set_placeholder_text(GTK_ENTRY(st->replace_entry), "Заменить на…");
    GtkWidget *b_find = gtk_button_new_with_label("Далее");
    GtkWidget *b_rep  = gtk_button_new_with_label("Заменить");
    gtk_widget_add_css_class(b_find, "pt-btn");
    gtk_widget_add_css_class(b_rep, "pt-btn");
    g_signal_connect(b_find, "clicked", G_CALLBACK(on_find_next), st);
    g_signal_connect(b_rep,  "clicked", G_CALLBACK(on_replace_one), st);
    gtk_box_append(GTK_BOX(st->find_bar), st->find_entry);
    gtk_box_append(GTK_BOX(st->find_bar), st->replace_entry);
    gtk_box_append(GTK_BOX(st->find_bar), b_find);
    gtk_box_append(GTK_BOX(st->find_bar), b_rep);

    st->notebook = gtk_notebook_new();
    gtk_widget_set_vexpand(st->notebook, TRUE);
    gtk_notebook_set_scrollable(GTK_NOTEBOOK(st->notebook), TRUE);

    GtkWidget *sbar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_add_css_class(sbar, "pt-status");
    st->status_lbl = gtk_label_new("Готов");
    gtk_label_set_xalign(GTK_LABEL(st->status_lbl), 0.0f);
    gtk_box_append(GTK_BOX(sbar), st->status_lbl);

    gtk_box_append(GTK_BOX(root), st->find_bar);
    gtk_box_append(GTK_BOX(root), st->notebook);
    gtk_box_append(GTK_BOX(root), sbar);
    gtk_window_set_child(GTK_WINDOW(st->win), root);

    GtkEventController *keys = gtk_event_controller_key_new();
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
    for (int i = 0; i < n_files; i++) {
        char *p = g_file_get_path(files[i]);
        if (p) { open_file_path(st, p); g_free(p); }
    }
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
    if (st.theme_mon) g_object_unref(st.theme_mon);
    if (st.css) g_object_unref(st.css);
    g_object_unref(app);
    return res;
}
