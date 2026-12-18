#include "plume-ui.h"
#include "plume-transfer.h"
#include <gio/gio.h>
#include <glib/gstdio.h>
#include <errno.h>
#include <string.h>
#include <sys/stat.h>

typedef struct FileApp FileApp;
typedef struct FileTab FileTab;

typedef enum {
    SORT_NAME,
    SORT_SIZE,
    SORT_TYPE,
    SORT_MODIFIED
} SortMode;

typedef enum {
    VIEW_ICONS,
    VIEW_LIST,
    VIEW_COMPACT
} ViewMode;

typedef enum {
    JOB_COPY,
    JOB_MOVE,
    JOB_TRASH,
    JOB_DELETE,
    JOB_RESTORE,
    JOB_EMPTY_TRASH,
    JOB_ARCHIVE,
    JOB_EXTRACT,
    JOB_RENAME,
    JOB_MKDIR
} JobKind;

struct FileTab {
    FileApp *app;
    GFile *location;
    GPtrArray *history;
    guint history_index;
    char *search;
    char *search_folded;
    gboolean show_hidden;
    ViewMode view_mode;
    SortMode sort_mode;
    gboolean descending;
    gboolean folders_first;
    gboolean has_free_space;
    guint64 free_space;
    GtkDirectoryList *directory;
    GtkCustomFilter *filter;
    GtkFilterListModel *filtered;
    GtkCustomSorter *sorter;
    GtkSortListModel *sorted;
    GtkMultiSelection *selection;
    GtkWidget *page;
    GtkWidget *view_stack;
    GtkWidget *views[VIEW_COMPACT + 1];
    GtkWidget *empty;
    GtkWidget *empty_icon;
    GtkWidget *empty_title;
    GtkWidget *empty_hint;
    GtkWidget *sort_arrow[SORT_MODIFIED + 1];
    GtkWidget *date_head;
    GtkWidget *tab_button;
    GtkWidget *tab_label;
};

struct FileApp {
    GtkApplication *application;
    GtkWidget *window;
    GtkWidget *header;
    GtkWidget *toolbar;
    GtkWidget *tabs_box;
    GtkWidget *pages;
    GtkWidget *breadcrumbs;
    GtkWidget *path_entry;
    GtkWidget *path_stack;
    GtkWidget *search_entry;
    GtkWidget *search_button;
    gulong search_handler;
    GtkWidget *status;
    GtkWidget *transfers;
    GList *running_transfers;
    GtkWidget *back_button;
    GtkWidget *forward_button;
    GtkWidget *up_button;
    GtkWidget *list_button;
    GtkWidget *grid_button;
    GtkWidget *sidebar;
    GtkWidget *content;
    GtkWidget *sidebar_scroll;
    GtkWidget *places;
    GtkWidget *refresh_button;
    gboolean narrow;
    GPtrArray *tabs;
    FileTab *active;
    GPtrArray *clipboard_files;
    GdkContentProvider *clipboard_provider;
    GCancellable *pending_paste;
    gboolean clipboard_cut;
    GVolumeMonitor *volumes;
    GHashTable *thumb_cache;
    gboolean actions_ready;
    ViewMode default_view_mode;
    SortMode default_sort_mode;
    gboolean default_descending;
    gboolean default_folders_first;
    int icon_size;
};

typedef struct {
    FileApp *app;
    GPtrArray *files;
    GFile *destination;
    char *name;
    JobKind kind;
    GtkWidget *row, *label, *progress;
    guint timer;
    GMutex lock;
    goffset bytes, total;
    guint item;
} FileJob;

static void update_location(FileApp *app);
static void update_status(FileApp *app);
static void navigate(FileTab *tab, GFile *file, gboolean add_history);
static void new_tab(FileApp *app, GFile *file);
static void close_tab(FileApp *app, FileTab *tab);
static void free_tab(FileTab *tab);
static void show_message(FileApp *app, const char *message);
static GMenuModel *create_menu(FileTab *tab, gboolean header);
static void build_sidebar(FileApp *app);
static void request_free_space(FileTab *tab);
static void start_job(FileApp *app, JobKind kind, GPtrArray *files,
    GFile *destination, const char *name);
static GPtrArray *selected_files(FileTab *tab);
static void save_view_settings(FileApp *app);
static void update_view_actions(FileApp *app);
static void set_view_mode(FileApp *app, ViewMode mode);
static void update_sidebar_active(FileApp *app);
static void queue_window_redraw(FileApp *app);

static gboolean is_home(GFile *file) {
    return g_strcmp0(g_file_peek_path(file), g_get_home_dir()) == 0;
}

static char *display_title_for_file(GFile *file) {
    if (!file) return g_strdup("Файлы");
    if (is_home(file)) return g_strdup("Домой");
    GFile *parent = g_file_get_parent(file);
    if (!parent) {
        if (g_file_has_uri_scheme(file, "trash")) return g_strdup("Корзина");
        if (g_file_has_uri_scheme(file, "network")) return g_strdup("Сеть");
    }
    g_clear_object(&parent);
    char *name = g_file_get_basename(file);
    if (!name || !*name) {
        g_free(name);
        return g_strdup("/");
    }
    char *title = g_filename_display_name(name);
    g_free(name);
    return title;
}

static const char *view_mode_name(ViewMode mode) {
    return mode == VIEW_ICONS ? "icons" : mode == VIEW_COMPACT ? "compact" : "list";
}

static const char *sort_mode_name(SortMode mode) {
    return mode == SORT_SIZE ? "size" : mode == SORT_TYPE ? "type" :
        mode == SORT_MODIFIED ? "modified" : "name";
}

static void load_view_settings(FileApp *app) {
    app->default_view_mode = VIEW_LIST;
    app->default_sort_mode = SORT_NAME;
    app->default_folders_first = TRUE;
    app->icon_size = 64;
    char *path = g_build_filename(g_get_user_config_dir(), "plume", "files.ini", NULL);
    GKeyFile *settings = g_key_file_new();
    if (g_key_file_load_from_file(settings, path, G_KEY_FILE_NONE, NULL)) {
        char *view = g_key_file_get_string(settings, "View", "mode", NULL);
        char *sort = g_key_file_get_string(settings, "View", "sort", NULL);
        if (g_strcmp0(view, "icons") == 0) app->default_view_mode = VIEW_ICONS;
        else if (g_strcmp0(view, "compact") == 0) app->default_view_mode = VIEW_COMPACT;
        if (g_strcmp0(sort, "size") == 0) app->default_sort_mode = SORT_SIZE;
        else if (g_strcmp0(sort, "type") == 0) app->default_sort_mode = SORT_TYPE;
        else if (g_strcmp0(sort, "modified") == 0) app->default_sort_mode = SORT_MODIFIED;
        if (g_key_file_has_key(settings, "View", "descending", NULL))
            app->default_descending = g_key_file_get_boolean(settings,
                "View", "descending", NULL);
        if (g_key_file_has_key(settings, "View", "folders_first", NULL))
            app->default_folders_first = g_key_file_get_boolean(settings,
                "View", "folders_first", NULL);
        if (g_key_file_has_key(settings, "View", "icon_size", NULL)) {
            int size = g_key_file_get_integer(settings, "View", "icon_size", NULL);
            if (size >= 32 && size <= 128) app->icon_size = size;
        }
        g_free(view);
        g_free(sort);
    }
    g_key_file_unref(settings);
    g_free(path);
}

static void save_view_settings(FileApp *app) {
    char *directory = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    if (g_mkdir_with_parents(directory, 0700) != 0) {
        show_message(app, "Не удалось сохранить настройки вида.");
        g_free(directory);
        return;
    }
    char *path = g_build_filename(directory, "files.ini", NULL);
    GKeyFile *settings = g_key_file_new();
    g_key_file_set_string(settings, "View", "mode",
        view_mode_name(app->default_view_mode));
    g_key_file_set_string(settings, "View", "sort",
        sort_mode_name(app->default_sort_mode));
    g_key_file_set_boolean(settings, "View", "descending", app->default_descending);
    g_key_file_set_boolean(settings, "View", "folders_first", app->default_folders_first);
    g_key_file_set_integer(settings, "View", "icon_size", app->icon_size);
    GError *error = NULL;
    if (!g_key_file_save_to_file(settings, path, &error)) {
        show_message(app, error->message);
        g_clear_error(&error);
    }
    g_key_file_unref(settings);
    g_free(path);
    g_free(directory);
}

static gboolean is_directory(GFileInfo *info) {
    return g_file_info_get_file_type(info) == G_FILE_TYPE_DIRECTORY ||
        g_file_info_get_file_type(info) == G_FILE_TYPE_MOUNTABLE;
}

static char *format_modified(GFileInfo *info) {
    if (!g_file_info_has_attribute(info, G_FILE_ATTRIBUTE_TIME_MODIFIED))
        return g_strdup("—");
    GDateTime *time = g_file_info_get_modification_date_time(info);
    if (!time) return g_strdup("—");
    GDateTime *local = g_date_time_to_local(time);
    char *text = g_date_time_format(local, "%d.%m.%Y  %H:%M");
    g_date_time_unref(local);
    g_date_time_unref(time);
    return text;
}

static gboolean filter_item(gpointer item, gpointer user_data) {
    FileTab *tab = user_data;
    GFileInfo *info = G_FILE_INFO(item);
    if (!tab->show_hidden && g_file_info_get_is_hidden(info)) return FALSE;
    if (!tab->search_folded) return TRUE;
    g_autofree char *name = g_utf8_casefold(g_file_info_get_display_name(info), -1);
    gboolean matches = strstr(name, tab->search_folded) != NULL;
    return matches;
}

static GtkOrdering sort_item(gconstpointer a, gconstpointer b, gpointer user_data) {
    FileTab *tab = user_data;
    GFileInfo *left = G_FILE_INFO((gpointer)a);
    GFileInfo *right = G_FILE_INFO((gpointer)b);
    gboolean left_dir = is_directory(left);
    gboolean right_dir = is_directory(right);
    if (tab->folders_first && left_dir != right_dir)
        return left_dir ? GTK_ORDERING_SMALLER : GTK_ORDERING_LARGER;
    int result = 0;
    if (tab->sort_mode == SORT_SIZE)
        result = (g_file_info_get_size(left) > g_file_info_get_size(right)) -
            (g_file_info_get_size(left) < g_file_info_get_size(right));
    else if (tab->sort_mode == SORT_TYPE)
        result = g_strcmp0(g_file_info_get_content_type(left),
            g_file_info_get_content_type(right));
    else if (tab->sort_mode == SORT_MODIFIED)
        result = (g_file_info_get_attribute_uint64(left, G_FILE_ATTRIBUTE_TIME_MODIFIED) >
            g_file_info_get_attribute_uint64(right, G_FILE_ATTRIBUTE_TIME_MODIFIED)) -
            (g_file_info_get_attribute_uint64(left, G_FILE_ATTRIBUTE_TIME_MODIFIED) <
            g_file_info_get_attribute_uint64(right, G_FILE_ATTRIBUTE_TIME_MODIFIED));
    if (!result) result = g_utf8_collate(g_file_info_get_display_name(left),
        g_file_info_get_display_name(right));
    if (tab->descending) result = -result;
    return result < 0 ? GTK_ORDERING_SMALLER : result > 0 ? GTK_ORDERING_LARGER : GTK_ORDERING_EQUAL;
}

static GtkWidget *icon_button(const char *icon, const char *tip) {
    GtkWidget *button = gtk_button_new_from_icon_name(icon);
    gtk_widget_add_css_class(button, "pf-icon-button");
    gtk_widget_set_tooltip_text(button, tip);
    return button;
}

static GdkContentProvider *on_drag_prepare(GtkDragSource *source, double x,
    double y, gpointer user_data) {
    (void)source; (void)x; (void)y;
    GtkListItem *item = user_data;
    FileTab *tab = g_object_get_data(G_OBJECT(item), "tab");
    GFileInfo *info = gtk_list_item_get_item(item);
    if (!info) return NULL;
    guint position = gtk_list_item_get_position(item);
    GPtrArray *files = gtk_selection_model_is_selected(
        GTK_SELECTION_MODEL(tab->selection), position) ? selected_files(tab) :
        g_ptr_array_new_with_free_func(g_object_unref);
    if (!files->len)
        g_ptr_array_add(files, g_file_get_child(tab->location,
            g_file_info_get_name(info)));
    GdkFileList *file_list = gdk_file_list_new_from_array(
        (GFile **)files->pdata, files->len);
    GdkContentProvider *provider = gdk_content_provider_new_typed(GDK_TYPE_FILE_LIST,
        file_list);
    g_boxed_free(GDK_TYPE_FILE_LIST, file_list);
    g_ptr_array_unref(files);
    return provider;
}

static gboolean on_files_dropped(GtkDropTarget *target, const GValue *value,
    double x, double y, gpointer user_data) {
    (void)x; (void)y;
    FileTab *tab = user_data;
    GdkFileList *file_list = g_value_get_boxed(value);
    if (!file_list) return FALSE;
    GPtrArray *files = g_ptr_array_new_with_free_func(g_object_unref);
    for (GSList *item = gdk_file_list_get_files(file_list); item; item = item->next)
        g_ptr_array_add(files, g_object_ref(item->data));
    if (!files->len) {
        g_ptr_array_unref(files);
        return FALSE;
    }
    GdkDrop *drop = gtk_drop_target_get_current_drop(target);
    gboolean move = drop && gdk_drop_get_actions(drop) == GDK_ACTION_MOVE;
    start_job(tab->app, move ? JOB_MOVE : JOB_COPY, files, tab->location, NULL);
    return TRUE;
}

static void add_drop_target(GtkWidget *widget, FileTab *tab) {
    GtkDropTarget *target = gtk_drop_target_new(GDK_TYPE_FILE_LIST,
        GDK_ACTION_COPY | GDK_ACTION_MOVE);
    g_signal_connect(target, "drop", G_CALLBACK(on_files_dropped), tab);
    gtk_widget_add_controller(widget, GTK_EVENT_CONTROLLER(target));
}

static void list_setup(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    (void)factory;
    FileTab *tab = user_data;
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(row, "pf-file-row");
    GtkWidget *icon = gtk_image_new();
    gtk_image_set_pixel_size(GTK_IMAGE(icon), 24);
    gtk_widget_add_css_class(icon, "pf-file-icon");
    gtk_box_append(GTK_BOX(row), icon);
    GtkWidget *name = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(name), 0);
    gtk_label_set_ellipsize(GTK_LABEL(name), PANGO_ELLIPSIZE_MIDDLE);
    gtk_widget_set_hexpand(name, TRUE);
    gtk_box_append(GTK_BOX(row), name);
    GtkWidget *size = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(size), 1);
    gtk_widget_set_size_request(size, 104, -1);
    gtk_widget_add_css_class(size, "pf-detail");
    gtk_box_append(GTK_BOX(row), size);
    GtkWidget *modified = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(modified), 1);
    gtk_widget_set_size_request(modified, 152, -1);
    gtk_widget_add_css_class(modified, "pf-detail");
    g_object_bind_property(tab->date_head, "visible", modified, "visible", G_BINDING_SYNC_CREATE);
    gtk_box_append(GTK_BOX(row), modified);
    g_object_set_data(G_OBJECT(row), "icon", icon);
    g_object_set_data(G_OBJECT(row), "name", name);
    g_object_set_data(G_OBJECT(row), "size", size);
    g_object_set_data(G_OBJECT(row), "modified", modified);
    g_object_set_data(G_OBJECT(item), "tab", user_data);
    GtkDragSource *drag = gtk_drag_source_new();
    gtk_drag_source_set_actions(drag, GDK_ACTION_COPY | GDK_ACTION_MOVE);
    g_signal_connect(drag, "prepare", G_CALLBACK(on_drag_prepare), item);
    gtk_widget_add_controller(row, GTK_EVENT_CONTROLLER(drag));
    g_object_set_data(G_OBJECT(row), "file-item", item);
    gtk_list_item_set_child(item, row);
}

typedef struct {
    GWeakRef image;
    GHashTable *cache;
    char *path;
    char *key;
} Thumbnail;

static void free_thumbnail(gpointer data) {
    Thumbnail *thumb = data;
    g_weak_ref_clear(&thumb->image);
    g_hash_table_unref(thumb->cache);
    g_free(thumb->key);
    g_free(thumb->path);
    g_free(thumb);
}

static void load_thumbnail(GTask *task, gpointer source, gpointer data, GCancellable *cancel) {
    (void)source; (void)cancel;
    Thumbnail *thumb = data;
    if (g_task_return_error_if_cancelled(task)) return;
    g_autoptr(GdkPixbuf) pixbuf = gdk_pixbuf_new_from_file_at_scale(
        thumb->path, 144, 144, TRUE, NULL);
    GdkPixbuf *result = pixbuf ? gdk_pixbuf_apply_embedded_orientation(pixbuf) : NULL;
    g_task_return_pointer(task, result, result ? g_object_unref : NULL);
}

static void thumbnail_ready(GObject *source, GAsyncResult *result, gpointer data) {
    (void)source; (void)data;
    GTask *task = G_TASK(result);
    Thumbnail *thumb = g_task_get_task_data(task);
    g_autoptr(GtkImage) image = g_weak_ref_get(&thumb->image);
    if (!image || g_task_get_cancellable(task) != g_object_get_data(G_OBJECT(image), "thumbnail"))
        return;
    g_autoptr(GdkPixbuf) pixels = g_task_propagate_pointer(task, NULL);
    if (!pixels) return;
    g_autoptr(GdkTexture) texture = plume_texture_from_pixbuf(pixels);
    gtk_image_set_from_paintable(image, GDK_PAINTABLE(texture));
    if (g_hash_table_size(thumb->cache) >= 192) {
        GHashTableIter iter;
        g_hash_table_iter_init(&iter, thumb->cache);
        if (g_hash_table_iter_next(&iter, NULL, NULL)) g_hash_table_iter_remove(&iter);
    }
    g_hash_table_insert(thumb->cache, g_steal_pointer(&thumb->key), g_steal_pointer(&texture));
}

static void cancel_thumbnail(gpointer data) {
    g_cancellable_cancel(data);
    g_object_unref(data);
}

