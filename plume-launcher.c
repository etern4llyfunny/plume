#define _GNU_SOURCE
#include <gtk/gtk.h>
#include "plume-popup.h"
#include <gio/gdesktopappinfo.h>
#include <gio/gio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    GAppInfoMonitor *apps_monitor;
    gboolean apps_changed;
    GtkWidget *favorites;
    GtkWidget *favorite_row;
    GtkWidget *section;
    GtkWidget *message;
    GtkWidget *win;
    GtkWidget *card;
    GtkWidget *entry;
    GtkWidget *scroll;
    GtkWidget *list;
    gboolean daemon_mode;
    gboolean search_descriptions;
    gboolean search_commands;
} State;

typedef struct {
    GAppInfo *app;
    GtkWidget *pin;
    char *name;
    char *sort_key;
    char *keywords;
    char *description;
    char *command;
    int rank;
} AppRow;

static void free_row(gpointer data) {
    AppRow *item = data;
    g_object_unref(item->app);
    g_free(item->name);
    g_free(item->sort_key);
    g_free(item->keywords);
    g_free(item->description);
    g_free(item->command);
    g_free(item);
}

static AppRow *get_row(gpointer row) {
    return g_object_get_data(G_OBJECT(row), "app-row");
}

static int compare_rows(GtkListBoxRow *a, GtkListBoxRow *b, gpointer data) {
    (void)data;
    AppRow *left = get_row(a), *right = get_row(b);
    if (left->rank != right->rank) return left->rank < right->rank ? -1 : 1;
    return strcmp(left->sort_key, right->sort_key);
}

static gboolean filter_row(GtkListBoxRow *row, gpointer data) {
    (void)data;
    return get_row(row)->rank >= 0;
}

static int rank_row(State *st, AppRow *item, const char *query, char **words) {
    if (!*query || g_str_equal(item->name, query)) return 0;
    if (g_str_has_prefix(item->name, query)) return 1;
    if (strstr(item->name, query)) return 2;
    int rank = 3;
    for (guint i = 0; words[i]; i++) {
        const char *term = words[i];
        if (!*term || strstr(item->name, term) || strstr(item->keywords, term)) continue;
        if (st->search_descriptions && strstr(item->description, term))
            rank = MAX(rank, 4);
        else if (st->search_commands && strstr(item->command, term))
            rank = 5;
        else
            return -1;
    }
    return rank;
}

static void load_search_prefs(State *st) {
    st->search_descriptions = TRUE;
    st->search_commands = FALSE;
    char *path = g_build_filename(
        g_get_user_config_dir(), "plume", "search.ini", NULL);
    GKeyFile *key = g_key_file_new();
    if (g_key_file_load_from_file(key, path, G_KEY_FILE_NONE, NULL)) {
        GError *error = NULL;
        gboolean value = g_key_file_get_boolean(
            key, "Search", "descriptions", &error);
        if (!error) st->search_descriptions = value;
        g_clear_error(&error);
        value = g_key_file_get_boolean(key, "Search", "commands", &error);
        if (!error) st->search_commands = value;
        g_clear_error(&error);
    }
    g_key_file_unref(key);
    g_free(path);
}

static void select_first_visible(State *st) {
    for (GtkWidget *w = gtk_widget_get_first_child(st->list); w; w = gtk_widget_get_next_sibling(w)) {
        if (GTK_IS_LIST_BOX_ROW(w) && gtk_widget_get_child_visible(w)) {
            gtk_list_box_select_row(GTK_LIST_BOX(st->list), GTK_LIST_BOX_ROW(w));
            return;
        }
    }
    gtk_list_box_unselect_all(GTK_LIST_BOX(st->list));
}

static void reload_apps(State *st);
static void update_pins(gpointer data);
static void on_search_changed(GtkEditable *ed, gpointer user_data);

