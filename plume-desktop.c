#include "plume-ui.h"
#include <gtk4-layer-shell.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    GtkWidget *win;
    GtkWidget *pop;
    GtkWidget *picture;
    GtkWidget *icons;
} DesktopState;

typedef struct {
    GtkApplication *app;
    GListModel *monitors;
    GPtrArray *outputs;
    GtkDirectoryList *files;
    GdkTexture *background;
    char *path;
    gboolean icons;
    guint pending;
} Desktop;

static void on_menu_cmd(GtkButton *btn, gpointer data) {
    DesktopState *st = data;
    const char *cmd = g_object_get_data(G_OBJECT(btn), "cmd");
    if (st->pop) gtk_popover_popdown(GTK_POPOVER(st->pop));
    const char *arg = g_object_get_data(G_OBJECT(btn), "arg");
    if (cmd) plume_start(cmd, arg);
}

static void add_item(GtkWidget *box, const char *icon, const char *label,
    const char *cmd, const char *arg, const char *hint, DesktopState *st) {
    GtkWidget *b = plume_action(icon, label, hint);
    g_object_set_data(G_OBJECT(b), "arg", (gpointer)arg);
    g_object_set_data(G_OBJECT(b), "cmd", (gpointer)cmd);
    g_signal_connect(b, "clicked", G_CALLBACK(on_menu_cmd), st);
    gtk_box_append(GTK_BOX(box), b);
}

static void on_right_click(GtkGestureClick *g, int n, double x, double y, gpointer data) {
    (void)g; (void)n;
    DesktopState *st = data;
    if (!st->pop) {
        st->pop = gtk_popover_new();
        gtk_widget_add_css_class(st->pop, "plume-dmenu");
        gtk_widget_set_parent(st->pop, gtk_window_get_child(GTK_WINDOW(st->win)));
        gtk_popover_set_has_arrow(GTK_POPOVER(st->pop), FALSE);

        GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 3);
        add_item(box, "folder-symbolic", "Файлы", "plume-files", NULL, "Super+E", st);
        add_item(box, "utilities-terminal-symbolic", "Терминал Plume", "plume-terminal", NULL, "Super+↵", st);
        add_item(box, "camera-photo-symbolic", "Снимок экрана", "plume-screenshot-ui", NULL, "Print", st);
        gtk_box_append(GTK_BOX(box), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));
        add_item(box, "preferences-desktop-wallpaper-symbolic", "Изменить фон…",
            "plume-settings", "--page=appearance", NULL, st);
        add_item(box, "video-display-symbolic", "Дисплеи…",
            "plume-settings", "--page=displays", NULL, st);
        add_item(box, "preferences-system-symbolic", "Настройки",
            "plume-settings", NULL, "Super+I", st);
        gtk_popover_set_child(GTK_POPOVER(st->pop), box);
    }
    GdkRectangle rect = { (int)x, (int)y, 1, 1 };
    gtk_popover_set_pointing_to(GTK_POPOVER(st->pop), &rect);
    gtk_popover_popup(GTK_POPOVER(st->pop));
}

static void open_item(GtkButton *button, gpointer data) {
    (void)data;
    GFile *file = g_object_get_data(G_OBJECT(button), "file");
    g_autofree char *uri = g_file_get_uri(file);
    if (g_object_get_data(G_OBJECT(button), "directory"))
        plume_start("plume-files", uri);
    else
        g_app_info_launch_default_for_uri_async(uri, NULL, NULL, NULL, NULL);
}

static void add_icon(DesktopState *output, GFile *file, const char *name, GIcon *icon,
    gboolean directory) {
    GtkWidget *button = gtk_button_new();
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 5);
    GtkWidget *image = gtk_image_new_from_gicon(icon);
    gtk_image_set_pixel_size(GTK_IMAGE(image), 42);
    GtkWidget *label = gtk_label_new(name);
    gtk_label_set_max_width_chars(GTK_LABEL(label), 12);
    gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_MIDDLE);
    gtk_box_append(GTK_BOX(box), image);
    gtk_box_append(GTK_BOX(box), label);
    gtk_button_set_child(GTK_BUTTON(button), box);
    gtk_widget_add_css_class(button, "desktop-item");
    gtk_widget_set_tooltip_text(button, name);
    g_object_set_data_full(G_OBJECT(button), "file", g_object_ref(file), g_object_unref);
    g_object_set_data(G_OBJECT(button), "directory", GINT_TO_POINTER(directory));
    g_signal_connect(button, "clicked", G_CALLBACK(open_item), NULL);
    gtk_flow_box_append(GTK_FLOW_BOX(output->icons), button);
}