static void bind_file_icon(FileTab *tab, GtkImage *image, GFileInfo *info) {
    /* GTK reuses list items, including when changing tabs or filters. */
    g_object_set_data(G_OBJECT(image), "thumbnail", NULL);
    gtk_image_set_from_gicon(image, g_file_info_get_icon(info));
    const char *type = g_file_info_get_content_type(info);
    if (!type || !g_str_has_prefix(type, "image/") ||
        g_file_info_get_file_type(info) != G_FILE_TYPE_REGULAR ||
        g_file_info_get_size(info) > 25 * 1024 * 1024) return;
    g_autoptr(GFile) file = g_file_get_child(tab->location, g_file_info_get_name(info));
    g_autofree char *path = g_file_get_path(file);
    if (!path) return;
    g_autofree char *key = g_strdup_printf("%" G_GUINT64_FORMAT ".%u:%" G_GOFFSET_FORMAT ":%s",
        g_file_info_get_attribute_uint64(info, G_FILE_ATTRIBUTE_TIME_MODIFIED),
        g_file_info_get_attribute_uint32(info, G_FILE_ATTRIBUTE_TIME_MODIFIED_USEC),
        g_file_info_get_size(info), path);
    GdkTexture *texture = g_hash_table_lookup(tab->app->thumb_cache, key);
    if (texture) {
        gtk_image_set_from_paintable(image, GDK_PAINTABLE(texture));
        return;
    }

    Thumbnail *thumb = g_new0(Thumbnail, 1);
    g_weak_ref_init(&thumb->image, image);
    thumb->cache = g_hash_table_ref(tab->app->thumb_cache);
    thumb->path = g_steal_pointer(&path);
    thumb->key = g_steal_pointer(&key);
    GCancellable *cancel = g_cancellable_new();
    g_object_set_data_full(G_OBJECT(image), "thumbnail", cancel, cancel_thumbnail);
    g_autoptr(GTask) task = g_task_new(NULL, cancel, thumbnail_ready, NULL);
    g_task_set_task_data(task, thumb, free_thumbnail);
    g_task_set_priority(task, G_PRIORITY_LOW);
    g_task_run_in_thread(task, load_thumbnail);
}

static void list_bind(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    (void)factory;
    FileTab *tab = user_data;
    GtkWidget *row = gtk_list_item_get_child(item);
    GFileInfo *info = gtk_list_item_get_item(item);
    bind_file_icon(tab, GTK_IMAGE(g_object_get_data(G_OBJECT(row), "icon")), info);
    gtk_label_set_text(GTK_LABEL(g_object_get_data(G_OBJECT(row), "name")),
        g_file_info_get_display_name(info));
    gtk_widget_set_tooltip_text(row, g_file_info_get_display_name(info));
    char *size = is_directory(info) ? g_strdup("—") :
        g_format_size(g_file_info_get_size(info));
    gtk_label_set_text(GTK_LABEL(g_object_get_data(G_OBJECT(row), "size")), size);
    g_free(size);
    char *modified = format_modified(info);
    gtk_label_set_text(GTK_LABEL(g_object_get_data(G_OBJECT(row), "modified")), modified);
    g_free(modified);
}

static void grid_setup(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    (void)factory;
    FileTab *tab = user_data;
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(box, "pf-grid-item");
    gtk_widget_set_size_request(box, tab->app->icon_size + 72,
        tab->app->icon_size + 60);
    GtkWidget *icon = gtk_image_new();
    gtk_widget_add_css_class(icon, "pf-scaled-icon");
    gtk_image_set_pixel_size(GTK_IMAGE(icon), tab->app->icon_size);
    gtk_box_append(GTK_BOX(box), icon);
    GtkWidget *name = gtk_label_new(NULL);
    gtk_label_set_ellipsize(GTK_LABEL(name), PANGO_ELLIPSIZE_END);
    gtk_label_set_max_width_chars(GTK_LABEL(name), 15);
    gtk_label_set_lines(GTK_LABEL(name), 2);
    gtk_label_set_wrap(GTK_LABEL(name), TRUE);
    gtk_box_append(GTK_BOX(box), name);
    g_object_set_data(G_OBJECT(box), "icon", icon);
    g_object_set_data(G_OBJECT(box), "name", name);
    g_object_set_data(G_OBJECT(item), "tab", user_data);
    GtkDragSource *drag = gtk_drag_source_new();
    gtk_drag_source_set_actions(drag, GDK_ACTION_COPY | GDK_ACTION_MOVE);
    g_signal_connect(drag, "prepare", G_CALLBACK(on_drag_prepare), item);
    gtk_widget_add_controller(box, GTK_EVENT_CONTROLLER(drag));
    g_object_set_data(G_OBJECT(box), "file-item", item);
    gtk_list_item_set_child(item, box);
}

static void grid_bind(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    (void)factory;
    FileTab *tab = user_data;
    GtkWidget *box = gtk_list_item_get_child(item);
    GFileInfo *info = gtk_list_item_get_item(item);
    bind_file_icon(tab, GTK_IMAGE(g_object_get_data(G_OBJECT(box), "icon")), info);
    gtk_label_set_text(GTK_LABEL(g_object_get_data(G_OBJECT(box), "name")),
        g_file_info_get_display_name(info));
}

static void compact_setup(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    (void)factory;
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_add_css_class(box, "pf-compact-item");
    GtkWidget *icon = gtk_image_new();
    gtk_image_set_pixel_size(GTK_IMAGE(icon), 20);
    gtk_box_append(GTK_BOX(box), icon);
    GtkWidget *name = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(name), 0);
    gtk_label_set_ellipsize(GTK_LABEL(name), PANGO_ELLIPSIZE_END);
    gtk_widget_set_size_request(name, 120, -1);
    gtk_box_append(GTK_BOX(box), name);
    g_object_set_data(G_OBJECT(box), "icon", icon);
    g_object_set_data(G_OBJECT(box), "name", name);
    g_object_set_data(G_OBJECT(item), "tab", user_data);
    GtkDragSource *drag = gtk_drag_source_new();
    gtk_drag_source_set_actions(drag, GDK_ACTION_COPY | GDK_ACTION_MOVE);
    g_signal_connect(drag, "prepare", G_CALLBACK(on_drag_prepare), item);
    gtk_widget_add_controller(box, GTK_EVENT_CONTROLLER(drag));
    g_object_set_data(G_OBJECT(box), "file-item", item);
    gtk_list_item_set_child(item, box);
}

static void compact_bind(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    grid_bind(factory, item, user_data);
}

static void update_icon_widgets(GtkWidget *widget, int size) {
    if (GTK_IS_IMAGE(widget) && gtk_widget_has_css_class(widget, "pf-scaled-icon"))
        gtk_image_set_pixel_size(GTK_IMAGE(widget), size);
    if (gtk_widget_has_css_class(widget, "pf-grid-item"))
        gtk_widget_set_size_request(widget, size + 72, size + 60);
    for (GtkWidget *child = gtk_widget_get_first_child(widget); child;
         child = gtk_widget_get_next_sibling(child))
        update_icon_widgets(child, size);
}

static GPtrArray *selected_files(FileTab *tab) {
    GPtrArray *files = g_ptr_array_new_with_free_func(g_object_unref);
    GtkBitset *selection = gtk_selection_model_get_selection(GTK_SELECTION_MODEL(tab->selection));
    GtkBitsetIter iter;
    guint position;
    if (gtk_bitset_iter_init_first(&iter, selection, &position)) {
        do {
            GFileInfo *info = g_list_model_get_item(G_LIST_MODEL(tab->sorted), position);
            if (info) {
                g_ptr_array_add(files, g_file_get_child(tab->location,
                    g_file_info_get_name(info)));
                g_object_unref(info);
            }
        } while (gtk_bitset_iter_next(&iter, &position));
    }
    gtk_bitset_unref(selection);
    return files;
}

static const char *object_word(guint count) {
    if (count % 100 >= 11 && count % 100 <= 14) return "объектов";
    if (count % 10 == 1) return "объект";
    if (count % 10 >= 2 && count % 10 <= 4) return "объекта";
    return "объектов";
}

static void update_empty_state(FileTab *tab, guint count, const GError *error) {
    gboolean visible = !gtk_directory_list_is_loading(tab->directory) && (!count || error);
    gtk_widget_set_visible(tab->empty, visible);
    if (!visible) return;

    const char *icon = "folder-symbolic";
    const char *title = "Папка пуста";
    const char *hint = "Создать папку можно с помощью Ctrl+Shift+N";
    if (error) {
        icon = "dialog-warning-symbolic";
        title = "Не удалось открыть папку";
        hint = error->message;
    } else if (tab->search_folded) {
        icon = "system-search-symbolic";
        title = "Ничего не найдено";
        hint = "Измени запрос или очисти поле поиска";
    } else if (!tab->show_hidden && g_list_model_get_n_items(G_LIST_MODEL(tab->directory))) {
        title = "Здесь только скрытые файлы";
        hint = "Нажми Ctrl+H, чтобы их показать";
    } else if (g_file_has_uri_scheme(tab->location, "trash")) {
        icon = "user-trash-symbolic";
        title = "Корзина пуста";
        hint = "Здесь появятся удалённые файлы";
    } else if (g_file_has_uri_scheme(tab->location, "network")) {
        icon = "network-workgroup-symbolic";
        title = "Нет доступных устройств";
        hint = "Проверь подключение к сети и нажми F5";
    }
    gtk_image_set_from_icon_name(GTK_IMAGE(tab->empty_icon), icon);
    gtk_label_set_text(GTK_LABEL(tab->empty_title), title);
    gtk_label_set_text(GTK_LABEL(tab->empty_hint), hint);
}

static void update_status(FileApp *app) {
    FileTab *tab = app->active;
    if (!tab) return;
    const GError *error = gtk_directory_list_get_error(tab->directory);
    guint count = g_list_model_get_n_items(G_LIST_MODEL(tab->filtered));
    update_empty_state(tab, count, error);
    if (error) {
        gtk_label_set_text(GTK_LABEL(app->status), "Нажми F5, чтобы повторить попытку");
        return;
    }
    GtkBitset *selection = gtk_selection_model_get_selection(GTK_SELECTION_MODEL(tab->selection));
    guint selected = gtk_bitset_get_size(selection);
    gtk_bitset_unref(selection);
    char *space = tab->has_free_space ? g_format_size(tab->free_space) : NULL;
    char *text = gtk_directory_list_is_loading(tab->directory) ?
        g_strdup("Загрузка…") : selected ?
        g_strdup_printf("Выбрано %u из %u", selected, count) :
        space ? g_strdup_printf("%u %s · %s свободно", count, object_word(count), space) :
        g_strdup_printf("%u %s", count, object_word(count));
    gtk_label_set_text(GTK_LABEL(app->status), text);
    g_free(text);
    g_free(space);
}

static void on_free_space_ready(GObject *source, GAsyncResult *result,
    gpointer user_data) {
    FileApp *app = user_data;
    GError *error = NULL;
    GFileInfo *info = g_file_query_filesystem_info_finish(G_FILE(source), result,
        &error);
    g_clear_error(&error);
    if (!app->window) {
        g_clear_object(&info);
        return;
    }
    for (guint i = 0; i < app->tabs->len; i++) {
        FileTab *tab = g_ptr_array_index(app->tabs, i);
        if (!g_file_equal(tab->location, G_FILE(source))) continue;
        tab->has_free_space = info && g_file_info_has_attribute(info,
            G_FILE_ATTRIBUTE_FILESYSTEM_FREE);
        if (tab->has_free_space)
            tab->free_space = g_file_info_get_attribute_uint64(info,
                G_FILE_ATTRIBUTE_FILESYSTEM_FREE);
    }
    g_clear_object(&info);
    update_status(app);
}

static void request_free_space(FileTab *tab) {
    tab->has_free_space = FALSE;
    g_file_query_filesystem_info_async(tab->location,
        G_FILE_ATTRIBUTE_FILESYSTEM_FREE, G_PRIORITY_DEFAULT, NULL,
        on_free_space_ready, tab->app);
}

static void on_items_changed(GListModel *model, guint position, guint removed,
    guint added, gpointer user_data) {
    (void)model; (void)position; (void)removed; (void)added;
    FileTab *tab = user_data;
    if (tab->app->active == tab) {
        update_status(tab->app);
        if (tab->page) gtk_widget_queue_draw(tab->page);
    }
}

static void on_selection_changed(GtkSelectionModel *model, guint position,
    guint n_items, gpointer user_data) {
    (void)model; (void)position; (void)n_items;
    FileTab *tab = user_data;
    if (tab->app->active == tab) update_status(tab->app);
}

static void on_loading_changed(GObject *object, GParamSpec *pspec, gpointer user_data) {
    (void)object; (void)pspec;
    FileTab *tab = user_data;
    if (tab->app->active == tab) {
        update_status(tab->app);
        queue_window_redraw(tab->app);
    }
}

static void on_breadcrumb(GtkButton *button, gpointer user_data) {
    FileApp *app = user_data;
    GFile *file = g_object_get_data(G_OBJECT(button), "file");
    if (app->active) navigate(app->active, file, TRUE);
}

static void clear_box(GtkWidget *box) {
    GtkWidget *child;
    while ((child = gtk_widget_get_first_child(box)))
        gtk_box_remove(GTK_BOX(box), child);
}

static void queue_window_redraw(FileApp *app) {
    if (!app || !app->window) return;
    if (app->header) gtk_widget_queue_draw(app->header);
    if (app->toolbar) gtk_widget_queue_draw(app->toolbar);
    if (app->path_stack) gtk_widget_queue_draw(app->path_stack);
    if (app->breadcrumbs) gtk_widget_queue_draw(app->breadcrumbs);
    if (app->pages) gtk_widget_queue_draw(app->pages);
    if (app->active && app->active->page) gtk_widget_queue_draw(app->active->page);
    gtk_widget_queue_draw(app->window);
}

static void update_sidebar_active(FileApp *app) {
    if (!app || !app->sidebar) return;
    GFile *current = app->active ? app->active->location : NULL;
    for (GtkWidget *child = gtk_widget_get_first_child(app->sidebar); child;
         child = gtk_widget_get_next_sibling(child)) {
        if (!GTK_IS_BUTTON(child)) continue;
        GFile *file = g_object_get_data(G_OBJECT(child), "file");
        if (current && file && g_file_equal(current, file))
            gtk_widget_add_css_class(child, "pf-active");
        else
            gtk_widget_remove_css_class(child, "pf-active");
    }
}

static void show_search(FileApp *app, gboolean searching) {
    gtk_widget_set_visible(app->search_entry, !app->narrow || searching);
    gtk_widget_set_visible(app->path_stack, !app->narrow || !searching);
    gtk_widget_set_hexpand(app->search_entry, app->narrow);
    gtk_button_set_icon_name(GTK_BUTTON(app->search_button),
        searching ? "window-close-symbolic" : "system-search-symbolic");
    gtk_widget_set_tooltip_text(app->search_button, searching ? "Закрыть поиск" : "Поиск (Ctrl+F)");
}

static void update_location(FileApp *app) {
    FileTab *tab = app->active;
    if (!tab) return;
    char *name = display_title_for_file(tab->location);
    gtk_window_set_title(GTK_WINDOW(app->window), name);
    g_free(name);
    gtk_widget_set_sensitive(app->back_button, tab->history_index > 0);
    gtk_widget_set_sensitive(app->forward_button,
        tab->history_index + 1 < tab->history->len);
    GFile *parent = g_file_get_parent(tab->location);
    gtk_widget_set_sensitive(app->up_button, parent != NULL);
    g_clear_object(&parent);
    clear_box(app->breadcrumbs);
    GPtrArray *parts = g_ptr_array_new_with_free_func(g_object_unref);
    GFile *part = g_object_ref(tab->location);
    while (part) {
        g_ptr_array_add(parts, part);
        if (is_home(part)) break;
        part = g_file_get_parent(part);
    }
    for (guint i = parts->len; i > 0; i--) {
        GFile *file = g_ptr_array_index(parts, i - 1);
        char *label = display_title_for_file(file);
        GtkWidget *button = gtk_button_new_with_label(label);
        GtkLabel *text = GTK_LABEL(gtk_button_get_child(GTK_BUTTON(button)));
        gtk_label_set_max_width_chars(text, 26);
        gtk_label_set_ellipsize(text, PANGO_ELLIPSIZE_MIDDLE);
        gtk_widget_set_tooltip_text(button, label);
        gtk_widget_add_css_class(button, "pf-crumb");
        g_object_set_data_full(G_OBJECT(button), "file", g_object_ref(file), g_object_unref);
        g_signal_connect(button, "clicked", G_CALLBACK(on_breadcrumb), app);
        gtk_box_append(GTK_BOX(app->breadcrumbs), button);
        if (i > 1) {
            GtkWidget *separator = gtk_label_new("›");
            gtk_widget_add_css_class(separator, "pf-muted");
            gtk_box_append(GTK_BOX(app->breadcrumbs), separator);
        }
        g_free(label);
    }
    g_ptr_array_unref(parts);
    char *path = g_file_get_parse_name(tab->location);
    gtk_editable_set_text(GTK_EDITABLE(app->path_entry), path);
    g_free(path);
    g_signal_handler_block(app->search_entry, app->search_handler);
    gtk_editable_set_text(GTK_EDITABLE(app->search_entry), tab->search ? tab->search : "");
    g_signal_handler_unblock(app->search_entry, app->search_handler);
    gtk_stack_set_visible_child_name(GTK_STACK(app->path_stack), "crumbs");
    show_search(app, tab->search_folded != NULL);
    update_sidebar_active(app);
    update_view_actions(app);
    update_status(app);
    queue_window_redraw(app);
}

static void navigate(FileTab *tab, GFile *file, gboolean add_history) {
    if (!file) return;
    if (g_file_equal(tab->location, file)) return;
    if (add_history) {
        while (tab->history->len > tab->history_index + 1)
            g_ptr_array_remove_index(tab->history, tab->history->len - 1);
        g_ptr_array_add(tab->history, g_object_ref(file));
        tab->history_index = tab->history->len - 1;
    }
    if (tab->search_folded) {
        g_clear_pointer(&tab->search, g_free);
        g_clear_pointer(&tab->search_folded, g_free);
        gtk_filter_changed(GTK_FILTER(tab->filter), GTK_FILTER_CHANGE_DIFFERENT);
    }
    g_set_object(&tab->location, file);
    gtk_directory_list_set_file(tab->directory, file);
    request_free_space(tab);
    char *name = display_title_for_file(file);
    gtk_label_set_text(GTK_LABEL(tab->tab_label), name);
    g_free(name);
    if (tab->app->active == tab) update_location(tab->app);
    else queue_window_redraw(tab->app);
}

static void open_file(FileTab *tab, GFile *file, gboolean in_new_tab) {
    GFileType type = g_file_query_file_type(file, G_FILE_QUERY_INFO_NONE, NULL);
    if (type == G_FILE_TYPE_DIRECTORY || type == G_FILE_TYPE_MOUNTABLE) {
        if (in_new_tab) new_tab(tab->app, file);
        else navigate(tab, file, TRUE);
        return;
    }
    char *uri = g_file_get_uri(file);
    GError *error = NULL;
    if (!g_app_info_launch_default_for_uri(uri, NULL, &error)) {
        show_message(tab->app, error->message);
        g_clear_error(&error);
    }
    g_free(uri);
}