static void show_launcher(State *st) {
    load_search_prefs(st);
    if (st->apps_changed) reload_apps(st);
    plume_popup_place(st->card, PLUME_APPS);
    gtk_editable_set_text(GTK_EDITABLE(st->entry), "");
    on_search_changed(GTK_EDITABLE(st->entry), st);
    gtk_widget_set_visible(st->message, FALSE);

    gtk_widget_set_visible(st->win, TRUE);
    gtk_widget_grab_focus(st->entry);
}

static void show_error(State *st, GError *error) {
    gtk_label_set_text(GTK_LABEL(st->message), error->message);
    gtk_widget_set_visible(st->message, TRUE);
}

static void launch(State *st, GAppInfo *info) {
    g_autoptr(GError) error = NULL;
    g_autoptr(GdkAppLaunchContext) context =
        gdk_display_get_app_launch_context(gdk_display_get_default());
    if (g_app_info_launch(info, NULL, G_APP_LAUNCH_CONTEXT(context), &error))
        gtk_window_close(GTK_WINDOW(st->win));
    else
        show_error(st, error);
}

static void launch_row(State *st, GtkListBoxRow *row) {
    if (row && gtk_widget_get_child_visible(GTK_WIDGET(row)))
        launch(st, get_row(row)->app);
}

static void favorite_clicked(GtkButton *button, gpointer data) {
    launch(data, g_object_get_data(G_OBJECT(button), "favorite"));
}

static GtkWidget *app_icon(GAppInfo *app, int size) {
    GIcon *icon = g_app_info_get_icon(app);
    GtkWidget *image = icon ? gtk_image_new_from_gicon(icon)
        : gtk_image_new_from_icon_name("application-x-executable-symbolic");
    gtk_image_set_pixel_size(GTK_IMAGE(image), size);
    return image;
}

static void update_pins(gpointer data) {
    State *st = data;
    g_autoptr(GPtrArray) pins = plume_read_pins();
    for (GtkWidget *row = gtk_widget_get_first_child(st->list); row;
         row = gtk_widget_get_next_sibling(row)) {
        AppRow *item = get_row(row);
        if (!item || !item->pin) continue;
        const char *id = g_app_info_get_id(item->app);
        gboolean pinned = g_ptr_array_find_with_equal_func(pins, id, g_str_equal, NULL);
        gtk_button_set_icon_name(GTK_BUTTON(item->pin),
            pinned ? "starred-symbolic" : "non-starred-symbolic");
        const char *hint = pinned ? "Открепить от дока" : "Закрепить в доке";
        gtk_widget_set_tooltip_text(item->pin, hint);
        gtk_accessible_update_property(GTK_ACCESSIBLE(item->pin),
            GTK_ACCESSIBLE_PROPERTY_LABEL, hint, -1);
        if (pinned) gtk_widget_add_css_class(item->pin, "pinned");
        else gtk_widget_remove_css_class(item->pin, "pinned");
    }
    GtkWidget *child;
    while ((child = gtk_widget_get_first_child(st->favorite_row)))
        gtk_box_remove(GTK_BOX(st->favorite_row), child);
    for (guint i = 0; i < pins->len; i++) {
        GDesktopAppInfo *info = g_desktop_app_info_new(pins->pdata[i]);
        if (!info) continue;
        GAppInfo *app = G_APP_INFO(info);
        GtkWidget *button = gtk_button_new();
        gtk_widget_add_css_class(button, "favorite");
        const char *name = g_app_info_get_display_name(app);
        gtk_widget_set_tooltip_text(button, name);
        GtkWidget *content = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
        gtk_box_append(GTK_BOX(content), app_icon(app, 32));
        g_autofree char *short_name = g_strdup(name);
        if (g_str_has_prefix(pins->pdata[i], "plume-") && g_str_has_suffix(name, " Plume"))
            short_name[strlen(name) - strlen(" Plume")] = '\0';
        GtkWidget *label = gtk_label_new(short_name);
        gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_END);
        gtk_label_set_max_width_chars(GTK_LABEL(label), 1);
        gtk_box_append(GTK_BOX(content), label);
        gtk_button_set_child(GTK_BUTTON(button), content);
        gtk_accessible_update_property(GTK_ACCESSIBLE(button),
            GTK_ACCESSIBLE_PROPERTY_LABEL, g_app_info_get_display_name(app), -1);
        g_object_set_data_full(G_OBJECT(button), "favorite", info, g_object_unref);
        g_signal_connect(button, "clicked", G_CALLBACK(favorite_clicked), st);
        gtk_box_append(GTK_BOX(st->favorite_row), button);
    }
    gtk_widget_set_visible(st->favorites, gtk_widget_get_first_child(st->favorite_row) &&
        !*gtk_editable_get_text(GTK_EDITABLE(st->entry)));
}