static gboolean refresh_icons(gpointer data) {
    Desktop *desktop = data;
    desktop->pending = 0;
    if (!desktop->outputs->len) return G_SOURCE_REMOVE;
    DesktopState *first = desktop->outputs->pdata[0];
    gtk_flow_box_remove_all(GTK_FLOW_BOX(first->icons));
    if (!desktop->icons) return G_SOURCE_REMOVE;
    g_autoptr(GFile) home = g_file_new_for_path(g_get_home_dir());
    g_autoptr(GFile) trash = g_file_new_for_uri("trash:///");
    g_autoptr(GIcon) home_icon = g_themed_icon_new("user-home");
    g_autoptr(GIcon) trash_icon = g_themed_icon_new("user-trash");
    add_icon(first, home, "Домой", home_icon, TRUE);
    add_icon(first, trash, "Корзина", trash_icon, TRUE);
    GListModel *files = G_LIST_MODEL(desktop->files);
    for (guint i = 0; i < g_list_model_get_n_items(files); i++) {
        g_autoptr(GFileInfo) info = g_list_model_get_item(files, i);
        if (g_file_info_get_is_hidden(info) || g_file_info_get_is_backup(info)) continue;
        GFile *file = G_FILE(g_file_info_get_attribute_object(info, "standard::file"));
        GIcon *icon = g_file_info_get_icon(info);
        if (file && icon) add_icon(first, file, g_file_info_get_display_name(info), icon,
            g_file_info_get_file_type(info) == G_FILE_TYPE_DIRECTORY);
    }
    return G_SOURCE_REMOVE;
}

static void directory_changed(GListModel *model, guint pos, guint removed, guint added, gpointer data) {
    (void)model; (void)pos; (void)removed; (void)added;
    Desktop *desktop = data;
    if (!desktop->pending)
        desktop->pending = g_timeout_add(80, refresh_icons, desktop);
}

static void position_icons(gpointer data) {
    Desktop *desktop = data;
    if (!desktop->outputs->len) return;
    DesktopState *output = desktop->outputs->pdata[0];
    PlumeEdge panel = plume_panel_edge();
    g_autofree char *scale = plume_pref("panel.ini", "scale", "100");
    int percent = CLAMP(atoi(scale), 75, 150);
    int top = panel == PLUME_TOP ? 40 * percent / 100 : panel == PLUME_BOTTOM ? 70 : 0;
    int bottom = panel == PLUME_BOTTOM ? 40 * percent / 100 : panel == PLUME_TOP ? 70 : 0;
    int left = panel == PLUME_LEFT ? 48 * percent / 100 : panel == PLUME_RIGHT ? 70 : 0;
    gtk_widget_set_margin_start(output->icons, 12 + left);
    gtk_widget_set_margin_top(output->icons, 12 + top);
    gtk_widget_set_margin_bottom(output->icons, 12 + bottom);
}

static void update_icons(gpointer data) {
    Desktop *desktop = data;
    g_autofree char *pref = plume_pref("desktop.ini", "show_icons", "false");
    desktop->icons = g_str_equal(pref, "true");
    const char *path = g_get_user_special_dir(G_USER_DIRECTORY_DESKTOP);
    g_autoptr(GFile) folder = NULL;
    if (desktop->icons && path && g_strcmp0(path, g_get_home_dir()) != 0)
        folder = g_file_new_for_path(path);
    gtk_directory_list_set_file(desktop->files, folder);
    directory_changed(NULL, 0, 0, 0, desktop);
}

static void paint(Desktop *desktop) {
    for (guint i = 0; i < desktop->outputs->len; i++) {
        DesktopState *output = desktop->outputs->pdata[i];
        gtk_picture_set_paintable(GTK_PICTURE(output->picture), GDK_PAINTABLE(desktop->background));
    }
}

static void decode(GTask *task, gpointer source, gpointer data, GCancellable *cancel) {
    (void)source; (void)cancel;
    GError *error = NULL;
    g_autoptr(GdkPixbuf) image = plume_load_image(data, &error);
    GdkTexture *texture = plume_texture_from_pixbuf(image);
    if (texture) g_task_return_pointer(task, texture, g_object_unref);
    else g_task_return_error(task, error);
}

static void load_background(Desktop *desktop, char *path);

static void loaded(GObject *object, GAsyncResult *result, gpointer data) {
    (void)object;
    Desktop *desktop = data;
    GTask *task = G_TASK(result);
    if (g_strcmp0(desktop->path, g_task_get_task_data(task)) != 0) return;
    g_autoptr(GError) error = NULL;
    g_autoptr(GdkTexture) texture = g_task_propagate_pointer(task, &error);
    if (!texture) {
        g_warning("Обои: %s", error->message);
        load_background(desktop, plume_default_wallpaper(plume_theme().light));
        return;
    }
    g_set_object(&desktop->background, texture);
    paint(desktop);
}

static void load_background(Desktop *desktop, char *path) {
    if (g_strcmp0(path, desktop->path) == 0) {
        g_free(path);
        return;
    }
    g_free(desktop->path);
    desktop->path = path;
    g_autoptr(GTask) task = g_task_new(NULL, NULL, loaded, desktop);
    g_task_set_task_data(task, g_strdup(path), g_free);
    g_task_run_in_thread(task, decode);
}

static void update_wallpaper(gpointer data) {
    Desktop *desktop = data;
    g_autofree char *pref = g_build_filename(g_get_user_config_dir(), "plume", "wallpaper", NULL);
    g_autofree char *path = NULL;
    if (g_file_get_contents(pref, &path, NULL, NULL)) g_strstrip(path);
    if (!path || !g_file_test(path, G_FILE_TEST_IS_REGULAR)) {
        g_free(path);
        path = plume_default_wallpaper(plume_theme().light);
    }
    load_background(desktop, g_steal_pointer(&path));
}