static void on_activate_item(GtkWidget *view, guint position, gpointer user_data) {
    (void)view;
    FileTab *tab = user_data;
    GFileInfo *info = g_list_model_get_item(G_LIST_MODEL(tab->sorted), position);
    if (!info) return;
    GFile *file = g_file_get_child(tab->location, g_file_info_get_name(info));
    open_file(tab, file, FALSE);
    g_object_unref(file);
    g_object_unref(info);
}

static void set_active_tab(FileApp *app, FileTab *tab) {
    app->active = tab;
    gtk_stack_set_visible_child(GTK_STACK(app->pages), tab->page);
    for (guint i = 0; i < app->tabs->len; i++) {
        FileTab *item = g_ptr_array_index(app->tabs, i);
        GtkWidget *holder = g_object_get_data(G_OBJECT(item->tab_button), "holder");
        gtk_widget_remove_css_class(item->tab_button, "pf-tab-active");
        if (holder) gtk_widget_remove_css_class(holder, "pf-tab-active");
    }
    GtkWidget *active_holder = g_object_get_data(G_OBJECT(tab->tab_button), "holder");
    gtk_widget_add_css_class(tab->tab_button, "pf-tab-active");
    if (active_holder) gtk_widget_add_css_class(active_holder, "pf-tab-active");
    update_location(app);
    gtk_widget_grab_focus(tab->views[tab->view_mode]);
}

static void on_tab_clicked(GtkButton *button, gpointer user_data) {
    (void)button;
    FileTab *tab = user_data;
    set_active_tab(tab->app, tab);
}

static void on_tab_close(GtkButton *button, gpointer user_data) {
    (void)button;
    FileTab *tab = user_data;
    close_tab(tab->app, tab);
}

static void on_sort_clicked(GtkButton *button, gpointer user_data) {
    FileTab *tab = user_data;
    SortMode mode = GPOINTER_TO_INT(g_object_get_data(G_OBJECT(button), "sort"));
    if (tab->sort_mode == mode) tab->descending = !tab->descending;
    else {
        tab->sort_mode = mode;
        tab->descending = FALSE;
    }
    gtk_sorter_changed(GTK_SORTER(tab->sorter), GTK_SORTER_CHANGE_DIFFERENT);
    tab->app->default_sort_mode = tab->sort_mode;
    tab->app->default_descending = tab->descending;
    update_view_actions(tab->app);
    save_view_settings(tab->app);
}

static void update_view_actions(FileApp *app) {
    FileTab *tab = app->active;
    if (!tab) return;
    for (guint i = 0; i < G_N_ELEMENTS(tab->sort_arrow); i++) {
        if (!tab->sort_arrow[i]) continue;
        gtk_widget_set_visible(tab->sort_arrow[i], i == (guint)tab->sort_mode);
        gtk_image_set_from_icon_name(GTK_IMAGE(tab->sort_arrow[i]),
            tab->descending ? "pan-down-symbolic" : "pan-up-symbolic");
    }
    gtk_widget_remove_css_class(app->list_button, "pf-active");
    gtk_widget_remove_css_class(app->grid_button, "pf-active");
    if (tab->view_mode == VIEW_LIST)
        gtk_widget_add_css_class(app->list_button, "pf-active");
    else if (tab->view_mode == VIEW_ICONS)
        gtk_widget_add_css_class(app->grid_button, "pf-active");
    struct {
        const char *name;
        GVariant *state;
    } states[] = {
        { "view", g_variant_new_string(view_mode_name(tab->view_mode)) },
        { "sort", g_variant_new_string(sort_mode_name(tab->sort_mode)) },
        { "descending", g_variant_new_boolean(tab->descending) },
        { "folders-first", g_variant_new_boolean(tab->folders_first) },
    };
    for (guint i = 0; i < G_N_ELEMENTS(states); i++) {
        GAction *action = g_action_map_lookup_action(G_ACTION_MAP(app->application),
            states[i].name);
        if (action) g_simple_action_set_state(G_SIMPLE_ACTION(action), states[i].state);
    }
}

static void set_view_mode(FileApp *app, ViewMode mode) {
    if (!app->active) return;
    app->active->view_mode = mode;
    app->default_view_mode = mode;
    gtk_stack_set_visible_child_name(GTK_STACK(app->active->view_stack),
        view_mode_name(mode));
    gtk_widget_queue_draw(app->active->page);
    update_view_actions(app);
    save_view_settings(app);
}

static GtkWidget *sort_button(const char *label, SortMode mode, FileTab *tab) {
    GtkWidget *button = gtk_button_new();
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    gtk_widget_set_halign(box, mode == SORT_NAME ? GTK_ALIGN_START : GTK_ALIGN_END);
    tab->sort_arrow[mode] = gtk_image_new();
    if (mode == SORT_NAME) gtk_box_append(GTK_BOX(box), gtk_label_new(label));
    gtk_box_append(GTK_BOX(box), tab->sort_arrow[mode]);
    if (mode != SORT_NAME) gtk_box_append(GTK_BOX(box), gtk_label_new(label));
    gtk_button_set_child(GTK_BUTTON(button), box);
    gtk_widget_add_css_class(button, "pf-sort-button");
    g_object_set_data(G_OBJECT(button), "sort", GINT_TO_POINTER(mode));
    g_signal_connect(button, "clicked", G_CALLBACK(on_sort_clicked), tab);
    return button;
}

static gboolean show_context(gpointer data) {
    GtkWidget *parent = gtk_widget_get_parent(data);
    if (parent && gtk_widget_get_mapped(parent))
        gtk_popover_popup(GTK_POPOVER(data));
    return G_SOURCE_REMOVE;
}

static void open_context_menu(GtkWidget *view, FileTab *tab, double x, double y) {
    GtkWidget *previous = g_object_get_data(G_OBJECT(view), "context-popover");
    if (previous) gtk_widget_unparent(previous);
    g_autoptr(GMenuModel) model = create_menu(tab, FALSE);
    GtkWidget *popover = gtk_popover_menu_new_from_model(model);
    gtk_widget_add_css_class(popover, "pf-menu");
    gtk_popover_set_has_arrow(GTK_POPOVER(popover), FALSE);
    gtk_widget_set_parent(popover, view);
    g_object_set_data(G_OBJECT(view), "context-popover", popover);
    GdkRectangle position = { (int)x, (int)y, 1, 1 };
    gtk_popover_set_pointing_to(GTK_POPOVER(popover), &position);
    /* GTK computes section separators in an idle handler before measurement. */
    g_idle_add_full(G_PRIORITY_DEFAULT_IDLE, show_context, g_object_ref(popover), g_object_unref);
}

static void on_context_pressed(GtkGestureClick *gesture, int presses,
    double x, double y, gpointer user_data) {
    if (presses != 1) return;
    FileTab *tab = user_data;
    GtkWidget *view = gtk_event_controller_get_widget(GTK_EVENT_CONTROLLER(gesture));
    GtkWidget *target = gtk_widget_pick(view, x, y, GTK_PICK_DEFAULT);
    GtkSelectionModel *selection = GTK_SELECTION_MODEL(tab->selection);
    guint index = GTK_INVALID_LIST_POSITION;
    for (GtkWidget *widget = target; widget && widget != view; widget = gtk_widget_get_parent(widget)) {
        if (GTK_IS_POPOVER(widget)) return;
        GtkListItem *item = g_object_get_data(G_OBJECT(widget), "file-item");
        if (item) {
            index = gtk_list_item_get_position(item);
            break;
        }
    }
    if (index == GTK_INVALID_LIST_POSITION)
        gtk_selection_model_unselect_all(selection);
    else if (!gtk_selection_model_is_selected(selection, index))
        gtk_selection_model_select_item(selection, index, TRUE);
    gtk_gesture_set_state(GTK_GESTURE(gesture), GTK_EVENT_SEQUENCE_CLAIMED);
    open_context_menu(view, tab, x, y);
}

static gboolean on_context_key(GtkEventControllerKey *keys, guint key, guint code,
    GdkModifierType mods, gpointer user_data) {
    (void)code;
    if (key != GDK_KEY_Menu && !(key == GDK_KEY_F10 && (mods & GDK_SHIFT_MASK))) return FALSE;
    GtkWidget *view = gtk_event_controller_get_widget(GTK_EVENT_CONTROLLER(keys));
    open_context_menu(view, user_data, gtk_widget_get_width(view) / 2, gtk_widget_get_height(view) / 2);
    return TRUE;
}

static void on_context_unmap(GtkWidget *view, gpointer user_data) {
    (void)user_data;
    GtkWidget *popover = g_object_get_data(G_OBJECT(view), "context-popover");
    if (!popover) return;
    g_object_set_data(G_OBJECT(view), "context-popover", NULL);
    gtk_widget_unparent(popover);
}

static void add_context_menu(GtkWidget *view, FileTab *tab) {
    g_signal_connect(view, "unmap", G_CALLBACK(on_context_unmap), NULL);
    GtkGesture *gesture = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(gesture), GDK_BUTTON_SECONDARY);
    gtk_event_controller_set_propagation_phase(GTK_EVENT_CONTROLLER(gesture), GTK_PHASE_CAPTURE);
    g_signal_connect(gesture, "pressed", G_CALLBACK(on_context_pressed), tab);
    gtk_widget_add_controller(view, GTK_EVENT_CONTROLLER(gesture));
    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(on_context_key), tab);
    gtk_widget_add_controller(view, keys);
}