static void on_pin_clicked(GtkButton *btn, gpointer user_data) {
    const char *id = g_object_get_data(G_OBJECT(btn), "desktop-id");
    g_autoptr(GError) error = NULL;
    if (id && !plume_toggle_pin(id, &error)) show_error(user_data, error);
}

static void on_row_activated(GtkListBox *box, GtkListBoxRow *row, gpointer user_data) {
    (void)box;
    launch_row(user_data, row);
}

static void on_search_changed(GtkEditable *ed, gpointer user_data) {
    State *st = user_data;
    g_autofree char *query = g_utf8_casefold(gtk_editable_get_text(ed), -1);
    g_strstrip(query);
    g_auto(GStrv) words = g_strsplit_set(query, " \t", -1);
    for (GtkWidget *row = gtk_widget_get_first_child(st->list); row;
         row = gtk_widget_get_next_sibling(row)) {
        AppRow *item = get_row(row);
        if (item) item->rank = rank_row(st, item, query, words);
    }
    gtk_list_box_invalidate_sort(GTK_LIST_BOX(st->list));
    gtk_list_box_invalidate_filter(GTK_LIST_BOX(st->list));
    select_first_visible(st);
    gtk_adjustment_set_value(gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(st->scroll)), 0);
    gtk_widget_set_visible(st->favorites, !*query && gtk_widget_get_first_child(st->favorite_row));
    gtk_widget_set_visible(st->message, FALSE);
    gtk_label_set_text(GTK_LABEL(st->section), *query ? "Результаты поиска" : "Все приложения");
}

static void move_selection(State *st, int dir) {
    GtkListBoxRow *cur = gtk_list_box_get_selected_row(GTK_LIST_BOX(st->list));
    GtkWidget *w = cur ? GTK_WIDGET(cur) : NULL;
    while (w) {
        w = (dir > 0) ? gtk_widget_get_next_sibling(w) : gtk_widget_get_prev_sibling(w);
        if (w && GTK_IS_LIST_BOX_ROW(w) && gtk_widget_get_child_visible(w)) {
            gtk_list_box_select_row(GTK_LIST_BOX(st->list), GTK_LIST_BOX_ROW(w));
            graphene_rect_t rect;
            if (gtk_widget_compute_bounds(w, st->list, &rect)) {
                GtkAdjustment *adj = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(st->scroll));
                gtk_adjustment_clamp_page(adj, rect.origin.y, rect.origin.y + rect.size.height);
            }
            gtk_entry_grab_focus_without_selecting(GTK_ENTRY(st->entry));
            return;
        }
    }
    if (!cur) select_first_visible(st);
}

static gboolean on_key_pressed(GtkEventControllerKey *ctrl, guint keyval, guint keycode,
                               GdkModifierType mods, gpointer user_data) {
    (void)ctrl; (void)keycode; (void)mods;
    State *st = user_data;
    GtkWidget *focus = gtk_window_get_focus(GTK_WINDOW(st->win));
    if (focus && GTK_IS_BUTTON(focus)) return FALSE;
    if (keyval == GDK_KEY_Down) {
        move_selection(st, 1);
        return TRUE;
    }
    if (keyval == GDK_KEY_Up) {
        move_selection(st, -1);
        return TRUE;
    }
    if (keyval == GDK_KEY_Return || keyval == GDK_KEY_KP_Enter) {
        GtkListBoxRow *row = gtk_list_box_get_selected_row(GTK_LIST_BOX(st->list));
        launch_row(st, row);
        return TRUE;
    }
    return FALSE;
}