static void free_output(gpointer data) {
    DesktopState *st = data;
    if (st->pop) gtk_widget_unparent(st->pop);
    gtk_window_destroy(GTK_WINDOW(st->win));
    g_free(st);
}

static void add_output(Desktop *desktop, GdkMonitor *monitor) {
    GtkApplication *app = desktop->app;
    DesktopState *st = g_new0(DesktopState, 1);
    g_ptr_array_add(desktop->outputs, st);
    st->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(st->win, "plume-desktop-bg");
    gtk_window_set_decorated(GTK_WINDOW(st->win), FALSE);
    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(GTK_WINDOW(st->win));
        gtk_layer_set_monitor(GTK_WINDOW(st->win), monitor);
        gtk_layer_set_layer(GTK_WINDOW(st->win), GTK_LAYER_SHELL_LAYER_BACKGROUND);
        gtk_layer_set_namespace(GTK_WINDOW(st->win), "plume-desktop");
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_TOP, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_LEFT, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(st->win), GTK_LAYER_SHELL_EDGE_RIGHT, TRUE);
        gtk_layer_set_exclusive_zone(GTK_WINDOW(st->win), -1);
        gtk_layer_set_keyboard_mode(GTK_WINDOW(st->win), GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    }

    GtkWidget *area = gtk_overlay_new();
    gtk_window_set_child(GTK_WINDOW(st->win), area);
    st->picture = gtk_picture_new();
    gtk_picture_set_can_shrink(GTK_PICTURE(st->picture), TRUE);
    gtk_picture_set_content_fit(GTK_PICTURE(st->picture), GTK_CONTENT_FIT_COVER);
    gtk_overlay_set_child(GTK_OVERLAY(area), st->picture);

    st->icons = gtk_flow_box_new();
    gtk_flow_box_set_selection_mode(GTK_FLOW_BOX(st->icons), GTK_SELECTION_NONE);
    gtk_orientable_set_orientation(GTK_ORIENTABLE(st->icons), GTK_ORIENTATION_VERTICAL);
    gtk_flow_box_set_min_children_per_line(GTK_FLOW_BOX(st->icons), 1);
    gtk_flow_box_set_max_children_per_line(GTK_FLOW_BOX(st->icons), 100);
    gtk_widget_set_halign(st->icons, GTK_ALIGN_START);
    gtk_overlay_add_overlay(GTK_OVERLAY(area), st->icons);

    GtkGesture *rclick = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(rclick), 3);
    g_signal_connect(rclick, "pressed", G_CALLBACK(on_right_click), st);
    gtk_widget_add_controller(area, GTK_EVENT_CONTROLLER(rclick));

    gtk_window_present(GTK_WINDOW(st->win));
}

static void monitors_changed(GListModel *model, guint position, guint removed, guint added,
    gpointer data) {
    (void)position; (void)removed; (void)added;
    Desktop *desktop = data;
    g_ptr_array_set_size(desktop->outputs, 0);
    for (guint i = 0; i < g_list_model_get_n_items(model); i++) {
        g_autoptr(GdkMonitor) monitor = g_list_model_get_item(model, i);
        add_output(desktop, monitor);
    }
    paint(desktop);
    position_icons(desktop);
    directory_changed(NULL, 0, 0, 0, desktop);
}

static void on_activate(GtkApplication *app, gpointer data) {
    Desktop *desktop = data;
    if (desktop->app) return;
    desktop->app = app;
    g_application_hold(G_APPLICATION(app));
    plume_style_install(app);
    desktop->outputs = g_ptr_array_new_with_free_func(free_output);
    desktop->files = gtk_directory_list_new("standard::*", NULL);
    g_signal_connect(desktop->files, "items-changed", G_CALLBACK(directory_changed), desktop);
    desktop->monitors = gdk_display_get_monitors(gdk_display_get_default());
    g_signal_connect(desktop->monitors, "items-changed", G_CALLBACK(monitors_changed), desktop);
    monitors_changed(desktop->monitors, 0, 0, 0, desktop);
    plume_watch(G_OBJECT(desktop->files), "wallpaper", update_wallpaper, desktop);
    plume_watch(G_OBJECT(desktop->files), "theme.ini", update_wallpaper, desktop);
    plume_watch(G_OBJECT(desktop->files), "panel.ini", position_icons, desktop);
    plume_watch(G_OBJECT(desktop->files), "desktop.ini", update_icons, desktop);
    update_wallpaper(desktop);
    update_icons(desktop);
}

int main(int argc, char **argv) {
    Desktop st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Desktop", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    if (st.pending) g_source_remove(st.pending);
    if (st.monitors) g_signal_handlers_disconnect_by_data(st.monitors, &st);
    g_clear_pointer(&st.outputs, g_ptr_array_unref);
    g_clear_object(&st.files);
    g_clear_object(&st.background);
    g_free(st.path);
    g_object_unref(app);
    return res;
}