static void new_tab(FileApp *app, GFile *file) {
    FileTab *tab = g_new0(FileTab, 1);
    tab->app = app;
    tab->view_mode = app->default_view_mode;
    tab->sort_mode = app->default_sort_mode;
    tab->descending = app->default_descending;
    tab->folders_first = app->default_folders_first;
    tab->location = g_object_ref(file);
    tab->history = g_ptr_array_new_with_free_func(g_object_unref);
    g_ptr_array_add(tab->history, g_object_ref(file));
    tab->directory = gtk_directory_list_new(
        "standard::name,standard::display-name,standard::type,standard::icon,"
        "standard::content-type,"
        "standard::size,standard::is-hidden,time::modified,time::modified-usec,trash::orig-path", file);
    gtk_directory_list_set_monitored(tab->directory, TRUE);
    tab->filter = gtk_custom_filter_new(filter_item, tab, NULL);
    tab->filtered = gtk_filter_list_model_new(G_LIST_MODEL(g_object_ref(tab->directory)),
        GTK_FILTER(g_object_ref(tab->filter)));
    tab->sorter = gtk_custom_sorter_new(sort_item, tab, NULL);
    tab->sorted = gtk_sort_list_model_new(G_LIST_MODEL(g_object_ref(tab->filtered)),
        GTK_SORTER(g_object_ref(tab->sorter)));
    tab->selection = gtk_multi_selection_new(G_LIST_MODEL(g_object_ref(tab->sorted)));

    tab->date_head = sort_button("Изменён", SORT_MODIFIED, tab);
    gtk_widget_set_visible(tab->date_head, !app->narrow);
    GtkListItemFactory *list_factory = gtk_signal_list_item_factory_new();
    g_signal_connect(list_factory, "setup", G_CALLBACK(list_setup), tab);
    g_signal_connect(list_factory, "bind", G_CALLBACK(list_bind), tab);
    GtkWidget *list = gtk_list_view_new(GTK_SELECTION_MODEL(g_object_ref(tab->selection)),
        list_factory);
    gtk_list_view_set_single_click_activate(GTK_LIST_VIEW(list), FALSE);
    gtk_widget_add_css_class(list, "pf-list");
    g_signal_connect(list, "activate", G_CALLBACK(on_activate_item), tab);
    add_context_menu(list, tab);
    add_drop_target(list, tab);
    GtkWidget *list_area = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_widget_add_css_class(list_area, "pf-list-area");
    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(head, "pf-list-head");
    GtkWidget *name_head = sort_button("Имя", SORT_NAME, tab);
    gtk_widget_set_hexpand(name_head, TRUE);
    gtk_box_append(GTK_BOX(head), name_head);
    GtkWidget *size_head = sort_button("Размер", SORT_SIZE, tab);
    gtk_widget_set_size_request(size_head, 104, -1);
    gtk_box_append(GTK_BOX(head), size_head);
    gtk_widget_set_size_request(tab->date_head, 152, -1);
    gtk_box_append(GTK_BOX(head), tab->date_head);
    gtk_box_append(GTK_BOX(list_area), head);
    GtkWidget *list_scroll = gtk_scrolled_window_new();
    gtk_widget_add_css_class(list_scroll, "pf-scroll");
    gtk_widget_set_vexpand(list_scroll, TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(list_scroll), list);
    gtk_box_append(GTK_BOX(list_area), list_scroll);

    GtkListItemFactory *grid_factory = gtk_signal_list_item_factory_new();
    g_signal_connect(grid_factory, "setup", G_CALLBACK(grid_setup), tab);
    g_signal_connect(grid_factory, "bind", G_CALLBACK(grid_bind), tab);
    GtkWidget *grid = gtk_grid_view_new(GTK_SELECTION_MODEL(g_object_ref(tab->selection)),
        grid_factory);
    gtk_grid_view_set_min_columns(GTK_GRID_VIEW(grid), 2);
    gtk_grid_view_set_max_columns(GTK_GRID_VIEW(grid), 12);
    gtk_grid_view_set_single_click_activate(GTK_GRID_VIEW(grid), FALSE);
    gtk_widget_add_css_class(grid, "pf-grid");
    g_signal_connect(grid, "activate", G_CALLBACK(on_activate_item), tab);
    add_context_menu(grid, tab);
    add_drop_target(grid, tab);
    GtkWidget *grid_scroll = gtk_scrolled_window_new();
    gtk_widget_add_css_class(grid_scroll, "pf-scroll");
    gtk_widget_set_vexpand(grid_scroll, TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(grid_scroll), grid);

    GtkListItemFactory *compact_factory = gtk_signal_list_item_factory_new();
    g_signal_connect(compact_factory, "setup", G_CALLBACK(compact_setup), tab);
    g_signal_connect(compact_factory, "bind", G_CALLBACK(compact_bind), tab);
    GtkWidget *compact = gtk_grid_view_new(
        GTK_SELECTION_MODEL(g_object_ref(tab->selection)), compact_factory);
    gtk_grid_view_set_min_columns(GTK_GRID_VIEW(compact), 1);
    gtk_grid_view_set_max_columns(GTK_GRID_VIEW(compact), 8);
    gtk_widget_add_css_class(compact, "pf-compact");
    g_signal_connect(compact, "activate", G_CALLBACK(on_activate_item), tab);
    add_context_menu(compact, tab);
    add_drop_target(compact, tab);
    GtkWidget *compact_scroll = gtk_scrolled_window_new();
    gtk_widget_add_css_class(compact_scroll, "pf-scroll");
    gtk_widget_set_vexpand(compact_scroll, TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(compact_scroll), compact);

    tab->views[VIEW_LIST] = list;
    tab->views[VIEW_ICONS] = grid;
    tab->views[VIEW_COMPACT] = compact;
    tab->view_stack = gtk_stack_new();
    gtk_widget_add_css_class(tab->view_stack, "pf-view-stack");
    gtk_stack_add_named(GTK_STACK(tab->view_stack), list_area, "list");
    gtk_stack_add_named(GTK_STACK(tab->view_stack), grid_scroll, "icons");
    gtk_stack_add_named(GTK_STACK(tab->view_stack), compact_scroll, "compact");
    gtk_stack_set_transition_type(GTK_STACK(tab->view_stack),
        GTK_STACK_TRANSITION_TYPE_NONE);
    gtk_stack_set_visible_child_name(GTK_STACK(tab->view_stack),
        view_mode_name(tab->view_mode));
    tab->page = gtk_overlay_new();
    gtk_overlay_set_child(GTK_OVERLAY(tab->page), tab->view_stack);
    tab->empty = gtk_box_new(GTK_ORIENTATION_VERTICAL, 6);
    gtk_widget_add_css_class(tab->empty, "pf-empty");
    gtk_widget_set_can_target(tab->empty, FALSE);
    gtk_widget_set_halign(tab->empty, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(tab->empty, GTK_ALIGN_CENTER);
    tab->empty_icon = gtk_image_new();
    gtk_image_set_pixel_size(GTK_IMAGE(tab->empty_icon), 52);
    tab->empty_title = plume_label("", "plume-heading");
    tab->empty_hint = plume_label("", "pf-muted");
    gtk_label_set_xalign(GTK_LABEL(tab->empty_title), 0.5f);
    gtk_label_set_xalign(GTK_LABEL(tab->empty_hint), 0.5f);
    gtk_label_set_wrap(GTK_LABEL(tab->empty_hint), TRUE);
    gtk_label_set_wrap_mode(GTK_LABEL(tab->empty_hint), PANGO_WRAP_WORD_CHAR);
    gtk_label_set_max_width_chars(GTK_LABEL(tab->empty_hint), 48);
    gtk_label_set_justify(GTK_LABEL(tab->empty_hint), GTK_JUSTIFY_CENTER);
    gtk_box_append(GTK_BOX(tab->empty), tab->empty_icon);
    gtk_box_append(GTK_BOX(tab->empty), tab->empty_title);
    gtk_box_append(GTK_BOX(tab->empty), tab->empty_hint);
    gtk_overlay_add_overlay(GTK_OVERLAY(tab->page), tab->empty);
    gtk_stack_add_child(GTK_STACK(app->pages), tab->page);

    GtkWidget *tab_box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *button = gtk_button_new();
    gtk_widget_add_css_class(button, "pf-tab");
    GtkWidget *tab_icon = gtk_image_new_from_icon_name("folder-symbolic");
    gtk_box_append(GTK_BOX(tab_box), tab_icon);
    char *name = display_title_for_file(file);
    tab->tab_label = gtk_label_new(name);
    gtk_label_set_ellipsize(GTK_LABEL(tab->tab_label), PANGO_ELLIPSIZE_END);
    gtk_widget_set_size_request(tab->tab_label, 72, -1);
    gtk_box_append(GTK_BOX(tab_box), tab->tab_label);
    g_free(name);
    gtk_button_set_child(GTK_BUTTON(button), tab_box);
    g_signal_connect(button, "clicked", G_CALLBACK(on_tab_clicked), tab);
    tab->tab_button = button;
    GtkWidget *holder = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(holder, "pf-tab-holder");
    gtk_box_append(GTK_BOX(holder), button);
    GtkWidget *close = icon_button("window-close-symbolic", "Закрыть вкладку");
    gtk_widget_add_css_class(close, "pf-tab-close");
    g_signal_connect(close, "clicked", G_CALLBACK(on_tab_close), tab);
    gtk_box_append(GTK_BOX(holder), close);
    gtk_box_append(GTK_BOX(app->tabs_box), holder);
    g_object_set_data(G_OBJECT(tab->tab_button), "holder", holder);

    g_signal_connect(tab->filtered, "items-changed", G_CALLBACK(on_items_changed), tab);
    g_signal_connect(tab->selection, "selection-changed", G_CALLBACK(on_selection_changed), tab);
    g_signal_connect(tab->directory, "notify::loading", G_CALLBACK(on_loading_changed), tab);
    g_signal_connect(tab->directory, "notify::error", G_CALLBACK(on_loading_changed), tab);
    g_ptr_array_add(app->tabs, tab);
    request_free_space(tab);
    set_active_tab(app, tab);
}

static void close_tab(FileApp *app, FileTab *tab) {
    guint index = 0;
    while (index < app->tabs->len && g_ptr_array_index(app->tabs, index) != tab) index++;
    if (index == app->tabs->len) return;
    if (app->tabs->len == 1) {
        gtk_window_close(GTK_WINDOW(app->window));
        return;
    }
    FileTab *next = app->active == tab ? g_ptr_array_index(app->tabs,
        index ? index - 1 : index + 1) : app->active;
    if (next != tab) set_active_tab(app, next);
    gtk_box_remove(GTK_BOX(app->tabs_box),
        g_object_get_data(G_OBJECT(tab->tab_button), "holder"));
    gtk_stack_remove(GTK_STACK(app->pages), tab->page);
    g_ptr_array_remove_index(app->tabs, index);
    free_tab(tab);
}

static void free_tab(FileTab *tab) {
    g_signal_handlers_disconnect_by_data(tab->filtered, tab);
    g_signal_handlers_disconnect_by_data(tab->selection, tab);
    g_signal_handlers_disconnect_by_data(tab->directory, tab);
    g_ptr_array_unref(tab->history);
    g_clear_object(&tab->location);
    g_free(tab->search);
    g_free(tab->search_folded);
    g_object_unref(tab->selection);
    g_object_unref(tab->sorted);
    g_object_unref(tab->sorter);
    g_object_unref(tab->filtered);
    g_object_unref(tab->filter);
    g_object_unref(tab->directory);
    g_free(tab);
}

static void show_message(FileApp *app, const char *message) {
    GtkAlertDialog *dialog = gtk_alert_dialog_new("%s", message);
    gtk_alert_dialog_show(dialog, GTK_WINDOW(app->window));
    g_object_unref(dialog);
}

static void file_job_free(gpointer data) {
    FileJob *job = data;
    g_mutex_clear(&job->lock);
    if (job->files) g_ptr_array_unref(job->files);
    g_clear_object(&job->destination);
    g_free(job->name);
    g_free(job);
}

static gboolean name_available(GFile *file) {
    /* Count dangling links as existing. The final create/move also rejects
     * conflicts, and reports permission or I/O errors to the user. */
    return g_file_query_file_type(file, G_FILE_QUERY_INFO_NOFOLLOW_SYMLINKS, NULL) ==
        G_FILE_TYPE_UNKNOWN;
}

static GFile *unique_destination(GFile *directory, GFile *source) {
    char *basename = g_file_get_basename(source);
    if (!basename || !*basename || strchr(basename, '/')) {
        g_free(basename);
        return NULL;
    }
    GFile *candidate = g_file_get_child(directory, basename);
    if (name_available(candidate)) {
        g_free(basename);
        return candidate;
    }
    g_object_unref(candidate);
    char *dot = strrchr(basename, '.');
    if (dot == basename) dot = NULL;
    char *stem = dot ? g_strndup(basename, dot - basename) : g_strdup(basename);
    const char *suffix = dot ? dot : "";
    for (guint i = 1; i < 10000; i++) {
        char *name = i == 1 ? g_strdup_printf("%s (копия)%s", stem, suffix) :
            g_strdup_printf("%s (копия %u)%s", stem, i, suffix);
        candidate = g_file_get_child(directory, name);
        g_free(name);
        if (name_available(candidate)) break;
        g_clear_object(&candidate);
    }
    g_free(stem);
    g_free(basename);
    return candidate;
}

static gboolean delete_recursive(GFile *file, GError **error) {
    if (g_file_query_file_type(file, G_FILE_QUERY_INFO_NOFOLLOW_SYMLINKS, NULL) ==
        G_FILE_TYPE_DIRECTORY) {
        GFileEnumerator *enumerator = g_file_enumerate_children(file,
            G_FILE_ATTRIBUTE_STANDARD_NAME, G_FILE_QUERY_INFO_NOFOLLOW_SYMLINKS,
            NULL, error);
        if (!enumerator) return FALSE;
        GFileInfo *info;
        while ((info = g_file_enumerator_next_file(enumerator, NULL, error))) {
            GFile *child = g_file_get_child(file, g_file_info_get_name(info));
            gboolean ok = delete_recursive(child, error);
            g_object_unref(child);
            g_object_unref(info);
            if (!ok) {
                g_object_unref(enumerator);
                return FALSE;
            }
        }
        g_object_unref(enumerator);
        if (error && *error) return FALSE;
    }
    return g_file_delete(file, NULL, error);
}

static gboolean run_archive_command(const char *working_directory,
    const char *const *argv, GError **error) {
    GSubprocessLauncher *launcher = g_subprocess_launcher_new(
        G_SUBPROCESS_FLAGS_STDERR_PIPE | G_SUBPROCESS_FLAGS_STDOUT_SILENCE);
    g_subprocess_launcher_set_cwd(launcher, working_directory);
    GSubprocess *process = g_subprocess_launcher_spawnv(launcher, argv, error);
    g_object_unref(launcher);
    if (!process) return FALSE;
    char *stderr_text = NULL;
    gboolean ok = g_subprocess_communicate_utf8(process, NULL, NULL,
        NULL, &stderr_text, error) && g_subprocess_get_successful(process);
    if (!ok && !*error)
        g_set_error(error, G_IO_ERROR, G_IO_ERROR_FAILED, "%s",
            stderr_text && *stderr_text ? g_strstrip(stderr_text) :
            "Операция с архивом не выполнена.");
    g_free(stderr_text);
    g_object_unref(process);
    return ok;
}

static char *archive_folder_name(const char *basename) {
    const char *extensions[] = { ".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2",
        ".zip", ".7z", ".rar", ".tar", ".gz", ".xz", NULL };
    gsize length = strlen(basename);
    for (guint i = 0; extensions[i]; i++) {
        gsize extension = strlen(extensions[i]);
        if (length > extension &&
            g_ascii_strcasecmp(basename + length - extension, extensions[i]) == 0)
            return g_strndup(basename, length - extension);
    }
    return g_strdup(basename);
}

static gboolean archive_files(FileJob *job, GError **error) {
    char *directory = g_file_get_path(job->destination);
    if (!directory) {
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_NOT_SUPPORTED,
            "Архивы можно создавать только в локальной папке.");
        return FALSE;
    }
    const char *archive_name = (job->name && *job->name) ? job->name : "Архив.zip";
    GFile *base = g_file_get_child(job->destination, archive_name);
    GFile *archive = unique_destination(job->destination, base);
    if (!archive) {
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_EXISTS,
            "Не удалось подобрать имя архива.");
        g_object_unref(base);
        g_free(directory);
        return FALSE;
    }
    /* bsdtar truncates existing files. Publish the completed archive with a
     * non-replacing move so a concurrent file creation cannot lose data. */
    g_autofree char *temp = g_build_filename(directory, ".plume-archive-XXXXXX", NULL);
    if (!g_mkdtemp(temp)) {
        int code = errno;
        g_set_error_literal(error, G_IO_ERROR, g_io_error_from_errno(code), g_strerror(code));
        g_object_unref(base);
        g_object_unref(archive);
        g_free(directory);
        return FALSE;
    }
    char *archive_path = g_build_filename(temp, archive_name, NULL);
    g_autoptr(GFile) staged = g_file_new_for_path(archive_path);
    const char **argv = g_new0(const char *, job->files->len + 7);
    argv[0] = "bsdtar";
    argv[1] = "-c";
    argv[2] = "-a";
    argv[3] = "-f";
    argv[4] = archive_path;
    argv[5] = "--";
    gboolean local = TRUE;
    for (guint i = 0; i < job->files->len; i++) {
        GFile *file = g_ptr_array_index(job->files, i);
        GFile *parent = g_file_get_parent(file);
        if (!parent || !g_file_equal(parent, job->destination)) local = FALSE;
        g_clear_object(&parent);
    }
    gboolean ok = FALSE;
    if (!local) g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_NOT_SUPPORTED,
        "Архив можно создать только из файлов одной локальной папки.");
    else {
        for (guint i = 0; i < job->files->len; i++) {
            g_autofree char *name = g_file_get_basename(g_ptr_array_index(job->files, i));
            /* An unprefixed @name instructs bsdtar to read another archive. */
            argv[i + 6] = g_strconcat("./", name, NULL);
        }
        ok = run_archive_command(directory, argv, error);
        if (ok) ok = g_file_move(staged, archive, G_FILE_COPY_NO_FALLBACK_FOR_MOVE,
            NULL, NULL, NULL, error);
        for (guint i = 0; i < job->files->len; i++) g_free((char *)argv[i + 6]);
    }
    if (!ok) g_file_delete(staged, NULL, NULL);
    g_rmdir(temp);
    g_free(argv);
    g_free(archive_path);
    g_object_unref(archive);
    g_object_unref(base);
    g_free(directory);
    return ok;
}

static gboolean extract_archives(FileJob *job, GError **error) {
    char *directory = g_file_get_path(job->destination);
    if (!directory) {
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_NOT_SUPPORTED,
            "Распаковка доступна только в локальной папке.");
        return FALSE;
    }
    for (guint i = 0; i < job->files->len; i++) {
        GFile *file = g_ptr_array_index(job->files, i);
        char *source_path = g_file_get_path(file);
        if (!source_path) {
            g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_NOT_SUPPORTED,
                "Выбранный архив недоступен как локальный файл.");
            g_free(directory);
            return FALSE;
        }
        char *basename = g_file_get_basename(file);
        char *folder_name = archive_folder_name(basename);
        GFile *base = g_file_get_child(job->destination, folder_name);
        GFile *folder = unique_destination(job->destination, base);
        gboolean ok = folder != NULL;
        if (!ok) g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_EXISTS,
            "Не удалось подобрать имя папки для распаковки.");
        else ok = g_file_make_directory(folder, NULL, error);
        char *folder_path = folder ? g_file_get_path(folder) : NULL;
        if (ok) {
            const char *argv[] = { "bsdtar", "-x", "-k", "-f", source_path,
                "-C", folder_path, NULL };
            ok = run_archive_command(directory, argv, error);
        }
        g_free(folder_path);
        g_clear_object(&folder);
        g_object_unref(base);
        g_free(folder_name);
        g_free(basename);
        g_free(source_path);
        if (!ok) {
            g_free(directory);
            return FALSE;
        }
    }
    g_free(directory);
    return TRUE;
}

static void transfer_progress(goffset bytes, goffset total, gpointer data) {
    FileJob *job = data;
    g_mutex_lock(&job->lock);
    job->bytes = bytes;
    job->total = total;
    g_mutex_unlock(&job->lock);
}

static gboolean refresh_transfer(gpointer data) {
    FileJob *job = data;
    g_mutex_lock(&job->lock);
    goffset bytes = job->bytes, total = job->total;
    guint index = job->item;
    g_mutex_unlock(&job->lock);
    g_autofree char *name = display_title_for_file(g_ptr_array_index(job->files, index));
    g_autofree char *size = total > 0 ? g_format_size(total) : NULL;
    g_autofree char *text = g_strdup_printf("%s %u/%u · %s%s%s",
        job->kind == JOB_MOVE ? "Перемещение" : "Копирование", index + 1, job->files->len,
        name, size ? " · " : "", size ? size : "");
    gtk_label_set_text(GTK_LABEL(job->label), text);
    if (total > 0)
        gtk_progress_bar_set_fraction(GTK_PROGRESS_BAR(job->progress), CLAMP((double)bytes / total, 0, 1));
    else gtk_progress_bar_pulse(GTK_PROGRESS_BAR(job->progress));
    gtk_widget_set_visible(job->row, TRUE);
    return G_SOURCE_CONTINUE;
}

static void cancel_transfer(GtkButton *button, gpointer data) {
    gtk_widget_set_sensitive(GTK_WIDGET(button), FALSE);
    g_cancellable_cancel(data);
}

static void show_transfer(FileJob *job, GCancellable *cancel) {
    FileApp *app = job->app;
    job->row = g_object_ref_sink(gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12));
    gtk_widget_add_css_class(job->row, "pf-status");
    job->label = plume_label(NULL, NULL);
    gtk_label_set_ellipsize(GTK_LABEL(job->label), PANGO_ELLIPSIZE_MIDDLE);
    gtk_widget_set_hexpand(job->label, TRUE);
    job->progress = gtk_progress_bar_new();
    gtk_widget_set_tooltip_text(job->progress, "Ход передачи текущего файла");
    gtk_widget_set_valign(job->progress, GTK_ALIGN_CENTER);
    GtkWidget *button = plume_icon_button("process-stop-symbolic",
        "Остановить передачу. Готовые копии останутся на месте");
    g_signal_connect_object(button, "clicked", G_CALLBACK(cancel_transfer), cancel, 0);
    gtk_box_append(GTK_BOX(job->row), job->label);
    gtk_box_append(GTK_BOX(job->row), job->progress);
    gtk_box_append(GTK_BOX(job->row), button);
    gtk_widget_set_visible(job->row, FALSE);
    gtk_box_append(GTK_BOX(app->transfers), job->row);
    app->running_transfers = g_list_prepend(app->running_transfers, job);
    /* Coalesce worker updates and avoid flashing rows for instant renames. */
    job->timer = g_timeout_add(200, refresh_transfer, job);
}

static void file_job_thread(GTask *task, gpointer source_object,
    gpointer task_data, GCancellable *cancellable) {
    (void)source_object;
    FileJob *job = task_data;
    GError *error = NULL;
    if (job->kind == JOB_MKDIR) {
        GFile *folder = g_file_get_child(job->destination, job->name);
        gboolean ok = g_file_make_directory(folder, NULL, &error);
        g_object_unref(folder);
        if (ok) g_task_return_boolean(task, TRUE);
        else g_task_return_error(task, error);
        return;
    }
    if (job->kind == JOB_ARCHIVE || job->kind == JOB_EXTRACT) {
        gboolean ok = job->kind == JOB_ARCHIVE ?
            archive_files(job, &error) : extract_archives(job, &error);
        if (ok) g_task_return_boolean(task, TRUE);
        else g_task_return_error(task, error);
        return;
    }
    if (job->kind == JOB_EMPTY_TRASH) {
        GFile *trash = g_file_new_for_uri("trash:///");
        GFileEnumerator *enumerator = g_file_enumerate_children(trash,
            G_FILE_ATTRIBUTE_STANDARD_NAME, G_FILE_QUERY_INFO_NONE,
            NULL, &error);
        if (enumerator) {
            GFileInfo *info;
            while ((info = g_file_enumerator_next_file(enumerator, NULL, &error))) {
                GFile *child = g_file_get_child(trash, g_file_info_get_name(info));
                gboolean ok = delete_recursive(child, &error);
                g_object_unref(child);
                g_object_unref(info);
                if (!ok) break;
            }
            g_object_unref(enumerator);
        }
        g_object_unref(trash);
        if (error) g_task_return_error(task, error);
        else g_task_return_boolean(task, TRUE);
        return;
    }
    for (guint i = 0; i < job->files->len; i++) {
        GFile *file = g_ptr_array_index(job->files, i);
        gboolean ok = FALSE;
        if (g_task_return_error_if_cancelled(task)) return;
        if (job->kind == JOB_TRASH) ok = g_file_trash(file, NULL, &error);
        else if (job->kind == JOB_DELETE) ok = delete_recursive(file, &error);
        else if (job->kind == JOB_RESTORE) {
            GFileInfo *info = g_file_query_info(file, G_FILE_ATTRIBUTE_TRASH_ORIG_PATH,
                G_FILE_QUERY_INFO_NONE, NULL, &error);
            if (info) {
                const char *path = g_file_info_get_attribute_byte_string(info,
                    G_FILE_ATTRIBUTE_TRASH_ORIG_PATH);
                if (path) {
                    GFile *target = g_file_new_for_path(path);
                    ok = g_file_move(file, target, G_FILE_COPY_NOFOLLOW_SYMLINKS,
                        NULL, NULL, NULL, &error);
                    g_object_unref(target);
                } else g_set_error_literal(&error, G_IO_ERROR, G_IO_ERROR_NOT_FOUND,
                    "Исходное расположение файла неизвестно.");
                g_object_unref(info);
            }
        }
        else if (job->kind == JOB_RENAME) {
            GFile *parent = g_file_get_parent(file);
            GFile *target = g_file_get_child(parent, job->name);
            ok = g_file_equal(file, target) ||
                g_file_move(file, target, G_FILE_COPY_NOFOLLOW_SYMLINKS,
                    NULL, NULL, NULL, &error);
            g_object_unref(target);
            g_object_unref(parent);
        } else {
            g_mutex_lock(&job->lock);
            job->item = i;
            job->bytes = job->total = 0;
            g_mutex_unlock(&job->lock);
            GFile *parent = g_file_get_parent(file);
            if (g_file_equal(job->destination, file) ||
                g_file_has_prefix(job->destination, file)) {
                g_set_error_literal(&error, G_IO_ERROR, G_IO_ERROR_INVALID_ARGUMENT,
                    "Нельзя поместить папку внутрь неё самой.");
            } else if (job->kind == JOB_MOVE && parent &&
                g_file_equal(parent, job->destination)) {
                ok = TRUE;
            } else {
                GFile *target = unique_destination(job->destination, file);
                if (!target) {
                    g_set_error_literal(&error, G_IO_ERROR, G_IO_ERROR_EXISTS,
                        "Не удалось подобрать свободное имя файла.");
                } else {
                    ok = plume_file_transfer(file, target, job->kind == JOB_MOVE,
                        cancellable, transfer_progress, job, &error);
                }
                g_clear_object(&target);
            }
            g_clear_object(&parent);
        }
        if (!ok) {
            g_task_return_error(task, error);
            return;
        }
    }
    g_task_return_boolean(task, TRUE);
}