static char *fold(const char *text) {
    return g_utf8_casefold(text ? text : "", -1);
}

static void reload_apps(State *st) {
    gtk_list_box_remove_all(GTK_LIST_BOX(st->list));
    GList *apps = g_app_info_get_all();
    for (GList *l = apps; l; l = l->next) {
        GAppInfo *info = G_APP_INFO(l->data);
        const char *name = g_app_info_get_display_name(info);
        if (!g_app_info_should_show(info) || !name || !*name) continue;

        AppRow *item = g_new0(AppRow, 1);
        item->app = g_object_ref(info);
        item->name = fold(name);
        item->sort_key = g_utf8_collate_key(item->name, -1);
        item->description = fold(g_app_info_get_description(info));
        item->command = fold(g_app_info_get_commandline(info));
        const char *const *keywords = G_IS_DESKTOP_APP_INFO(info)
            ? g_desktop_app_info_get_keywords(G_DESKTOP_APP_INFO(info)) : NULL;
        g_autofree char *joined = keywords ? g_strjoinv(" ", (char **)keywords) : NULL;
        item->keywords = fold(joined);

        GtkWidget *row_box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
        gtk_box_append(GTK_BOX(row_box), app_icon(info, 24));
        GtkWidget *label = plume_label(name, NULL);
        gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_END);
        gtk_widget_set_hexpand(label, TRUE);
        gtk_box_append(GTK_BOX(row_box), label);
        const char *id = g_app_info_get_id(info);
        if (id && *id) {
            item->pin = plume_icon_button("non-starred-symbolic", "Закрепить в доке");
            gtk_widget_add_css_class(item->pin, "pin");
            g_object_set_data_full(G_OBJECT(item->pin), "desktop-id", g_strdup(id), g_free);
            g_signal_connect(item->pin, "clicked", G_CALLBACK(on_pin_clicked), st);
            gtk_box_append(GTK_BOX(row_box), item->pin);
        }

        GtkWidget *row = gtk_list_box_row_new();
        gtk_list_box_row_set_child(GTK_LIST_BOX_ROW(row), row_box);
        g_object_set_data_full(G_OBJECT(row), "app-row", item, free_row);
        if (*item->description) gtk_widget_set_tooltip_text(row, g_app_info_get_description(info));
        gtk_list_box_append(GTK_LIST_BOX(st->list), row);
    }
    g_list_free_full(apps, g_object_unref);
    update_pins(st);
    st->apps_changed = FALSE;
}

static void apps_changed(GAppInfoMonitor *monitor, gpointer data) {
    (void)monitor;
    State *st = data;
    st->apps_changed = TRUE;
    if (gtk_widget_get_visible(st->win)) {
        reload_apps(st);
        on_search_changed(GTK_EDITABLE(st->entry), st);
    }
}