static void on_job_finished(GObject *object, GAsyncResult *result, gpointer user_data) {
    (void)object;
    FileApp *app = user_data;
    GError *error = NULL;
    gboolean ok = g_task_propagate_boolean(G_TASK(result), &error);
    FileJob *job = g_task_get_task_data(G_TASK(result));
    if (job->row) {
        g_source_remove(job->timer);
        app->running_transfers = g_list_remove(app->running_transfers, job);
        if (app->window) gtk_box_remove(GTK_BOX(app->transfers), job->row);
        g_clear_object(&job->row);
    }
    if (!ok) {
        if (!g_error_matches(error, G_IO_ERROR, G_IO_ERROR_CANCELLED)) {
            if (app->window) show_message(app, error->message);
            else {
                g_autoptr(GNotification) note = g_notification_new("Операция с файлами не завершена");
                g_notification_set_body(note, error->message);
                g_application_send_notification(G_APPLICATION(app->application), NULL, note);
            }
        }
        g_clear_error(&error);
    } else if (job->kind == JOB_MOVE && app->clipboard_cut &&
            job->files == app->clipboard_files) {
        GdkClipboard *clipboard = gdk_display_get_clipboard(gdk_display_get_default());
        if (gdk_clipboard_get_content(clipboard) == app->clipboard_provider)
            gdk_clipboard_set_content(clipboard, NULL);
        g_clear_object(&app->clipboard_provider);
        g_clear_pointer(&app->clipboard_files, g_ptr_array_unref);
        app->clipboard_cut = FALSE;
    }
    if (app->window) {
        for (guint i = 0; i < app->tabs->len; i++) {
            FileTab *tab = g_ptr_array_index(app->tabs, i);
            /* Reloading during pending monitor events can list each new file
             * twice. Local directories are already watched by GtkDirectoryList. */
            if (!g_file_is_native(tab->location)) {
                gtk_directory_list_set_file(tab->directory, NULL);
                gtk_directory_list_set_file(tab->directory, tab->location);
            }
        }
        if (app->active) request_free_space(app->active);
        update_status(app);
    }
    g_application_release(G_APPLICATION(app->application));
}

static void start_job(FileApp *app, JobKind kind, GPtrArray *files,
    GFile *destination, const char *name) {
    FileJob *job = g_new0(FileJob, 1);
    job->app = app;
    job->kind = kind;
    job->files = files;
    job->destination = destination ? g_object_ref(destination) : NULL;
    job->name = g_strdup(name);
    g_mutex_init(&job->lock);
    g_application_hold(G_APPLICATION(app->application));
    g_autoptr(GCancellable) cancel = NULL;
    if ((kind == JOB_COPY || kind == JOB_MOVE) && files && files->len) {
        cancel = g_cancellable_new();
        show_transfer(job, cancel);
    } else gtk_label_set_text(GTK_LABEL(app->status), "Выполняется операция с файлами…");
    GTask *task = g_task_new(NULL, cancel, on_job_finished, app);
    g_task_set_check_cancellable(task, FALSE);
    g_task_set_task_data(task, job, file_job_free);
    g_task_run_in_thread(task, file_job_thread);
    g_object_unref(task);
}

static void copy_selection(FileApp *app, gboolean cut) {
    if (!app->active) return;
    GPtrArray *files = selected_files(app->active);
    if (!files->len) {
        g_ptr_array_unref(files);
        return;
    }
    g_autoptr(GString) uris = g_string_new(NULL);
    g_autoptr(GString) gnome = g_string_new(cut ? "cut" : "copy");
    for (guint i = 0; i < files->len; i++) {
        g_autofree char *uri = g_file_get_uri(g_ptr_array_index(files, i));
        g_string_append_printf(uris, "%s\r\n", uri);
        g_string_append_printf(gnome, "\n%s", uri);
    }
    g_autoptr(GBytes) gnome_bytes = g_bytes_new(gnome->str, gnome->len);
    g_autoptr(GBytes) uri_bytes = g_bytes_new(uris->str, uris->len);
    GdkContentProvider *providers[] = {
        gdk_content_provider_new_for_bytes("x-special/gnome-copied-files",
            gnome_bytes),
        gdk_content_provider_new_for_bytes("text/uri-list",
            uri_bytes),
        gdk_content_provider_new_typed(G_TYPE_STRING, uris->str)
    };
    /* The union takes ownership of every provider, including the text one. */
    g_autoptr(GdkContentProvider) provider = gdk_content_provider_new_union(providers,
        G_N_ELEMENTS(providers));
    if (!gdk_clipboard_set_content(gtk_widget_get_clipboard(app->window), provider)) {
        g_ptr_array_unref(files);
        show_message(app, "Не удалось поместить файлы в буфер обмена.");
        return;
    }
    g_set_object(&app->clipboard_provider, provider);
    g_clear_pointer(&app->clipboard_files, g_ptr_array_unref);
    app->clipboard_files = files;
    app->clipboard_cut = cut;
    gtk_label_set_text(GTK_LABEL(app->status), cut ?
        "Готово к перемещению" : "Скопировано в буфер");
}

static void copy_paths(FileApp *app) {
    if (!app->active) return;
    g_autoptr(GPtrArray) files = selected_files(app->active);
    if (!files->len) g_ptr_array_add(files, g_object_ref(app->active->location));
    g_autoptr(GString) paths = g_string_new(NULL);
    for (guint i = 0; i < files->len; i++) {
        g_autofree char *path = g_file_get_parse_name(g_ptr_array_index(files, i));
        if (i) g_string_append_c(paths, '\n');
        g_string_append(paths, path);
    }
    gdk_clipboard_set_text(gtk_widget_get_clipboard(app->window), paths->str);
    gtk_label_set_text(GTK_LABEL(app->status), files->len == 1 ? "Путь скопирован" : "Пути скопированы");
}

enum { PASTE_LIMIT = 4 * 1024 * 1024 };

typedef struct {
    FileApp *app;
    GFile *destination;
    GCancellable *cancel;
    gboolean gnome_files;
    char *content;
} PasteRequest;

static void finish_paste(PasteRequest *request, const char *error) {
    FileApp *app = request->app;
    if (app->pending_paste == request->cancel) {
        app->pending_paste = NULL;
        if (error && app->window) show_message(app, error);
    }
    g_object_unref(request->cancel);
    g_object_unref(request->destination);
    g_free(request->content);
    g_free(request);
}

static void cancel_paste(FileApp *app) {
    GCancellable *cancel = g_steal_pointer(&app->pending_paste);
    if (cancel) g_cancellable_cancel(cancel);
}

static void clipboard_files_ready(GObject *source, GAsyncResult *result, gpointer data) {
    PasteRequest *request = data;
    g_autoptr(GError) error = NULL;
    gsize count = 0;
    gboolean success = g_input_stream_read_all_finish(G_INPUT_STREAM(source), result, &count, &error);
    if (!success || g_cancellable_is_cancelled(request->cancel)) {
        finish_paste(request, error ? error->message : NULL);
        return;
    }
    if (count > PASTE_LIMIT || !g_utf8_validate(request->content, count, NULL)) {
        finish_paste(request, "Список файлов слишком большой или повреждён.");
        return;
    }
    request->content[count] = '\0';
    gboolean cut = request->gnome_files && g_str_has_prefix(request->content, "cut\n");
    g_autoptr(GPtrArray) files = g_ptr_array_new_with_free_func(g_object_unref);
    g_auto(GStrv) lines = g_strsplit(request->content, "\n", -1);
    for (guint i = 0; lines[i]; i++) {
        char *line = g_strstrip(lines[i]);
        if (g_str_has_prefix(line, "file://") ||
            g_str_has_prefix(line, "smb://") ||
            g_str_has_prefix(line, "sftp://"))
            g_ptr_array_add(files, g_file_new_for_uri(line));
    }
    if (!files->len) {
        finish_paste(request, "В буфере нет файлов для вставки.");
        return;
    }
    start_job(request->app, cut ? JOB_MOVE : JOB_COPY, g_steal_pointer(&files),
        request->destination, NULL);
    finish_paste(request, NULL);
}

static void on_external_clipboard(GObject *source, GAsyncResult *result, gpointer data) {
    PasteRequest *request = data;
    g_autoptr(GError) error = NULL;
    const char *mime_type = NULL;
    g_autoptr(GInputStream) stream = gdk_clipboard_read_finish(GDK_CLIPBOARD(source),
        result, &mime_type, &error);
    if (!stream || g_cancellable_is_cancelled(request->cancel)) {
        finish_paste(request, error ? error->message : "Буфер обмена пуст.");
        return;
    }
    request->gnome_files = g_strcmp0(mime_type, "x-special/gnome-copied-files") == 0;
    /* One extra byte detects a truncated list before starting any moves. */
    request->content = g_malloc(PASTE_LIMIT + 1);
    g_input_stream_read_all_async(stream, request->content, PASTE_LIMIT + 1,
        G_PRIORITY_DEFAULT, request->cancel, clipboard_files_ready, request);
}

static void paste_files(FileApp *app) {
    if (!app->active) return;
    cancel_paste(app);
    GdkClipboard *clipboard = gdk_display_get_clipboard(gdk_display_get_default());
    if (!app->clipboard_files || !app->clipboard_files->len ||
        gdk_clipboard_get_content(clipboard) != app->clipboard_provider) {
        const char *types[] = { "x-special/gnome-copied-files",
            "text/uri-list", "text/plain;charset=utf-8", "text/plain", NULL };
        PasteRequest *request = g_new0(PasteRequest, 1);
        request->app = app;
        request->destination = g_object_ref(app->active->location);
        app->pending_paste = request->cancel = g_cancellable_new();
        gdk_clipboard_read_async(clipboard, types, G_PRIORITY_DEFAULT,
            request->cancel, on_external_clipboard, request);
        return;
    }
    start_job(app, app->clipboard_cut ? JOB_MOVE : JOB_COPY, g_ptr_array_ref(app->clipboard_files),
        app->active->location, NULL);
}

typedef struct {
    FileApp *app;
    GPtrArray *files;
} DeleteRequest;

static void on_delete_confirmed(GObject *object, GAsyncResult *result,
    gpointer user_data) {
    DeleteRequest *request = user_data;
    GError *error = NULL;
    int choice = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(object), result, &error);
    if (!error && choice == 1)
        start_job(request->app, JOB_DELETE, g_ptr_array_ref(request->files), NULL, NULL);
    g_clear_error(&error);
    g_ptr_array_unref(request->files);
    g_free(request);
}

static void delete_selection(FileApp *app, gboolean permanent) {
    if (!app->active) return;
    GPtrArray *files = selected_files(app->active);
    if (!files->len) {
        g_ptr_array_unref(files);
        return;
    }
    if (g_file_has_uri_scheme(app->active->location, "trash")) permanent = TRUE;
    if (!permanent) {
        start_job(app, JOB_TRASH, files, NULL, NULL);
        return;
    }
    GtkAlertDialog *dialog = gtk_alert_dialog_new("Удалить выбранные файлы навсегда?");
    const char *buttons[] = { "Отмена", "Удалить", NULL };
    gtk_alert_dialog_set_buttons(dialog, buttons);
    gtk_alert_dialog_set_cancel_button(dialog, 0);
    gtk_alert_dialog_set_default_button(dialog, 0);
    DeleteRequest *request = g_new0(DeleteRequest, 1);
    request->app = app;
    request->files = files;
    gtk_alert_dialog_choose(dialog, GTK_WINDOW(app->window), NULL,
        on_delete_confirmed, request);
    g_object_unref(dialog);
}

static void restore_selection(FileApp *app) {
    if (!app->active || !g_file_has_uri_scheme(app->active->location, "trash")) {
        show_message(app, "Восстановление доступно в корзине.");
        return;
    }
    GPtrArray *files = selected_files(app->active);
    if (files->len) start_job(app, JOB_RESTORE, files, NULL, NULL);
    else g_ptr_array_unref(files);
}

static void on_empty_confirmed(GObject *object, GAsyncResult *result,
    gpointer user_data) {
    FileApp *app = user_data;
    GError *error = NULL;
    int choice = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(object), result, &error);
    if (!error && choice == 1)
        start_job(app, JOB_EMPTY_TRASH, NULL, NULL, NULL);
    g_clear_error(&error);
}

static void empty_trash(FileApp *app) {
    GtkAlertDialog *dialog = gtk_alert_dialog_new("Очистить корзину навсегда?");
    const char *buttons[] = { "Отмена", "Очистить", NULL };
    gtk_alert_dialog_set_buttons(dialog, buttons);
    gtk_alert_dialog_set_cancel_button(dialog, 0);
    gtk_alert_dialog_set_default_button(dialog, 0);
    gtk_alert_dialog_choose(dialog, GTK_WINDOW(app->window), NULL,
        on_empty_confirmed, app);
    g_object_unref(dialog);
}

typedef struct {
    FileApp *app;
    GtkWidget *window;
    GtkWidget *entry;
    GPtrArray *files;
    GFile *directory;
    JobKind kind;
} NameRequest;

static void name_request_free(NameRequest *request) {
    g_clear_pointer(&request->files, g_ptr_array_unref);
    g_clear_object(&request->directory);
    g_free(request);
}

static void on_name_cancel(GtkButton *button, gpointer user_data) {
    (void)button;
    NameRequest *request = user_data;
    gtk_window_destroy(GTK_WINDOW(request->window));
}

static void on_name_destroy(GtkWidget *window, gpointer user_data) {
    (void)window;
    name_request_free(user_data);
}

static void on_name_accept(GtkButton *button, gpointer user_data) {
    (void)button;
    NameRequest *request = user_data;
    const char *name = gtk_editable_get_text(GTK_EDITABLE(request->entry));
    if (!*name || strchr(name, '/') || g_str_equal(name, ".") ||
        g_str_equal(name, "..")) {
        show_message(request->app, "Укажи допустимое имя без символа «/».");
        return;
    }
    start_job(request->app, request->kind,
        request->files ? g_ptr_array_ref(request->files) : NULL,
        request->directory, name);
    gtk_window_destroy(GTK_WINDOW(request->window));
}

static void ask_name(FileApp *app, JobKind kind) {
    if (!app->active) return;
    GPtrArray *files = NULL;
    char *initial = NULL;
    if (kind == JOB_RENAME) {
        files = selected_files(app->active);
        if (files->len != 1) {
            show_message(app, "Для переименования выбери один файл.");
            g_ptr_array_unref(files);
            return;
        }
        initial = g_file_get_basename(g_ptr_array_index(files, 0));
    }
    NameRequest *request = g_new0(NameRequest, 1);
    request->app = app;
    request->kind = kind;
    request->files = files;
    request->directory = g_object_ref(app->active->location);
    GtkWidget *window = plume_dialog_window(app->window,
        kind == JOB_MKDIR ? "Новая папка" : "Переименовать", 360, -1);
    gtk_widget_add_css_class(window, "pf-dialog");
    request->window = window;
    g_signal_connect(window, "destroy", G_CALLBACK(on_name_destroy), request);
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_set_margin_top(box, 20);
    gtk_widget_set_margin_bottom(box, 20);
    gtk_widget_set_margin_start(box, 20);
    gtk_widget_set_margin_end(box, 20);
    gtk_window_set_child(GTK_WINDOW(window), box);
    GtkWidget *label = gtk_label_new(kind == JOB_MKDIR ?
        "Название новой папки" : "Новое имя файла");
    gtk_label_set_xalign(GTK_LABEL(label), 0);
    gtk_box_append(GTK_BOX(box), label);
    request->entry = gtk_entry_new();
    gtk_editable_set_text(GTK_EDITABLE(request->entry),
        initial ? initial : "Новая папка");
    gtk_box_append(GTK_BOX(box), request->entry);
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_halign(actions, GTK_ALIGN_END);
    GtkWidget *cancel = gtk_button_new_with_label("Отмена");
    GtkWidget *accept = gtk_button_new_with_label("Готово");
    gtk_widget_add_css_class(accept, "suggested-action");
    g_signal_connect(cancel, "clicked", G_CALLBACK(on_name_cancel), request);
    g_signal_connect(accept, "clicked", G_CALLBACK(on_name_accept), request);
    gtk_box_append(GTK_BOX(actions), cancel);
    gtk_box_append(GTK_BOX(actions), accept);
    gtk_box_append(GTK_BOX(box), actions);
    gtk_window_set_default_widget(GTK_WINDOW(window), accept);
    gtk_window_present(GTK_WINDOW(window));
    gtk_widget_grab_focus(request->entry);
    g_free(initial);
}

static void count_dir_size_recursive(GFile *dir, guint64 *total_size,
    guint *file_count, guint *dir_count, guint depth) {
    if (depth > 16) return;
    GFileEnumerator *en = g_file_enumerate_children(dir,
        "standard::name,standard::type,standard::size",
        G_FILE_QUERY_INFO_NOFOLLOW_SYMLINKS, NULL, NULL);
    if (!en) return;
    GFileInfo *ci;
    while ((ci = g_file_enumerator_next_file(en, NULL, NULL)) != NULL) {
        if (g_file_info_get_file_type(ci) == G_FILE_TYPE_DIRECTORY) {
            (*dir_count)++;
            GFile *sub = g_file_get_child(dir, g_file_info_get_name(ci));
            count_dir_size_recursive(sub, total_size, file_count, dir_count, depth + 1);
            g_object_unref(sub);
        } else {
            (*file_count)++;
            *total_size += (guint64)g_file_info_get_size(ci);
        }
        g_object_unref(ci);
    }
    g_object_unref(en);
}

static void format_unix_mode(guint32 mode, char out[11]) {
    const char *rwx = "rwx";
    out[0] = S_ISDIR(mode) ? 'd' : (S_ISLNK(mode) ? 'l' : '-');
    for (int i = 0; i < 9; i++) {
        out[1 + i] = (mode & (1u << (8 - i))) ? rwx[i % 3] : '-';
    }
    out[10] = '\0';
}

static void on_prop_exec_toggled(GtkCheckButton *cb, gpointer user_data) {
    const char *path = user_data;
    if (!path) return;
    struct stat st;
    if (stat(path, &st) != 0) return;
    mode_t mode = st.st_mode & 07777;
    if (gtk_check_button_get_active(cb)) mode |= 0111;
    else mode &= ~((mode_t)0111);
    chmod(path, mode);
    GtkWidget *lbl = g_object_get_data(G_OBJECT(cb), "perm-label");
    if (lbl) {
        char perms[11];
        format_unix_mode((guint32)mode, perms);
        char *txt = g_strdup_printf("%s (%04o)", perms, (unsigned)(mode & 0777));
        gtk_label_set_text(GTK_LABEL(lbl), txt);
        g_free(txt);
    }
}

static GtkWidget *make_prop_row(const char *key, const char *val) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *k = gtk_label_new(key);
    gtk_label_set_xalign(GTK_LABEL(k), 0.0f);
    gtk_widget_set_size_request(k, 110, -1);
    gtk_widget_set_opacity(k, 0.72);
    GtkWidget *v = gtk_label_new(val);
    gtk_label_set_xalign(GTK_LABEL(v), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(v), TRUE);
    gtk_label_set_selectable(GTK_LABEL(v), TRUE);
    gtk_widget_set_hexpand(v, TRUE);
    gtk_box_append(GTK_BOX(row), k);
    gtk_box_append(GTK_BOX(row), v);
    return row;
}

static void show_properties(FileApp *app) {
    if (!app->active) return;
    GPtrArray *files = selected_files(app->active);
    if (!files->len) {
        g_ptr_array_unref(files);
        return;
    }
    if (files->len > 1) {
        guint64 sum = 0;
        for (guint i = 0; i < files->len; i++) {
            GFileInfo *fi = g_file_query_info(g_ptr_array_index(files, i),
                "standard::size", G_FILE_QUERY_INFO_NONE, NULL, NULL);
            if (fi) {
                sum += (guint64)g_file_info_get_size(fi);
                g_object_unref(fi);
            }
        }
        char *sz = g_format_size(sum);
        char *message = g_strdup_printf("Выбрано объектов: %u\nСуммарный размер файлов: %s",
            files->len, sz);
        show_message(app, message);
        g_free(sz);
        g_free(message);
        g_ptr_array_unref(files);
        return;
    }
    GFile *file = g_ptr_array_index(files, 0);
    GError *error = NULL;
    GFileInfo *info = g_file_query_info(file,
        "standard::display-name,standard::content-type,standard::size,standard::type,time::modified,unix::mode,standard::icon",
        G_FILE_QUERY_INFO_NONE, NULL, &error);
    if (!info) {
        show_message(app, error->message);
        g_clear_error(&error);
        g_ptr_array_unref(files);
        return;
    }

    char *path = g_file_get_parse_name(file);
    char *local_path = g_file_get_path(file);
    gboolean is_dir = (g_file_info_get_file_type(info) == G_FILE_TYPE_DIRECTORY);
    char *size_str = NULL;
    if (is_dir) {
        guint64 total = 0;
        guint fc = 0, dc = 0;
        count_dir_size_recursive(file, &total, &fc, &dc, 0);
        char *fmt = g_format_size(total);
        size_str = g_strdup_printf("%s (%u файлов, %u папок)", fmt, fc, dc);
        g_free(fmt);
    } else {
        size_str = g_format_size(g_file_info_get_size(info));
    }

    char *modified = format_modified(info);
    const char *ctype = g_file_info_get_content_type(info);
    char *type = g_content_type_get_description(ctype ? ctype : "application/octet-stream");
    guint32 umode = g_file_info_has_attribute(info, "unix::mode")
        ? g_file_info_get_attribute_uint32(info, "unix::mode") : 0;
    char perms[11];
    format_unix_mode(umode, perms);
    char *perm_str = g_strdup_printf("%s (%04o)", perms, (unsigned)(umode & 0777));

    GtkWidget *win = plume_dialog_window(app->window, "Свойства", 460, -1);
    gtk_widget_add_css_class(win, "pf-dialog");

    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
    gtk_widget_set_margin_top(box, 20);
    gtk_widget_set_margin_bottom(box, 20);
    gtk_widget_set_margin_start(box, 20);
    gtk_widget_set_margin_end(box, 20);

    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    GIcon *gico = g_file_info_get_icon(info);
    GtkWidget *ico = gico ? gtk_image_new_from_gicon(gico)
                          : gtk_image_new_from_icon_name("text-x-generic");
    gtk_image_set_pixel_size(GTK_IMAGE(ico), 40);
    GtkWidget *name_lbl = gtk_label_new(g_file_info_get_display_name(info));
    gtk_label_set_xalign(GTK_LABEL(name_lbl), 0.0f);
    gtk_label_set_wrap(GTK_LABEL(name_lbl), TRUE);
    gtk_widget_set_hexpand(name_lbl, TRUE);
    gtk_box_append(GTK_BOX(head), ico);
    gtk_box_append(GTK_BOX(head), name_lbl);
    gtk_box_append(GTK_BOX(box), head);

    gtk_box_append(GTK_BOX(box), make_prop_row("Тип:", type));
    gtk_box_append(GTK_BOX(box), make_prop_row("Размер:", size_str));
    gtk_box_append(GTK_BOX(box), make_prop_row("Изменён:", modified));

    GtkWidget *perm_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *pk = gtk_label_new("Права:");
    gtk_label_set_xalign(GTK_LABEL(pk), 0.0f);
    gtk_widget_set_size_request(pk, 110, -1);
    gtk_widget_set_opacity(pk, 0.72);
    GtkWidget *pv = gtk_label_new(perm_str);
    gtk_label_set_xalign(GTK_LABEL(pv), 0.0f);
    gtk_box_append(GTK_BOX(perm_row), pk);
    gtk_box_append(GTK_BOX(perm_row), pv);
    gtk_box_append(GTK_BOX(box), perm_row);

    gtk_box_append(GTK_BOX(box), make_prop_row("Путь:", path));

    if (!is_dir && local_path) {
        GtkWidget *exec_cb = gtk_check_button_new_with_label(
            "Разрешить запуск как программы");
        gtk_check_button_set_active(GTK_CHECK_BUTTON(exec_cb), (umode & 0111) != 0);
        g_object_set_data(G_OBJECT(exec_cb), "perm-label", pv);
        g_object_set_data_full(G_OBJECT(exec_cb), "local-path",
            g_strdup(local_path), g_free);
        g_signal_connect(exec_cb, "toggled",
            G_CALLBACK(on_prop_exec_toggled),
            g_object_get_data(G_OBJECT(exec_cb), "local-path"));
        gtk_box_append(GTK_BOX(box), exec_cb);
    }

    GtkWidget *close_btn = gtk_button_new_with_label("Закрыть");
    gtk_widget_set_halign(close_btn, GTK_ALIGN_END);
    g_signal_connect_swapped(close_btn, "clicked",
        G_CALLBACK(gtk_window_destroy), win);
    gtk_box_append(GTK_BOX(box), close_btn);

    gtk_window_set_child(GTK_WINDOW(win), box);
    gtk_window_present(GTK_WINDOW(win));

    g_free(perm_str);
    g_free(type);
    g_free(modified);
    g_free(size_str);
    g_free(local_path);
    g_free(path);
    g_object_unref(info);
    g_ptr_array_unref(files);
}

typedef struct {
    FileApp *app;
    GtkWidget *window;
    GtkWidget *set_default;
    char *content_type;
    GFile *file;
} OpenWithRequest;

static void on_open_with_destroy(GtkWidget *window, gpointer user_data) {
    (void)window;
    OpenWithRequest *request = user_data;
    g_free(request->content_type);
    g_object_unref(request->file);
    g_free(request);
}

static void on_open_with_clicked(GtkButton *button, gpointer user_data) {
    OpenWithRequest *request = user_data;
    GAppInfo *info = g_object_get_data(G_OBJECT(button), "app-info");
    if (request->set_default && request->content_type &&
        gtk_check_button_get_active(GTK_CHECK_BUTTON(request->set_default))) {
        g_app_info_set_as_default_for_type(info, request->content_type, NULL);
    }
    GList files = { request->file, NULL, NULL };
    GError *error = NULL;
    if (!g_app_info_launch(info, &files, NULL, &error)) {
        show_message(request->app, error->message);
        g_clear_error(&error);
    }
    gtk_window_destroy(GTK_WINDOW(request->window));
}

static void show_open_with(FileApp *app) {
    if (!app->active) return;
    GPtrArray *files = selected_files(app->active);
    if (files->len != 1) {
        show_message(app, "Выбери один файл для открытия.");
        g_ptr_array_unref(files);
        return;
    }
    GFile *file = g_ptr_array_index(files, 0);
    GError *error = NULL;
    GFileInfo *file_info = g_file_query_info(file,
        G_FILE_ATTRIBUTE_STANDARD_CONTENT_TYPE, G_FILE_QUERY_INFO_NONE,
        NULL, &error);
    if (!file_info) {
        show_message(app, error->message);
        g_clear_error(&error);
        g_ptr_array_unref(files);
        return;
    }
    const char *content_type = g_file_info_get_content_type(file_info);
    GList *apps = content_type ? g_app_info_get_all_for_type(content_type) : NULL;
    if (!apps) apps = g_app_info_get_all();
    OpenWithRequest *request = g_new0(OpenWithRequest, 1);
    request->app = app;
    request->file = g_object_ref(file);
    request->content_type = g_strdup(content_type);
    g_object_unref(file_info);
    request->window = plume_dialog_window(app->window, "Открыть с помощью", 420, 400);
    gtk_widget_add_css_class(request->window, "pf-dialog");
    g_signal_connect(request->window, "destroy", G_CALLBACK(on_open_with_destroy), request);
    GtkWidget *outer = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_set_margin_top(outer, 12);
    gtk_widget_set_margin_bottom(outer, 12);
    gtk_widget_set_margin_start(outer, 12);
    gtk_widget_set_margin_end(outer, 12);
    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(scroll, TRUE);
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 5);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), box);
    for (GList *item = apps; item; item = item->next) {
        GAppInfo *info = G_APP_INFO(item->data);
        if (!g_app_info_should_show(info)) continue;
        GtkWidget *button = gtk_button_new();
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
        GIcon *icon = g_app_info_get_icon(info);
        GtkWidget *image = icon ? gtk_image_new_from_gicon(icon) :
            gtk_image_new_from_icon_name("application-x-executable-symbolic");
        gtk_box_append(GTK_BOX(row), image);
        GtkWidget *label = gtk_label_new(g_app_info_get_display_name(info));
        gtk_label_set_xalign(GTK_LABEL(label), 0);
        gtk_box_append(GTK_BOX(row), label);
        gtk_button_set_child(GTK_BUTTON(button), row);
        g_object_set_data_full(G_OBJECT(button), "app-info", g_object_ref(info),
            g_object_unref);
        g_signal_connect(button, "clicked", G_CALLBACK(on_open_with_clicked), request);
        gtk_box_append(GTK_BOX(box), button);
    }
    request->set_default = gtk_check_button_new_with_label(
        "Всегда открывать такие файлы выбранной программой");
    gtk_box_append(GTK_BOX(outer), scroll);
    gtk_box_append(GTK_BOX(outer), request->set_default);
    gtk_window_set_child(GTK_WINDOW(request->window), outer);
    g_list_free_full(apps, g_object_unref);
    g_ptr_array_unref(files);
    gtk_window_present(GTK_WINDOW(request->window));
}

static void open_selected(FileApp *app, gboolean in_new_tab) {
    if (!app->active) return;
    GPtrArray *files = selected_files(app->active);
    for (guint i = 0; i < files->len; i++)
        open_file(app->active, g_ptr_array_index(files, i), in_new_tab);
    g_ptr_array_unref(files);
}

static void duplicate_selected(FileApp *app) {
    if (!app->active) return;
    GPtrArray *files = selected_files(app->active);
    if (!files->len) {
        g_ptr_array_unref(files);
        return;
    }
    start_job(app, JOB_COPY, files, app->active->location, NULL);
}

static void archive_selected(FileApp *app, gboolean extract, const char *name) {
    if (!app->active) return;
    GPtrArray *files = selected_files(app->active);
    if (!files->len) {
        g_ptr_array_unref(files);
        show_message(app, "Сначала выбери файлы.");
        return;
    }
    start_job(app, extract ? JOB_EXTRACT : JOB_ARCHIVE, files,
        app->active->location, name);
}

static void show_path_entry(FileApp *app) {
    if (!app->active) return;
    show_search(app, FALSE);
    g_autofree char *path = g_file_get_parse_name(app->active->location);
    gtk_editable_set_text(GTK_EDITABLE(app->path_entry), path);
    gtk_stack_set_visible_child_name(GTK_STACK(app->path_stack), "entry");
    gtk_widget_grab_focus(app->path_entry);
    gtk_editable_select_region(GTK_EDITABLE(app->path_entry), 0, -1);
}

static void on_path_activate(GtkEntry *entry, gpointer user_data) {
    FileApp *app = user_data;
    const char *text = gtk_editable_get_text(GTK_EDITABLE(entry));
    if (!*text || !app->active) return;
    GFile *file;
    if (g_str_equal(text, "~") || g_str_has_prefix(text, "~/")) {
        g_autoptr(GFile) home = g_file_new_for_path(g_get_home_dir());
        file = text[1] ? g_file_resolve_relative_path(home, text + 2) : g_object_ref(home);
    } else if (g_path_is_absolute(text) || g_uri_peek_scheme(text)) {
        file = g_file_parse_name(text);
    } else {
        file = g_file_resolve_relative_path(app->active->location, text);
    }
    if (g_file_query_file_type(file, G_FILE_QUERY_INFO_NONE, NULL) ==
        G_FILE_TYPE_REGULAR) open_file(app->active, file, FALSE);
    else navigate(app->active, file, TRUE);
    g_object_unref(file);
    gtk_stack_set_visible_child_name(GTK_STACK(app->path_stack), "crumbs");
}

static void on_search_changed(GtkEditable *editable, gpointer user_data) {
    FileApp *app = user_data;
    if (!app->active) return;
    FileTab *tab = app->active;
    const char *query = gtk_editable_get_text(editable);
    g_free(tab->search);
    g_free(tab->search_folded);
    tab->search = g_strdup(query);
    tab->search_folded = *query ? g_utf8_casefold(query, -1) : NULL;
    gtk_filter_changed(GTK_FILTER(app->active->filter), GTK_FILTER_CHANGE_DIFFERENT);
    update_status(app);
}

static void stop_search(GtkSearchEntry *entry, gpointer user_data) {
    FileApp *app = user_data;
    gtk_editable_set_text(GTK_EDITABLE(entry), "");
    show_search(app, FALSE);
    if (app->active) gtk_widget_grab_focus(app->active->views[app->active->view_mode]);
}

static void toggle_search(GtkButton *button, gpointer user_data) {
    (void)button;
    FileApp *app = user_data;
    if (gtk_widget_get_visible(app->search_entry))
        stop_search(GTK_SEARCH_ENTRY(app->search_entry), app);
    else
        gtk_widget_activate_action(app->window, "app.search", NULL);
}

static void on_back(GtkButton *button, gpointer user_data) {
    (void)button;
    FileApp *app = user_data;
    FileTab *tab = app->active;
    if (tab && tab->history_index > 0) {
        tab->history_index--;
        navigate(tab, g_ptr_array_index(tab->history, tab->history_index), FALSE);
        update_location(app);
    }
}

static void on_forward(GtkButton *button, gpointer user_data) {
    (void)button;
    FileApp *app = user_data;
    FileTab *tab = app->active;
    if (tab && tab->history_index + 1 < tab->history->len) {
        tab->history_index++;
        navigate(tab, g_ptr_array_index(tab->history, tab->history_index), FALSE);
        update_location(app);
    }
}

static void on_up(GtkButton *button, gpointer user_data) {
    (void)button;
    FileApp *app = user_data;
    if (!app->active) return;
    GFile *parent = g_file_get_parent(app->active->location);
    if (parent) {
        navigate(app->active, parent, TRUE);
        g_object_unref(parent);
    }
}

static void on_refresh(GtkButton *button, gpointer user_data) {
    (void)button;
    FileApp *app = user_data;
    if (!app->active) return;
    gtk_directory_list_set_file(app->active->directory, NULL);
    gtk_directory_list_set_file(app->active->directory, app->active->location);
}

static void on_view_toggle(GtkButton *button, gpointer user_data) {
    FileApp *app = user_data;
    if (!app->active) return;
    set_view_mode(app, button == GTK_BUTTON(app->grid_button) ?
        VIEW_ICONS : VIEW_LIST);
}

static void on_add_tab(GtkButton *button, gpointer user_data) {
    (void)button;
    FileApp *app = user_data;
    GFile *file = app->active ? g_object_ref(app->active->location) :
        g_file_new_for_path(g_get_home_dir());
    new_tab(app, file);
    g_object_unref(file);
}

static void on_place_clicked(GtkButton *button, gpointer user_data) {
    FileApp *app = user_data;
    if (app->narrow) gtk_menu_button_popdown(GTK_MENU_BUTTON(app->places));
    GFile *file = g_object_get_data(G_OBJECT(button), "file");
    if (app->active) navigate(app->active, file, TRUE);
}

static void add_place(FileApp *app, const char *label, const char *icon,
    GFile *file) {
    GtkWidget *button = gtk_button_new();
    gtk_widget_add_css_class(button, "pf-place");
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *image = gtk_image_new_from_icon_name(icon);
    gtk_box_append(GTK_BOX(row), image);
    GtkWidget *text = gtk_label_new(label);
    gtk_label_set_xalign(GTK_LABEL(text), 0);
    gtk_box_append(GTK_BOX(row), text);
    gtk_button_set_child(GTK_BUTTON(button), row);
    g_object_set_data_full(G_OBJECT(button), "file", g_object_ref(file), g_object_unref);
    g_signal_connect(button, "clicked", G_CALLBACK(on_place_clicked), app);
    gtk_box_append(GTK_BOX(app->sidebar), button);
}

static void add_user_place(FileApp *app, const char *label, const char *icon,
    GUserDirectory directory) {
    const char *path = g_get_user_special_dir(directory);
    if (!path) return;
    GFile *file = g_file_new_for_path(path);
    add_place(app, label, icon, file);
    g_object_unref(file);
}

static void on_volume_mounted(GObject *source, GAsyncResult *result,
    gpointer user_data) {
    FileApp *app = user_data;
    GError *error = NULL;
    if (g_volume_mount_finish(G_VOLUME(source), result, &error)) {
        GMount *mount = g_volume_get_mount(G_VOLUME(source));
        if (mount) {
            GFile *root = g_mount_get_root(mount);
            if (app->active) navigate(app->active, root, TRUE);
            g_object_unref(root);
            g_object_unref(mount);
        }
        if (app->window) build_sidebar(app);
    } else {
        if (app->window) show_message(app, error->message);
        g_clear_error(&error);
    }
}

static void on_volume_clicked(GtkButton *button, gpointer user_data) {
    FileApp *app = user_data;
    if (app->narrow) gtk_menu_button_popdown(GTK_MENU_BUTTON(app->places));
    GVolume *volume = g_object_get_data(G_OBJECT(button), "volume");
    GMountOperation *operation = gtk_mount_operation_new(GTK_WINDOW(app->window));
    g_volume_mount(volume, G_MOUNT_MOUNT_NONE, operation, NULL,
        on_volume_mounted, app);
    g_object_unref(operation);
}