static void on_activate(GtkApplication *app, gpointer user_data) {
    State *st = user_data;
    if (st->win) {
        if (gtk_widget_get_visible(st->win))
            gtk_window_close(GTK_WINDOW(st->win));
        else
            show_launcher(st);
        return;
    }

    if (st->daemon_mode) {
        g_application_hold(G_APPLICATION(app));
    }

    plume_style_install(app);
    st->win = gtk_application_window_new(app);
    st->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(st->card, "launcher");
    plume_popup_init(st->win, st->card, "plume-launcher");
    gtk_window_set_hide_on_close(GTK_WINDOW(st->win), st->daemon_mode);

    st->entry = gtk_entry_new();
    gtk_widget_add_css_class(st->entry, "plume-search");
    gtk_entry_set_placeholder_text(GTK_ENTRY(st->entry), "Поиск приложений");
    g_signal_connect(st->entry, "changed", G_CALLBACK(on_search_changed), st);
    gtk_entry_set_icon_from_icon_name(GTK_ENTRY(st->entry), GTK_ENTRY_ICON_PRIMARY, "system-search-symbolic");
    gtk_box_append(GTK_BOX(st->card), st->entry);

    st->favorites = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_box_append(GTK_BOX(st->favorites), plume_label("Закреплено в доке", "section-label"));
    GtkWidget *pins = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(pins), GTK_POLICY_AUTOMATIC, GTK_POLICY_NEVER);
    st->favorite_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(pins), st->favorite_row);
    gtk_box_append(GTK_BOX(st->favorites), pins);
    gtk_box_append(GTK_BOX(st->card), st->favorites);

    st->message = plume_label("", "error");
    gtk_label_set_wrap(GTK_LABEL(st->message), TRUE);
    gtk_box_append(GTK_BOX(st->card), st->message);
    GtkWidget *results = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_box_append(GTK_BOX(st->card), results);
    st->section = plume_label("Все приложения", "section-label");
    gtk_box_append(GTK_BOX(results), st->section);

    st->scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(st->scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_widget_set_vexpand(st->scroll, TRUE);
    /* Two to seven complete rows, including the pin button. */
    const int row_height = 40;
    gtk_scrolled_window_set_min_content_height(GTK_SCROLLED_WINDOW(st->scroll), 2 * row_height);
    gtk_scrolled_window_set_max_content_height(GTK_SCROLLED_WINDOW(st->scroll), 7 * row_height);
    gtk_scrolled_window_set_propagate_natural_height(GTK_SCROLLED_WINDOW(st->scroll), TRUE);
    gtk_box_append(GTK_BOX(results), st->scroll);

    st->list = gtk_list_box_new();
    gtk_widget_add_css_class(st->list, "plume-list");
    gtk_list_box_set_selection_mode(GTK_LIST_BOX(st->list), GTK_SELECTION_SINGLE);
    gtk_list_box_set_activate_on_single_click(GTK_LIST_BOX(st->list), TRUE);
    gtk_list_box_set_filter_func(GTK_LIST_BOX(st->list), filter_row, st, NULL);
    g_signal_connect(st->list, "row-activated", G_CALLBACK(on_row_activated), st);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(st->scroll), st->list);

    gtk_list_box_set_sort_func(GTK_LIST_BOX(st->list), compare_rows, st, NULL);
    GtkWidget *empty = plume_label("Приложений не найдено", "plume-muted");
    gtk_label_set_xalign(GTK_LABEL(empty), 0.5);
    gtk_list_box_set_placeholder(GTK_LIST_BOX(st->list), empty);
    reload_apps(st);
    plume_watch(G_OBJECT(st->win), "pinned", update_pins, st);
    st->apps_monitor = g_app_info_monitor_get();
    g_signal_connect(st->apps_monitor, "changed", G_CALLBACK(apps_changed), st);

    GtkEventController *key_ctrl = gtk_event_controller_key_new();
    gtk_event_controller_set_propagation_phase(key_ctrl, GTK_PHASE_CAPTURE);
    g_signal_connect(key_ctrl, "key-pressed", G_CALLBACK(on_key_pressed), st);
    gtk_widget_add_controller(st->win, key_ctrl);

    if (!st->daemon_mode) {
        show_launcher(st);
    }
}

int main(int argc, char **argv) {
    gboolean daemon_mode = (argc > 1 && strcmp(argv[1], "--daemon") == 0);
    State st = { .daemon_mode = daemon_mode };
    GtkApplication *app = gtk_application_new("org.plume.Launcher", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int status = g_application_run(G_APPLICATION(app), 1, argv);
    g_clear_object(&st.apps_monitor);
    g_object_unref(app);
    return status;
}