static void add_volume(FileApp *app, GVolume *volume) {
    char *name = g_volume_get_name(volume);
    GIcon *icon = g_volume_get_symbolic_icon(volume);
    GtkWidget *button = gtk_button_new();
    gtk_widget_add_css_class(button, "pf-place");
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *image = icon ? gtk_image_new_from_gicon(icon) :
        gtk_image_new_from_icon_name("drive-removable-media-symbolic");
    gtk_box_append(GTK_BOX(row), image);
    GtkWidget *label = gtk_label_new(name);
    gtk_label_set_xalign(GTK_LABEL(label), 0);
    gtk_box_append(GTK_BOX(row), label);
    gtk_button_set_child(GTK_BUTTON(button), row);
    g_object_set_data_full(G_OBJECT(button), "volume", g_object_ref(volume),
        g_object_unref);
    g_signal_connect(button, "clicked", G_CALLBACK(on_volume_clicked), app);
    gtk_box_append(GTK_BOX(app->sidebar), button);
    g_clear_object(&icon);
    g_free(name);
}

static void build_sidebar(FileApp *app) {
    clear_box(app->sidebar);
    GtkWidget *label = gtk_label_new("Места");
    gtk_label_set_xalign(GTK_LABEL(label), 0);
    gtk_widget_add_css_class(label, "pf-section-label");
    gtk_box_append(GTK_BOX(app->sidebar), label);
    GFile *home = g_file_new_for_path(g_get_home_dir());
    add_place(app, "Домой", "user-home-symbolic", home);
    g_object_unref(home);
    add_user_place(app, "Рабочий стол", "user-desktop-symbolic", G_USER_DIRECTORY_DESKTOP);
    add_user_place(app, "Документы", "folder-documents-symbolic", G_USER_DIRECTORY_DOCUMENTS);
    add_user_place(app, "Загрузки", "folder-download-symbolic", G_USER_DIRECTORY_DOWNLOAD);
    add_user_place(app, "Изображения", "folder-pictures-symbolic", G_USER_DIRECTORY_PICTURES);
    GFile *trash = g_file_new_for_uri("trash:///");
    add_place(app, "Корзина", "user-trash-symbolic", trash);
    g_object_unref(trash);
    char *bookmarks_path = g_build_filename(g_get_user_config_dir(), "plume",
        "files-bookmarks", NULL);
    char *bookmarks = NULL;
    if (g_file_get_contents(bookmarks_path, &bookmarks, NULL, NULL)) {
        char **lines = g_strsplit(bookmarks, "\n", -1);
        gboolean added_header = FALSE;
        for (guint i = 0; lines[i]; i++) {
            if (!*lines[i]) continue;
            GFile *file = g_file_new_for_uri(lines[i]);
            char *name = g_file_get_basename(file);
            if (!added_header) {
                GtkWidget *heading = gtk_label_new("Закладки");
                gtk_label_set_xalign(GTK_LABEL(heading), 0);
                gtk_widget_add_css_class(heading, "pf-section-label");
                gtk_box_append(GTK_BOX(app->sidebar), heading);
                added_header = TRUE;
            }
            add_place(app, name ? name : lines[i], "folder-symbolic", file);
            g_free(name);
            g_object_unref(file);
        }
        g_strfreev(lines);
    }
    g_free(bookmarks);
    g_free(bookmarks_path);
    GtkWidget *device_label = gtk_label_new("Устройства");
    gtk_label_set_xalign(GTK_LABEL(device_label), 0);
    gtk_widget_add_css_class(device_label, "pf-section-label");
    gtk_box_append(GTK_BOX(app->sidebar), device_label);
    GList *mounts = g_volume_monitor_get_mounts(app->volumes);
    GFile *system_root = g_file_new_for_path("/");
    for (GList *item = mounts; item; item = item->next) {
        GMount *mount = G_MOUNT(item->data);
        GFile *root = g_mount_get_root(mount);
        char *name = g_mount_get_name(mount);
        if (!g_file_equal(root, system_root))
            add_place(app, name, "drive-removable-media-symbolic", root);
        g_free(name);
        g_object_unref(root);
    }
    g_object_unref(system_root);
    g_list_free_full(mounts, g_object_unref);
    GList *volumes = g_volume_monitor_get_volumes(app->volumes);
    for (GList *item = volumes; item; item = item->next) {
        GVolume *volume = G_VOLUME(item->data);
        GMount *mount = g_volume_get_mount(volume);
        if (!mount) add_volume(app, volume);
        g_clear_object(&mount);
    }
    g_list_free_full(volumes, g_object_unref);
    GFile *network = g_file_new_for_uri("network:///");
    add_place(app, "Сеть", "network-workgroup-symbolic", network);
    g_object_unref(network);
    update_sidebar_active(app);
}

static void on_mount_changed(GVolumeMonitor *monitor, gpointer item,
    gpointer user_data) {
    (void)monitor; (void)item;
    FileApp *app = user_data;
    if (app->window) build_sidebar(app);
}

static void toggle_bookmark(FileApp *app) {
    if (!app->active) return;
    char *directory = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    if (g_mkdir_with_parents(directory, 0700) != 0) {
        show_message(app, "Не удалось создать каталог настроек закладок.");
        g_free(directory);
        return;
    }
    char *path = g_build_filename(directory, "files-bookmarks", NULL);
    char *content = NULL;
    g_file_get_contents(path, &content, NULL, NULL);
    char *uri = g_file_get_uri(app->active->location);
    char **lines = g_strsplit(content ? content : "", "\n", -1);
    GString *updated = g_string_new(NULL);
    gboolean found = FALSE;
    for (guint i = 0; lines[i]; i++) {
        if (!*lines[i]) continue;
        if (g_str_equal(lines[i], uri)) {
            found = TRUE;
            continue;
        }
        g_string_append_printf(updated, "%s\n", lines[i]);
    }
    if (!found) g_string_append_printf(updated, "%s\n", uri);
    GError *error = NULL;
    if (!g_file_set_contents(path, updated->str, updated->len, &error)) {
        show_message(app, error->message);
        g_clear_error(&error);
    } else build_sidebar(app);
    g_string_free(updated, TRUE);
    g_strfreev(lines);
    g_free(uri);
    g_free(content);
    g_free(path);
    g_free(directory);
}

static void on_view_preference_changed(GSimpleAction *action, GVariant *value,
    gpointer user_data) {
    FileApp *app = user_data;
    if (!app->active) return;
    const char *name = g_action_get_name(G_ACTION(action));
    FileTab *tab = app->active;
    if (g_str_equal(name, "view")) {
        const char *mode = g_variant_get_string(value, NULL);
        set_view_mode(app, g_str_equal(mode, "icons") ? VIEW_ICONS :
            g_str_equal(mode, "compact") ? VIEW_COMPACT : VIEW_LIST);
        return;
    }
    if (g_str_equal(name, "sort")) {
        const char *mode = g_variant_get_string(value, NULL);
        tab->sort_mode = g_str_equal(mode, "size") ? SORT_SIZE :
            g_str_equal(mode, "type") ? SORT_TYPE :
            g_str_equal(mode, "modified") ? SORT_MODIFIED : SORT_NAME;
        app->default_sort_mode = tab->sort_mode;
    } else if (g_str_equal(name, "descending")) {
        tab->descending = g_variant_get_boolean(value);
        app->default_descending = tab->descending;
    } else if (g_str_equal(name, "folders-first")) {
        tab->folders_first = g_variant_get_boolean(value);
        app->default_folders_first = tab->folders_first;
    }
    gtk_sorter_changed(GTK_SORTER(tab->sorter), GTK_SORTER_CHANGE_DIFFERENT);
    update_view_actions(app);
    save_view_settings(app);
}

static void add_view_preference_action(FileApp *app, const char *name,
    GVariant *initial) {
    const GVariantType *parameter_type = g_variant_is_of_type(initial,
        G_VARIANT_TYPE_STRING) ? G_VARIANT_TYPE_STRING : NULL;
    GSimpleAction *action = g_simple_action_new_stateful(name, parameter_type,
        initial);
    g_signal_connect(action, "change-state",
        G_CALLBACK(on_view_preference_changed), app);
    g_action_map_add_action(G_ACTION_MAP(app->application), G_ACTION(action));
    g_object_unref(action);
}

static void change_icon_size(FileApp *app, int direction) {
    static const int sizes[] = { 32, 48, 64, 96, 128 };
    int next = 64;
    if (direction > 0) {
        next = 128;
        for (guint i = 0; i < G_N_ELEMENTS(sizes); i++) {
            if (sizes[i] > app->icon_size) { next = sizes[i]; break; }
        }
    } else if (direction < 0) {
        next = 32;
        for (guint i = G_N_ELEMENTS(sizes); i > 0; i--) {
            if (sizes[i - 1] < app->icon_size) { next = sizes[i - 1]; break; }
        }
    }
    if (next == app->icon_size) return;
    app->icon_size = next;
    for (guint i = 0; i < app->tabs->len; i++) {
        FileTab *tab = g_ptr_array_index(app->tabs, i);
        update_icon_widgets(tab->page, next);
        gtk_widget_queue_resize(tab->page);
    }
    save_view_settings(app);
}

static void on_action(GSimpleAction *action, GVariant *parameter, gpointer user_data) {
    (void)parameter;
    FileApp *app = user_data;
    const char *name = g_action_get_name(G_ACTION(action));
    if (g_str_equal(name, "new-tab")) {
        GFile *file = app->active ? g_object_ref(app->active->location) :
            g_file_new_for_path(g_get_home_dir());
        new_tab(app, file);
        g_object_unref(file);
    } else if (g_str_equal(name, "close-tab")) {
        if (app->active) close_tab(app, app->active);
    } else if (g_str_equal(name, "new-folder")) ask_name(app, JOB_MKDIR);
    else if (g_str_equal(name, "rename")) ask_name(app, JOB_RENAME);
    else if (g_str_equal(name, "copy")) copy_selection(app, FALSE);
    else if (g_str_equal(name, "copy-path")) copy_paths(app);
    else if (g_str_equal(name, "cut")) copy_selection(app, TRUE);
    else if (g_str_equal(name, "paste")) paste_files(app);
    else if (g_str_equal(name, "duplicate")) duplicate_selected(app);
    else if (g_str_equal(name, "archive")) archive_selected(app, FALSE, "Архив.zip");
    else if (g_str_equal(name, "archive-tar")) archive_selected(app, FALSE, "Архив.tar.gz");
    else if (g_str_equal(name, "extract")) archive_selected(app, TRUE, NULL);
    else if (g_str_equal(name, "trash")) delete_selection(app, FALSE);
    else if (g_str_equal(name, "delete")) delete_selection(app, TRUE);
    else if (g_str_equal(name, "restore")) restore_selection(app);
    else if (g_str_equal(name, "empty-trash")) empty_trash(app);
    else if (g_str_equal(name, "properties")) show_properties(app);
    else if (g_str_equal(name, "open-with")) show_open_with(app);
    else if (g_str_equal(name, "bookmark")) toggle_bookmark(app);
    else if (g_str_equal(name, "open")) open_selected(app, FALSE);
    else if (g_str_equal(name, "open-new-tab")) open_selected(app, TRUE);
    else if (g_str_equal(name, "hidden")) {
        if (!app->active) return;
        app->active->show_hidden = !app->active->show_hidden;
        gtk_filter_changed(GTK_FILTER(app->active->filter), GTK_FILTER_CHANGE_DIFFERENT);
    } else if (g_str_equal(name, "refresh")) on_refresh(NULL, app);
    else if (g_str_equal(name, "location")) show_path_entry(app);
    else if (g_str_equal(name, "search")) {
        gtk_stack_set_visible_child_name(GTK_STACK(app->path_stack), "crumbs");
        show_search(app, TRUE);
        gtk_widget_grab_focus(app->search_entry);
        gtk_editable_select_region(GTK_EDITABLE(app->search_entry), 0, -1);
    }
    else if (g_str_equal(name, "grid")) on_view_toggle(GTK_BUTTON(app->grid_button), app);
    else if (g_str_equal(name, "list")) on_view_toggle(GTK_BUTTON(app->list_button), app);
    else if (g_str_equal(name, "compact")) set_view_mode(app, VIEW_COMPACT);
    else if (g_str_equal(name, "zoom-in")) change_icon_size(app, 1);
    else if (g_str_equal(name, "zoom-out")) change_icon_size(app, -1);
    else if (g_str_equal(name, "zoom-reset")) change_icon_size(app, 0);
    else if (g_str_equal(name, "terminal") || g_str_equal(name, "terminal-selected")) {
        if (!app->active) return;
        g_autoptr(GPtrArray) files = NULL;
        GFile *folder = app->active->location;
        if (g_str_equal(name, "terminal-selected")) {
            files = selected_files(app->active);
            if (files->len != 1) return;
            folder = g_ptr_array_index(files, 0);
        }
        char *path = g_file_get_path(folder);
        if (!path) {
            show_message(app, "Терминал можно открыть только в локальной папке.");
            return;
        }
        GError *error = NULL;
        GSubprocess *process = g_subprocess_new(G_SUBPROCESS_FLAGS_NONE, &error,
            "plume-terminal", "--directory", path, NULL);
        if (!process) show_message(app, error->message);
        g_clear_object(&process);
        g_clear_error(&error);
        g_free(path);
    }
}

static const GActionEntry actions[] = {
    { .name = "new-tab", .activate = on_action },
    { .name = "close-tab", .activate = on_action },
    { .name = "new-folder", .activate = on_action },
    { .name = "rename", .activate = on_action },
    { .name = "copy", .activate = on_action },
    { .name = "copy-path", .activate = on_action },
    { .name = "cut", .activate = on_action },
    { .name = "paste", .activate = on_action },
    { .name = "duplicate", .activate = on_action },
    { .name = "archive", .activate = on_action },
    { .name = "archive-tar", .activate = on_action },
    { .name = "extract", .activate = on_action },
    { .name = "trash", .activate = on_action },
    { .name = "delete", .activate = on_action },
    { .name = "restore", .activate = on_action },
    { .name = "empty-trash", .activate = on_action },
    { .name = "properties", .activate = on_action },
    { .name = "open-with", .activate = on_action },
    { .name = "bookmark", .activate = on_action },
    { .name = "open", .activate = on_action },
    { .name = "open-new-tab", .activate = on_action },
    { .name = "hidden", .activate = on_action },
    { .name = "refresh", .activate = on_action },
    { .name = "location", .activate = on_action },
    { .name = "search", .activate = on_action },
    { .name = "grid", .activate = on_action },
    { .name = "list", .activate = on_action },
    { .name = "compact", .activate = on_action },
    { .name = "zoom-in", .activate = on_action },
    { .name = "zoom-out", .activate = on_action },
    { .name = "zoom-reset", .activate = on_action },
    { .name = "terminal", .activate = on_action },
    { .name = "terminal-selected", .activate = on_action },
};

static GMenu *selection_menu(FileTab *tab, GtkBitset *selection, gboolean trash) {
    GMenu *menu = g_menu_new();
    gboolean single = gtk_bitset_get_size(selection) == 1;
    if (trash) {
        g_menu_append(menu, "Восстановить", "app.restore");
        g_menu_append(menu, "Удалить навсегда…", "app.delete");
        g_menu_append(menu, "Свойства", "app.properties");
        return menu;
    }
    g_autoptr(GFileInfo) info = single ? g_list_model_get_item(
        G_LIST_MODEL(tab->sorted), gtk_bitset_get_minimum(selection)) : NULL;
    gboolean folder = info && is_directory(info);
    g_autoptr(GMenu) open = g_menu_new();
    g_menu_append(open, "Открыть", "app.open");
    if (folder) {
        g_menu_append(open, "Открыть в новой вкладке", "app.open-new-tab");
        if (g_file_is_native(tab->location))
            g_menu_append(open, "Открыть в терминале", "app.terminal-selected");
    } else if (single) {
        g_menu_append(open, "Открыть с помощью…", "app.open-with");
    }
    g_menu_append_section(menu, NULL, G_MENU_MODEL(open));
    g_autoptr(GMenu) edit = g_menu_new();
    g_menu_append(edit, "Скопировать", "app.copy");
    g_menu_append(edit, "Вырезать", "app.cut");
    g_menu_append(edit, single ? "Скопировать путь" : "Скопировать пути", "app.copy-path");
    if (single) g_menu_append(edit, "Переименовать", "app.rename");
    g_menu_append(edit, "Создать копию", "app.duplicate");
    g_menu_append_section(menu, NULL, G_MENU_MODEL(edit));
    if (g_file_is_native(tab->location)) {
        g_autoptr(GMenu) archive = g_menu_new();
        g_menu_append(archive, "Создать ZIP", "app.archive");
        g_menu_append(archive, "Создать TAR.GZ", "app.archive-tar");
        if (!folder) g_menu_append(archive, "Распаковать сюда", "app.extract");
        g_menu_append_submenu(menu, "Архив", G_MENU_MODEL(archive));
    }
    g_autoptr(GMenu) actions = g_menu_new();
    g_menu_append(actions, "В корзину", "app.trash");
    g_menu_append(actions, "Удалить навсегда…", "app.delete");
    g_menu_append(actions, "Свойства", "app.properties");
    g_menu_append_section(menu, NULL, G_MENU_MODEL(actions));
    return menu;
}

static GMenuModel *create_menu(FileTab *tab, gboolean header) {
    gboolean trash = g_file_has_uri_scheme(tab->location, "trash");
    g_autoptr(GtkBitset) selection = gtk_selection_model_get_selection(GTK_SELECTION_MODEL(tab->selection));
    g_autoptr(GMenu) items = NULL;
    if (!gtk_bitset_is_empty(selection)) {
        items = selection_menu(tab, selection, trash);
        if (!header) return G_MENU_MODEL(g_steal_pointer(&items));
    }
    GMenu *menu = g_menu_new();
    GMenu *section = g_menu_new();
    GMenu *views = g_menu_new();
    g_menu_append(views, "Значки", "app.view::icons");
    g_menu_append(views, "Список", "app.view::list");
    g_menu_append(views, "Компактный", "app.view::compact");
    g_menu_append_submenu(section, "Вид", G_MENU_MODEL(views));
    g_object_unref(views);
    GMenu *sorting = g_menu_new();
    g_menu_append(sorting, "По имени", "app.sort::name");
    g_menu_append(sorting, "По размеру", "app.sort::size");
    g_menu_append(sorting, "По типу", "app.sort::type");
    g_menu_append(sorting, "По дате изменения", "app.sort::modified");
    g_menu_append(sorting, "По убыванию", "app.descending");
    g_menu_append(sorting, "Сначала папки", "app.folders-first");
    g_menu_append_submenu(section, "Упорядочить", G_MENU_MODEL(sorting));
    g_object_unref(sorting);
    GMenu *zoom = g_menu_new();
    g_menu_append(zoom, "Увеличить значки", "app.zoom-in");
    g_menu_append(zoom, "Уменьшить значки", "app.zoom-out");
    g_menu_append(zoom, "Обычный размер", "app.zoom-reset");
    g_menu_append_submenu(section, "Масштаб", G_MENU_MODEL(zoom));
    g_object_unref(zoom);
    g_menu_append_section(menu, NULL, G_MENU_MODEL(section));
    g_object_unref(section);
    section = g_menu_new();
    if (items) g_menu_append_submenu(section, "Выбранные файлы", G_MENU_MODEL(items));
    if (header) g_menu_append(section, "Новая вкладка", "app.new-tab");
    if (trash) {
        g_menu_append(section, "Очистить корзину…", "app.empty-trash");
    } else {
        g_menu_append(section, "Новая папка", "app.new-folder");
        g_menu_append(section, "Вставить", "app.paste");
        if (!header) g_menu_append(section, "Скопировать путь", "app.copy-path");
    }
    g_menu_append_section(menu, NULL, G_MENU_MODEL(section));
    g_object_unref(section);
    section = g_menu_new();
    g_menu_append(section, tab->show_hidden ? "Скрыть скрытые файлы" : "Показать скрытые файлы", "app.hidden");
    g_menu_append(section, "Добавить/убрать закладку", "app.bookmark");
    if (g_file_is_native(tab->location))
        g_menu_append(section, "Открыть терминал здесь", "app.terminal");
    g_menu_append(section, "Обновить", "app.refresh");
    g_menu_append_section(menu, NULL, G_MENU_MODEL(section));
    g_object_unref(section);
    return G_MENU_MODEL(menu);
}

static void update_header_menu(GtkMenuButton *button, gpointer data) {
    FileApp *app = data;
    if (!app->active) return;
    g_autoptr(GMenuModel) model = create_menu(app->active, TRUE);
    gtk_menu_button_set_menu_model(button, model);
    gtk_widget_add_css_class(GTK_WIDGET(gtk_menu_button_get_popover(button)), "pf-menu");
}

static void install_accels(GtkApplication *app) {
    struct {
        const char *action;
        const char *accel;
    } bindings[] = {
        { "app.new-tab", "<Control>t" },
        { "app.close-tab", "<Control>w" },
        { "app.new-folder", "<Control><Shift>n" },
        { "app.rename", "F2" },
        { "app.copy", "<Control>c" },
        { "app.copy-path", "<Control><Shift>c" },
        { "app.cut", "<Control>x" },
        { "app.paste", "<Control>v" },
        { "app.duplicate", "<Control>d" },
        { "app.trash", "Delete" },
        { "app.delete", "<Shift>Delete" },
        { "app.properties", "<Alt>Return" },
        { "app.hidden", "<Control>h" },
        { "app.bookmark", "<Control>b" },
        { "app.refresh", "F5" },
        { "app.location", "<Control>l" },
        { "app.search", "<Control>f" },
        { "app.grid", "<Control>1" },
        { "app.list", "<Control>2" },
        { "app.compact", "<Control>3" },
        { "app.zoom-in", "<Control>plus" },
        { "app.zoom-out", "<Control>minus" },
        { "app.zoom-reset", "<Control>0" },
    };
    for (guint i = 0; i < G_N_ELEMENTS(bindings); i++) {
        const char *accels[] = { bindings[i].accel, NULL };
        gtk_application_set_accels_for_action(app, bindings[i].action, accels);
    }
}

static gboolean on_key_pressed(GtkEventControllerKey *controller, guint keyval,
    guint keycode, GdkModifierType state, gpointer user_data) {
    (void)controller; (void)keycode;
    FileApp *app = user_data;
    if (keyval == GDK_KEY_Escape &&
        gtk_stack_get_visible_child_name(GTK_STACK(app->path_stack)) &&
        g_str_equal(gtk_stack_get_visible_child_name(GTK_STACK(app->path_stack)), "entry")) {
        gtk_stack_set_visible_child_name(GTK_STACK(app->path_stack), "crumbs");
        if (app->active) gtk_widget_grab_focus(app->active->views[app->active->view_mode]);
        return TRUE;
    }
    if (keyval == GDK_KEY_Escape && app->active &&
        (app->active->search_folded || (app->narrow && gtk_widget_get_visible(app->search_entry)))) {
        stop_search(GTK_SEARCH_ENTRY(app->search_entry), app);
        return TRUE;
    }
    if ((state & GDK_ALT_MASK) && keyval == GDK_KEY_Left) {
        on_back(NULL, app);
        return TRUE;
    }
    if ((state & GDK_ALT_MASK) && keyval == GDK_KEY_Right) {
        on_forward(NULL, app);
        return TRUE;
    }
    if (keyval == GDK_KEY_BackSpace && !(state & GDK_CONTROL_MASK) &&
        !GTK_IS_EDITABLE(gtk_window_get_focus(GTK_WINDOW(app->window)))) {
        on_up(NULL, app);
        return TRUE;
    }
    return FALSE;
}

static void on_window_destroy(GtkWidget *window, gpointer user_data) {
    (void)window;
    FileApp *app = user_data;
    cancel_paste(app);
    app->window = NULL;
    app->header = NULL;
    app->toolbar = NULL;
    app->active = NULL;
    if (app->tabs) {
        for (guint i = 0; i < app->tabs->len; i++)
            free_tab(g_ptr_array_index(app->tabs, i));
        g_clear_pointer(&app->tabs, g_ptr_array_unref);
    }
    if (app->volumes) {
        g_signal_handlers_disconnect_by_data(app->volumes, app);
        g_clear_object(&app->volumes);
    }
    g_clear_pointer(&app->thumb_cache, g_hash_table_unref);
}

static void scroll_crumbs_to_end(GtkAdjustment *position, gpointer data) {
    (void)data;
    gtk_adjustment_set_value(position, gtk_adjustment_get_upper(position));
}

static void set_compact_layout(FileApp *app, gboolean narrow) {
    if (app->narrow == narrow) return;
    app->narrow = narrow;
    GtkPopover *popup = gtk_menu_button_get_popover(GTK_MENU_BUTTON(app->places));
    GtkWidget *sidebar = app->sidebar_scroll;
    g_object_ref(sidebar);
    if (narrow) {
        gtk_box_remove(GTK_BOX(app->content), sidebar);
        gtk_scrolled_window_set_min_content_height(GTK_SCROLLED_WINDOW(sidebar), 310);
        gtk_popover_set_child(popup, sidebar);
    } else {
        gtk_popover_popdown(popup);
        gtk_popover_set_child(popup, NULL);
        gtk_scrolled_window_set_min_content_height(GTK_SCROLLED_WINDOW(sidebar), -1);
        gtk_box_prepend(GTK_BOX(app->content), sidebar);
    }
    g_object_unref(sidebar);
    gtk_widget_set_visible(app->places, narrow);
    gtk_widget_set_visible(app->grid_button, !narrow);
    gtk_widget_set_visible(app->list_button, !narrow);
    gtk_widget_set_visible(app->refresh_button, !narrow);
    gtk_widget_set_visible(app->search_button, narrow);
    show_search(app, (app->active && app->active->search_folded) ||
        gtk_widget_get_state_flags(app->search_entry) & GTK_STATE_FLAG_FOCUS_WITHIN);
    for (guint i = 0; i < app->tabs->len; i++) {
        FileTab *tab = g_ptr_array_index(app->tabs, i);
        gtk_widget_set_visible(tab->date_head, !narrow);
    }
}

static void surface_layout(GdkSurface *surface, int width, int height, gpointer data) {
    (void)height;
    FileApp *app = data;
    if (app->window && surface == gtk_native_get_surface(GTK_NATIVE(app->window)))
        set_compact_layout(app, width < 740);
}

static void watch_window_size(GtkWidget *window, gpointer data) {
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(window));
    g_signal_connect(surface, "layout", G_CALLBACK(surface_layout), data);
}

static void ensure_window(GtkApplication *application, FileApp *app) {
    if (app->window) return;
    app->application = application;
    app->tabs = g_ptr_array_new();
    app->thumb_cache = g_hash_table_new_full(g_str_hash, g_str_equal, g_free, g_object_unref);
    load_view_settings(app);
    if (!app->actions_ready) {
        g_action_map_add_action_entries(G_ACTION_MAP(application), actions,
            G_N_ELEMENTS(actions), app);
        add_view_preference_action(app, "view", g_variant_new_string("list"));
        add_view_preference_action(app, "sort", g_variant_new_string("name"));
        add_view_preference_action(app, "descending", g_variant_new_boolean(FALSE));
        add_view_preference_action(app, "folders-first", g_variant_new_boolean(TRUE));
        install_accels(application);
        app->actions_ready = TRUE;
    }
    app->window = plume_app_window(application);
    g_signal_connect(app->window, "destroy", G_CALLBACK(on_window_destroy), app);
    gtk_widget_add_css_class(app->window, "pf-window");
    gtk_window_set_title(GTK_WINDOW(app->window), "Файлы");
    gtk_window_set_default_size(GTK_WINDOW(app->window), 950, 620);
    GtkWidget *header = plume_header_bar();
    app->header = header;
    gtk_window_set_titlebar(GTK_WINDOW(app->window), header);
    app->tabs_box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(app->tabs_box, "pf-tab-strip");
    GtkWidget *tabs_scroll = gtk_scrolled_window_new();
    gtk_widget_add_css_class(tabs_scroll, "pf-tabs-scroll");
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(tabs_scroll),
        GTK_POLICY_AUTOMATIC, GTK_POLICY_NEVER);
    gtk_scrolled_window_set_propagate_natural_width(GTK_SCROLLED_WINDOW(tabs_scroll), TRUE);
    gtk_scrolled_window_set_max_content_width(GTK_SCROLLED_WINDOW(tabs_scroll), 680);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(tabs_scroll), app->tabs_box);
    GtkWidget *tabs_title = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    gtk_widget_add_css_class(tabs_title, "pf-tabs-title");
    gtk_box_append(GTK_BOX(tabs_title), tabs_scroll);
    GtkWidget *add_tab = icon_button("list-add-symbolic", "Новая вкладка");
    g_signal_connect(add_tab, "clicked", G_CALLBACK(on_add_tab), app);
    gtk_box_append(GTK_BOX(tabs_title), add_tab);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(header), tabs_title);
    gtk_header_bar_set_title_widget(GTK_HEADER_BAR(header), gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0));

    GtkWidget *main_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_window_set_child(GTK_WINDOW(app->window), main_box);
    GtkWidget *toolbar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    app->toolbar = toolbar;
    gtk_widget_add_css_class(toolbar, "pf-toolbar");
    app->places = gtk_menu_button_new();
    gtk_menu_button_set_icon_name(GTK_MENU_BUTTON(app->places), "sidebar-show-symbolic");
    gtk_menu_button_set_popover(GTK_MENU_BUTTON(app->places), gtk_popover_new());
    gtk_widget_set_tooltip_text(app->places, "Места и устройства");
    gtk_box_append(GTK_BOX(toolbar), app->places);
    app->back_button = icon_button("go-previous-symbolic", "Назад");
    app->forward_button = icon_button("go-next-symbolic", "Вперёд");
    app->up_button = icon_button("go-up-symbolic", "На уровень выше");
    GtkWidget *refresh = app->refresh_button = icon_button("view-refresh-symbolic", "Обновить");
    g_signal_connect(app->back_button, "clicked", G_CALLBACK(on_back), app);
    g_signal_connect(app->forward_button, "clicked", G_CALLBACK(on_forward), app);
    g_signal_connect(app->up_button, "clicked", G_CALLBACK(on_up), app);
    g_signal_connect(refresh, "clicked", G_CALLBACK(on_refresh), app);
    gtk_box_append(GTK_BOX(toolbar), app->back_button);
    gtk_box_append(GTK_BOX(toolbar), app->forward_button);
    gtk_box_append(GTK_BOX(toolbar), app->up_button);
    gtk_box_append(GTK_BOX(toolbar), refresh);
    app->path_stack = gtk_stack_new();
    gtk_stack_set_transition_type(GTK_STACK(app->path_stack),
        GTK_STACK_TRANSITION_TYPE_NONE);
    gtk_widget_set_hexpand(app->path_stack, TRUE);
    gtk_widget_add_css_class(app->path_stack, "pf-path");
    app->breadcrumbs = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 1);
    gtk_widget_set_hexpand(app->breadcrumbs, TRUE);
    gtk_widget_add_css_class(app->breadcrumbs, "pf-breadcrumbs");
    GtkWidget *crumb_scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(crumb_scroll),
        GTK_POLICY_EXTERNAL, GTK_POLICY_NEVER);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(crumb_scroll), app->breadcrumbs);
    GtkAdjustment *position = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(crumb_scroll));
    g_signal_connect(position, "changed", G_CALLBACK(scroll_crumbs_to_end), NULL);
    gtk_stack_add_named(GTK_STACK(app->path_stack), crumb_scroll, "crumbs");
    app->path_entry = gtk_entry_new();
    gtk_editable_set_width_chars(GTK_EDITABLE(app->path_entry), 6);
    g_signal_connect(app->path_entry, "activate", G_CALLBACK(on_path_activate), app);
    gtk_stack_add_named(GTK_STACK(app->path_stack), app->path_entry, "entry");
    gtk_box_append(GTK_BOX(toolbar), app->path_stack);
    app->search_entry = gtk_search_entry_new();
    gtk_widget_add_css_class(app->search_entry, "pf-search");
    gtk_widget_set_tooltip_text(app->search_entry, "Поиск в текущей папке");
    g_object_set(app->search_entry, "placeholder-text", "Поиск в папке", NULL);
    app->search_handler = g_signal_connect(app->search_entry, "changed",
        G_CALLBACK(on_search_changed), app);
    g_signal_connect(app->search_entry, "stop-search", G_CALLBACK(stop_search), app);
    gtk_box_append(GTK_BOX(toolbar), app->search_entry);
    app->search_button = icon_button("system-search-symbolic", "Поиск (Ctrl+F)");
    g_signal_connect(app->search_button, "clicked", G_CALLBACK(toggle_search), app);
    gtk_box_append(GTK_BOX(toolbar), app->search_button);
    app->grid_button = icon_button("view-grid-symbolic", "Плитка");
    app->list_button = icon_button("view-list-symbolic", "Список");
    g_signal_connect(app->grid_button, "clicked", G_CALLBACK(on_view_toggle), app);
    g_signal_connect(app->list_button, "clicked", G_CALLBACK(on_view_toggle), app);
    gtk_box_append(GTK_BOX(toolbar), app->grid_button);
    gtk_box_append(GTK_BOX(toolbar), app->list_button);
    GtkWidget *menu_button = gtk_menu_button_new();
    gtk_menu_button_set_icon_name(GTK_MENU_BUTTON(menu_button), "open-menu-symbolic");
    gtk_menu_button_set_create_popup_func(GTK_MENU_BUTTON(menu_button), update_header_menu, app, NULL);
    gtk_box_append(GTK_BOX(toolbar), menu_button);
    gtk_box_append(GTK_BOX(main_box), toolbar);

    GtkWidget *content = app->content = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_set_vexpand(content, TRUE);
    app->sidebar = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_widget_add_css_class(app->sidebar, "pf-sidebar");
    GtkWidget *sidebar_scroll = app->sidebar_scroll = gtk_scrolled_window_new();
    gtk_widget_add_css_class(sidebar_scroll, "pf-sidebar-scroll");
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(sidebar_scroll),
        GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(sidebar_scroll), app->sidebar);
    gtk_box_append(GTK_BOX(content), sidebar_scroll);
    app->pages = gtk_stack_new();
    gtk_widget_add_css_class(app->pages, "pf-pages");
    gtk_stack_set_transition_type(GTK_STACK(app->pages),
        GTK_STACK_TRANSITION_TYPE_NONE);
    gtk_widget_set_hexpand(app->pages, TRUE);
    gtk_box_append(GTK_BOX(content), app->pages);
    gtk_box_append(GTK_BOX(main_box), content);
    app->transfers = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_box_append(GTK_BOX(main_box), app->transfers);
    for (GList *it = app->running_transfers; it; it = it->next) {
        FileJob *job = it->data;
        gtk_box_append(GTK_BOX(app->transfers), job->row);
    }
    app->status = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(app->status), 0);
    gtk_label_set_ellipsize(GTK_LABEL(app->status), PANGO_ELLIPSIZE_END);
    gtk_widget_add_css_class(app->status, "pf-status");
    gtk_box_append(GTK_BOX(main_box), app->status);
    GtkEventController *key = gtk_event_controller_key_new();
    g_signal_connect(key, "key-pressed", G_CALLBACK(on_key_pressed), app);
    gtk_widget_add_controller(app->window, key);
    app->volumes = g_volume_monitor_get();
    g_signal_connect(app->volumes, "mount-added", G_CALLBACK(on_mount_changed), app);
    g_signal_connect(app->volumes, "mount-removed", G_CALLBACK(on_mount_changed), app);
    g_signal_connect(app->volumes, "volume-added", G_CALLBACK(on_mount_changed), app);
    g_signal_connect(app->volumes, "volume-removed", G_CALLBACK(on_mount_changed), app);
    build_sidebar(app);
    /* Let Wayfire allocate a small tiled window before measuring the wide toolbar. */
    app->narrow = FALSE;
    set_compact_layout(app, TRUE);
    g_signal_connect(app->window, "realize", G_CALLBACK(watch_window_size), app);
}

static void on_activate(GtkApplication *application, gpointer user_data) {
    FileApp *app = user_data;
    ensure_window(application, app);
    if (!app->active) {
        g_autoptr(GFile) home = g_file_new_for_path(g_get_home_dir());
        new_tab(app, home);
    }
    gtk_window_present(GTK_WINDOW(app->window));
}

static void on_open(GtkApplication *application, GFile **files, gint n_files,
    const char *hint, gpointer user_data) {
    (void)hint;
    FileApp *app = user_data;
    ensure_window(application, app);
    for (gint i = 0; i < n_files; i++) {
        if (g_file_query_file_type(files[i], G_FILE_QUERY_INFO_NONE, NULL) ==
            G_FILE_TYPE_REGULAR) {
            if (!app->active) on_activate(application, app);
            open_file(app->active, files[i], FALSE);
        } else new_tab(app, files[i]);
    }
    on_activate(application, app);
}

int main(int argc, char **argv) {
    FileApp app = {0};
    GtkApplication *application = gtk_application_new("org.plume.Files",
        G_APPLICATION_HANDLES_OPEN);
    g_signal_connect(application, "activate", G_CALLBACK(on_activate), &app);
    g_signal_connect(application, "open", G_CALLBACK(on_open), &app);
    int status = g_application_run(G_APPLICATION(application), argc, argv);
    g_clear_pointer(&app.clipboard_files, g_ptr_array_unref);
    g_clear_object(&app.clipboard_provider);
    g_clear_object(&app.volumes);
    g_clear_pointer(&app.tabs, g_ptr_array_unref);
    g_object_unref(application);
    return status;
}
