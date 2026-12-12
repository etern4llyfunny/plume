#include <gtk/gtk.h>
#include <gio/gio.h>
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
    GtkWidget *status;
    GtkWidget *back_button;
    GtkWidget *forward_button;
    GtkWidget *up_button;
    GtkWidget *list_button;
    GtkWidget *grid_button;
    GtkWidget *sidebar;
    GtkCssProvider *css_provider;
    GFileMonitor *theme_monitor;
    guint theme_timer;
    GPtrArray *tabs;
    FileTab *active;
    GPtrArray *clipboard_files;
    GdkContentProvider *clipboard_provider;
    gboolean clipboard_cut;
    guint active_jobs;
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
} FileJob;

static void update_location(FileApp *app);
static void update_status(FileApp *app);
static void navigate(FileTab *tab, GFile *file, gboolean add_history);
static void new_tab(FileApp *app, GFile *file);
static void close_tab(FileApp *app, FileTab *tab);
static void free_tab(FileTab *tab);
static void show_message(FileApp *app, const char *message);
static GMenuModel *create_menu(void);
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

static char *display_title_for_file(GFile *file) {
    if (!file) return g_strdup("Файлы");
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
    return name;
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
    if (!tab->search || !*tab->search) return TRUE;
    char *name = g_utf8_casefold(g_file_info_get_display_name(info), -1);
    char *needle = g_utf8_casefold(tab->search, -1);
    gboolean matches = strstr(name, needle) != NULL;
    g_free(name);
    g_free(needle);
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
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(row, "pf-file-row");
    GtkWidget *icon = gtk_image_new();
    gtk_image_set_pixel_size(GTK_IMAGE(icon), 24);
    gtk_widget_add_css_class(icon, "pf-file-icon");
    gtk_box_append(GTK_BOX(row), icon);
    GtkWidget *name = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(name), 0);
    gtk_label_set_ellipsize(GTK_LABEL(name), PANGO_ELLIPSIZE_END);
    gtk_widget_set_hexpand(name, TRUE);
    gtk_box_append(GTK_BOX(row), name);
    GtkWidget *size = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(size), 1);
    gtk_widget_set_size_request(size, 105, -1);
    gtk_widget_add_css_class(size, "pf-detail");
    gtk_box_append(GTK_BOX(row), size);
    GtkWidget *modified = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(modified), 1);
    gtk_widget_set_size_request(modified, 150, -1);
    gtk_widget_add_css_class(modified, "pf-detail");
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
    gtk_list_item_set_child(item, row);
}

static void bind_file_icon(FileTab *tab, GtkImage *image, GFileInfo *info, int px) {
    const char *ctype = g_file_info_get_content_type(info);
    if (tab && tab->location && ctype && g_str_has_prefix(ctype, "image/") &&
        !is_directory(info) && g_file_info_get_size(info) <= 25 * 1024 * 1024) {
        GFile *child = g_file_get_child(tab->location, g_file_info_get_name(info));
        char *path = g_file_get_path(child);
        g_object_unref(child);
        if (path) {
            GdkTexture *tex = tab->app->thumb_cache
                ? g_hash_table_lookup(tab->app->thumb_cache, path) : NULL;
            if (!tex) {
                GdkPixbuf *pb = gdk_pixbuf_new_from_file_at_scale(
                    path, px > 40 ? px : 64, px > 40 ? px : 64, TRUE, NULL);
                if (pb) {
                    gboolean has_alpha = gdk_pixbuf_get_has_alpha(pb);
                    GBytes *bytes = g_bytes_new(gdk_pixbuf_get_pixels(pb),
                        (gsize)gdk_pixbuf_get_height(pb) * gdk_pixbuf_get_rowstride(pb));
                    tex = gdk_memory_texture_new(
                        gdk_pixbuf_get_width(pb),
                        gdk_pixbuf_get_height(pb),
                        has_alpha ? GDK_MEMORY_R8G8B8A8 : GDK_MEMORY_R8G8B8,
                        bytes,
                        (gsize)gdk_pixbuf_get_rowstride(pb));
                    g_bytes_unref(bytes);
                    g_object_unref(pb);
                    if (tex && tab->app->thumb_cache) {
                        g_hash_table_insert(tab->app->thumb_cache,
                            g_strdup(path), g_object_ref(tex));
                    }
                }
            } else {
                g_object_ref(tex);
            }
            g_free(path);
            if (tex) {
                gtk_image_set_from_paintable(image, GDK_PAINTABLE(tex));
                g_object_unref(tex);
                return;
            }
        }
    }
    gtk_image_set_from_gicon(image, g_file_info_get_icon(info));
}

static void list_bind(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    (void)factory;
    FileTab *tab = user_data;
    GtkWidget *row = gtk_list_item_get_child(item);
    GFileInfo *info = gtk_list_item_get_item(item);
    bind_file_icon(tab, GTK_IMAGE(g_object_get_data(G_OBJECT(row), "icon")), info, 24);
    gtk_label_set_text(GTK_LABEL(g_object_get_data(G_OBJECT(row), "name")),
        g_file_info_get_display_name(info));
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
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 7);
    gtk_widget_add_css_class(box, "pf-grid-item");
    gtk_widget_set_size_request(box, tab->app->icon_size + 74,
        tab->app->icon_size + 58);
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
    gtk_list_item_set_child(item, box);
}

static void grid_bind(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    (void)factory;
    FileTab *tab = user_data;
    GtkWidget *box = gtk_list_item_get_child(item);
    GFileInfo *info = gtk_list_item_get_item(item);
    int px = (tab && tab->app) ? tab->app->icon_size : 48;
    bind_file_icon(tab, GTK_IMAGE(g_object_get_data(G_OBJECT(box), "icon")), info, px);
    gtk_label_set_text(GTK_LABEL(g_object_get_data(G_OBJECT(box), "name")),
        g_file_info_get_display_name(info));
}

static void compact_setup(GtkSignalListItemFactory *factory, GtkListItem *item,
    gpointer user_data) {
    (void)factory;
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 7);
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
        gtk_widget_set_size_request(widget, size + 74, size + 58);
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

static void update_status(FileApp *app) {
    FileTab *tab = app->active;
    if (!tab) return;
    const GError *error = gtk_directory_list_get_error(tab->directory);
    if (error) {
        gtk_label_set_text(GTK_LABEL(app->status), error->message);
        return;
    }
    guint count = g_list_model_get_n_items(G_LIST_MODEL(tab->filtered));
    GtkBitset *selection = gtk_selection_model_get_selection(GTK_SELECTION_MODEL(tab->selection));
    guint selected = gtk_bitset_get_size(selection);
    gtk_bitset_unref(selection);
    char *space = tab->has_free_space ? g_format_size(tab->free_space) : NULL;
    char *text = gtk_directory_list_is_loading(tab->directory) ?
        g_strdup("Загрузка…") : selected ?
        g_strdup_printf("Выбрано: %u из %u", selected, count) :
        space ? g_strdup_printf("%u объектов · %s свободно", count, space) :
        g_strdup_printf("%u объектов", count);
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
        part = g_file_get_parent(part);
    }
    for (guint i = parts->len; i > 0; i--) {
        GFile *file = g_ptr_array_index(parts, i - 1);
        char *label = display_title_for_file(file);
        GtkWidget *button = gtk_button_new_with_label(label);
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
    gtk_editable_set_text(GTK_EDITABLE(app->search_entry), tab->search ? tab->search : "");
    gtk_stack_set_visible_child_name(GTK_STACK(app->path_stack), "crumbs");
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
    GtkWidget *button = gtk_button_new_with_label(label);
    gtk_widget_add_css_class(button, "pf-sort-button");
    g_object_set_data(G_OBJECT(button), "sort", GINT_TO_POINTER(mode));
    g_signal_connect(button, "clicked", G_CALLBACK(on_sort_clicked), tab);
    return button;
}

static void on_context_pressed(GtkGestureClick *gesture, int presses,
    double x, double y, gpointer user_data) {
    (void)presses; (void)user_data;
    GtkWidget *view = gtk_event_controller_get_widget(GTK_EVENT_CONTROLLER(gesture));
    GtkWidget *popover = g_object_get_data(G_OBJECT(view), "context-popover");
    if (!popover) return;
    GdkRectangle position = { (int)x, (int)y, 1, 1 };
    gtk_popover_set_pointing_to(GTK_POPOVER(popover), &position);
    gtk_popover_popup(GTK_POPOVER(popover));
}

static void on_context_map(GtkWidget *view, gpointer user_data) {
    (void)user_data;
    if (g_object_get_data(G_OBJECT(view), "context-popover")) return;
    GMenuModel *model = g_object_get_data(G_OBJECT(view), "context-menu");
    GtkWidget *popover = gtk_popover_menu_new_from_model(model);
    gtk_widget_add_css_class(popover, "pf-menu");
    gtk_widget_set_parent(popover, view);
    g_object_set_data(G_OBJECT(view), "context-popover", popover);
}

static void on_context_unmap(GtkWidget *view, gpointer user_data) {
    (void)user_data;
    GtkWidget *popover = g_object_get_data(G_OBJECT(view), "context-popover");
    if (!popover) return;
    g_object_set_data(G_OBJECT(view), "context-popover", NULL);
    gtk_widget_unparent(popover);
}

static void add_context_menu(GtkWidget *view) {
    GMenuModel *model = create_menu();
    g_object_set_data_full(G_OBJECT(view), "context-menu", model,
        g_object_unref);
    g_signal_connect(view, "map", G_CALLBACK(on_context_map), NULL);
    g_signal_connect(view, "unmap", G_CALLBACK(on_context_unmap), NULL);
    GtkGesture *gesture = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(gesture), GDK_BUTTON_SECONDARY);
    g_signal_connect(gesture, "pressed", G_CALLBACK(on_context_pressed), NULL);
    gtk_widget_add_controller(view, GTK_EVENT_CONTROLLER(gesture));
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
        "standard::size,standard::is-hidden,time::modified,trash::orig-path", file);
    gtk_directory_list_set_monitored(tab->directory, TRUE);
    tab->filter = gtk_custom_filter_new(filter_item, tab, NULL);
    tab->filtered = gtk_filter_list_model_new(G_LIST_MODEL(g_object_ref(tab->directory)),
        GTK_FILTER(g_object_ref(tab->filter)));
    tab->sorter = gtk_custom_sorter_new(sort_item, tab, NULL);
    tab->sorted = gtk_sort_list_model_new(G_LIST_MODEL(g_object_ref(tab->filtered)),
        GTK_SORTER(g_object_ref(tab->sorter)));
    tab->selection = gtk_multi_selection_new(G_LIST_MODEL(g_object_ref(tab->sorted)));

    GtkListItemFactory *list_factory = gtk_signal_list_item_factory_new();
    g_signal_connect(list_factory, "setup", G_CALLBACK(list_setup), tab);
    g_signal_connect(list_factory, "bind", G_CALLBACK(list_bind), NULL);
    GtkWidget *list = gtk_list_view_new(GTK_SELECTION_MODEL(g_object_ref(tab->selection)),
        list_factory);
    gtk_list_view_set_single_click_activate(GTK_LIST_VIEW(list), FALSE);
    gtk_widget_add_css_class(list, "pf-list");
    g_signal_connect(list, "activate", G_CALLBACK(on_activate_item), tab);
    add_context_menu(list);
    add_drop_target(list, tab);
    GtkWidget *list_area = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_widget_add_css_class(list_area, "pf-list-area");
    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(head, "pf-list-head");
    GtkWidget *name_head = sort_button("Имя", SORT_NAME, tab);
    gtk_widget_set_hexpand(name_head, TRUE);
    gtk_box_append(GTK_BOX(head), name_head);
    GtkWidget *size_head = sort_button("Размер", SORT_SIZE, tab);
    gtk_widget_set_size_request(size_head, 105, -1);
    gtk_box_append(GTK_BOX(head), size_head);
    GtkWidget *date_head = sort_button("Изменён", SORT_MODIFIED, tab);
    gtk_widget_set_size_request(date_head, 150, -1);
    gtk_box_append(GTK_BOX(head), date_head);
    gtk_box_append(GTK_BOX(list_area), head);
    GtkWidget *list_scroll = gtk_scrolled_window_new();
    gtk_widget_add_css_class(list_scroll, "pf-scroll");
    gtk_widget_set_vexpand(list_scroll, TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(list_scroll), list);
    gtk_box_append(GTK_BOX(list_area), list_scroll);

    GtkListItemFactory *grid_factory = gtk_signal_list_item_factory_new();
    g_signal_connect(grid_factory, "setup", G_CALLBACK(grid_setup), tab);
    g_signal_connect(grid_factory, "bind", G_CALLBACK(grid_bind), NULL);
    GtkWidget *grid = gtk_grid_view_new(GTK_SELECTION_MODEL(g_object_ref(tab->selection)),
        grid_factory);
    gtk_grid_view_set_min_columns(GTK_GRID_VIEW(grid), 2);
    gtk_grid_view_set_max_columns(GTK_GRID_VIEW(grid), 12);
    gtk_grid_view_set_single_click_activate(GTK_GRID_VIEW(grid), FALSE);
    gtk_widget_add_css_class(grid, "pf-grid");
    g_signal_connect(grid, "activate", G_CALLBACK(on_activate_item), tab);
    add_context_menu(grid);
    add_drop_target(grid, tab);
    GtkWidget *grid_scroll = gtk_scrolled_window_new();
    gtk_widget_add_css_class(grid_scroll, "pf-scroll");
    gtk_widget_set_vexpand(grid_scroll, TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(grid_scroll), grid);

    GtkListItemFactory *compact_factory = gtk_signal_list_item_factory_new();
    g_signal_connect(compact_factory, "setup", G_CALLBACK(compact_setup), tab);
    g_signal_connect(compact_factory, "bind", G_CALLBACK(compact_bind), NULL);
    GtkWidget *compact = gtk_grid_view_new(
        GTK_SELECTION_MODEL(g_object_ref(tab->selection)), compact_factory);
    gtk_grid_view_set_min_columns(GTK_GRID_VIEW(compact), 1);
    gtk_grid_view_set_max_columns(GTK_GRID_VIEW(compact), 8);
    gtk_widget_add_css_class(compact, "pf-compact");
    g_signal_connect(compact, "activate", G_CALLBACK(on_activate_item), tab);
    add_context_menu(compact);
    add_drop_target(compact, tab);
    GtkWidget *compact_scroll = gtk_scrolled_window_new();
    gtk_widget_add_css_class(compact_scroll, "pf-scroll");
    gtk_widget_set_vexpand(compact_scroll, TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(compact_scroll), compact);

    tab->view_stack = gtk_stack_new();
    gtk_widget_add_css_class(tab->view_stack, "pf-view-stack");
    gtk_stack_add_named(GTK_STACK(tab->view_stack), list_area, "list");
    gtk_stack_add_named(GTK_STACK(tab->view_stack), grid_scroll, "icons");
    gtk_stack_add_named(GTK_STACK(tab->view_stack), compact_scroll, "compact");
    gtk_stack_set_transition_type(GTK_STACK(tab->view_stack),
        GTK_STACK_TRANSITION_TYPE_NONE);
    gtk_stack_set_visible_child_name(GTK_STACK(tab->view_stack),
        view_mode_name(tab->view_mode));
    tab->page = tab->view_stack;
    gtk_stack_add_child(GTK_STACK(app->pages), tab->page);

    GtkWidget *tab_box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 5);
    GtkWidget *button = gtk_button_new();
    gtk_widget_add_css_class(button, "pf-tab");
    GtkWidget *tab_icon = gtk_image_new_from_icon_name("folder-symbolic");
    gtk_box_append(GTK_BOX(tab_box), tab_icon);
    char *name = display_title_for_file(file);
    tab->tab_label = gtk_label_new(name);
    gtk_label_set_ellipsize(GTK_LABEL(tab->tab_label), PANGO_ELLIPSIZE_END);
    gtk_widget_set_size_request(tab->tab_label, 70, -1);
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
    if (job->files) g_ptr_array_unref(job->files);
    g_clear_object(&job->destination);
    g_free(job->name);
    g_free(job);
}

static GFile *unique_destination(GFile *directory, GFile *source) {
    char *basename = g_file_get_basename(source);
    GFile *candidate = g_file_get_child(directory, basename);
    if (!g_file_query_exists(candidate, NULL)) {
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
        if (!g_file_query_exists(candidate, NULL)) break;
        g_clear_object(&candidate);
    }
    g_free(stem);
    g_free(basename);
    return candidate;
}

static gboolean copy_recursive(GFile *source, GFile *destination, GError **error) {
    GFileType type = g_file_query_file_type(source, G_FILE_QUERY_INFO_NOFOLLOW_SYMLINKS,
        NULL);
    if (type != G_FILE_TYPE_DIRECTORY)
        return g_file_copy(source, destination, G_FILE_COPY_NOFOLLOW_SYMLINKS,
            NULL, NULL, NULL, error);
    if (!g_file_make_directory(destination, NULL, error)) return FALSE;
    GFileEnumerator *enumerator = g_file_enumerate_children(source,
        G_FILE_ATTRIBUTE_STANDARD_NAME, G_FILE_QUERY_INFO_NOFOLLOW_SYMLINKS,
        NULL, error);
    if (!enumerator) return FALSE;
    gboolean ok = TRUE;
    GFileInfo *info;
    while ((info = g_file_enumerator_next_file(enumerator, NULL, error))) {
        GFile *child = g_file_get_child(source, g_file_info_get_name(info));
        GFile *target = g_file_get_child(destination, g_file_info_get_name(info));
        ok = copy_recursive(child, target, error);
        g_object_unref(child);
        g_object_unref(target);
        g_object_unref(info);
        if (!ok) break;
    }
    if (error && *error) ok = FALSE;
    g_file_enumerator_close(enumerator, NULL, NULL);
    g_object_unref(enumerator);
    return ok;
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
    char *archive_path = g_file_get_path(archive);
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
        for (guint i = 0; i < job->files->len; i++)
            argv[i + 6] = g_file_get_basename(g_ptr_array_index(job->files, i));
        ok = run_archive_command(directory, argv, error);
        for (guint i = 0; i < job->files->len; i++) g_free((char *)argv[i + 6]);
    }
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

static void file_job_thread(GTask *task, gpointer source_object,
    gpointer task_data, GCancellable *cancellable) {
    (void)source_object; (void)cancellable;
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
                } else if (job->kind == JOB_COPY) {
                    ok = copy_recursive(file, target, &error);
                } else {
                    ok = g_file_move(file, target, G_FILE_COPY_NOFOLLOW_SYMLINKS,
                        NULL, NULL, NULL, &error);
                    if (!ok && error &&
                        (g_error_matches(error, G_IO_ERROR, G_IO_ERROR_NOT_SUPPORTED) ||
                         g_error_matches(error, G_IO_ERROR, G_IO_ERROR_WOULD_RECURSE))) {
                        g_clear_error(&error);
                        ok = copy_recursive(file, target, &error);
                        if (ok) ok = delete_recursive(file, &error);
                    }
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
    if (!ok) {
        if (app->window) show_message(app, error->message);
        g_clear_error(&error);
    } else if (job->kind == JOB_MOVE && app->clipboard_cut) {
        g_clear_pointer(&app->clipboard_files, g_ptr_array_unref);
        app->clipboard_cut = FALSE;
    }
    if (app->window) {
        for (guint i = 0; i < app->tabs->len; i++) {
            FileTab *tab = g_ptr_array_index(app->tabs, i);
            gtk_directory_list_set_file(tab->directory, NULL);
            gtk_directory_list_set_file(tab->directory, tab->location);
        }
        update_status(app);
    }
    app->active_jobs--;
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
    app->active_jobs++;
    g_application_hold(G_APPLICATION(app->application));
    gtk_label_set_text(GTK_LABEL(app->status), "Выполняется операция с файлами…");
    GTask *task = g_task_new(NULL, NULL, on_job_finished, app);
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
    g_clear_pointer(&app->clipboard_files, g_ptr_array_unref);
    app->clipboard_files = files;
    app->clipboard_cut = cut;
    GString *uris = g_string_new(NULL);
    for (guint i = 0; i < files->len; i++) {
        char *uri = g_file_get_uri(g_ptr_array_index(files, i));
        g_string_append_printf(uris, "%s\r\n", uri);
        g_free(uri);
    }
    GString *gnome = g_string_new(cut ? "cut\n" : "copy\n");
    g_string_append(gnome, uris->str);
    GBytes *gnome_bytes = g_bytes_new(gnome->str, gnome->len);
    GBytes *uri_bytes = g_bytes_new(uris->str, uris->len);
    GdkContentProvider *providers[] = {
        gdk_content_provider_new_for_bytes("x-special/gnome-copied-files",
            gnome_bytes),
        gdk_content_provider_new_for_bytes("text/uri-list",
            uri_bytes),
        gdk_content_provider_new_typed(G_TYPE_STRING, uris->str)
    };
    g_bytes_unref(gnome_bytes);
    g_bytes_unref(uri_bytes);
    g_clear_object(&app->clipboard_provider);
    app->clipboard_provider = gdk_content_provider_new_union(providers,
        G_N_ELEMENTS(providers));
    for (guint i = 0; i < G_N_ELEMENTS(providers); i++)
        g_object_unref(providers[i]);
    gdk_clipboard_set_content(gdk_display_get_clipboard(gdk_display_get_default()),
        app->clipboard_provider);
    g_string_free(gnome, TRUE);
    g_string_free(uris, TRUE);
    gtk_label_set_text(GTK_LABEL(app->status), cut ?
        "Готово к перемещению" : "Скопировано в буфер");
}

static void on_external_clipboard(GObject *source, GAsyncResult *result,
    gpointer user_data) {
    FileApp *app = user_data;
    GError *error = NULL;
    const char *mime_type = NULL;
    GInputStream *stream = gdk_clipboard_read_finish(GDK_CLIPBOARD(source),
        result, &mime_type, &error);
    if (!stream) {
        show_message(app, error ? error->message : "Буфер обмена пуст.");
        g_clear_error(&error);
        return;
    }
    GString *content = g_string_new(NULL);
    char buffer[4096];
    gssize count;
    while (content->len < 4 * 1024 * 1024 &&
        (count = g_input_stream_read(stream, buffer, sizeof(buffer), NULL, &error)) > 0)
        g_string_append_len(content, buffer, count);
    g_object_unref(stream);
    if (error) {
        show_message(app, error->message);
        g_clear_error(&error);
        g_string_free(content, TRUE);
        return;
    }
    gboolean cut = g_strcmp0(mime_type, "x-special/gnome-copied-files") == 0 &&
        g_str_has_prefix(content->str, "cut\n");
    GPtrArray *files = g_ptr_array_new_with_free_func(g_object_unref);
    char **lines = g_strsplit(content->str, "\n", -1);
    for (guint i = 0; lines[i]; i++) {
        char *line = g_strstrip(lines[i]);
        if (g_str_has_prefix(line, "file://") ||
            g_str_has_prefix(line, "smb://") ||
            g_str_has_prefix(line, "sftp://"))
            g_ptr_array_add(files, g_file_new_for_uri(line));
    }
    if (files->len && app->active)
        start_job(app, cut ? JOB_MOVE : JOB_COPY, files,
            app->active->location, NULL);
    else {
        g_ptr_array_unref(files);
        show_message(app, "В буфере нет файлов для вставки.");
    }
    g_strfreev(lines);
    g_string_free(content, TRUE);
}

static void paste_files(FileApp *app) {
    if (!app->active) return;
    GdkClipboard *clipboard = gdk_display_get_clipboard(gdk_display_get_default());
    if (!app->clipboard_files || !app->clipboard_files->len ||
        gdk_clipboard_get_content(clipboard) != app->clipboard_provider) {
        const char *types[] = { "x-special/gnome-copied-files",
            "text/uri-list", "text/plain;charset=utf-8", "text/plain", NULL };
        gdk_clipboard_read_async(clipboard, types, G_PRIORITY_DEFAULT,
            NULL, on_external_clipboard, app);
        return;
    }
    GPtrArray *files = g_ptr_array_new_with_free_func(g_object_unref);
    for (guint i = 0; i < app->clipboard_files->len; i++)
        g_ptr_array_add(files, g_object_ref(g_ptr_array_index(app->clipboard_files, i)));
    start_job(app, app->clipboard_cut ? JOB_MOVE : JOB_COPY, files,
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
    GtkWidget *window = gtk_window_new();
    gtk_widget_add_css_class(window, "pf-dialog");
    request->window = window;
    g_signal_connect(window, "destroy", G_CALLBACK(on_name_destroy), request);
    gtk_window_set_title(GTK_WINDOW(window),
        kind == JOB_MKDIR ? "Новая папка" : "Переименовать");
    gtk_window_set_modal(GTK_WINDOW(window), TRUE);
    gtk_window_set_transient_for(GTK_WINDOW(window), GTK_WINDOW(app->window));
    gtk_window_set_default_size(GTK_WINDOW(window), 360, -1);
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
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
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

    GtkWidget *win = gtk_window_new();
    gtk_widget_add_css_class(win, "pf-dialog");
    gtk_window_set_title(GTK_WINDOW(win), "Свойства");
    gtk_window_set_transient_for(GTK_WINDOW(win), GTK_WINDOW(app->window));
    gtk_window_set_modal(GTK_WINDOW(win), TRUE);
    gtk_window_set_default_size(GTK_WINDOW(win), 460, -1);

    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
    gtk_widget_set_margin_top(box, 18);
    gtk_widget_set_margin_bottom(box, 18);
    gtk_widget_set_margin_start(box, 18);
    gtk_widget_set_margin_end(box, 18);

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

    GtkWidget *perm_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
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
    request->window = gtk_window_new();
    gtk_widget_add_css_class(request->window, "pf-dialog");
    gtk_window_set_title(GTK_WINDOW(request->window), "Открыть с помощью");
    gtk_window_set_transient_for(GTK_WINDOW(request->window), GTK_WINDOW(app->window));
    gtk_window_set_modal(GTK_WINDOW(request->window), TRUE);
    gtk_window_set_default_size(GTK_WINDOW(request->window), 420, 400);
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
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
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
    gtk_stack_set_visible_child_name(GTK_STACK(app->path_stack), "entry");
    gtk_widget_grab_focus(app->path_entry);
    gtk_editable_select_region(GTK_EDITABLE(app->path_entry), 0, -1);
}

static void on_path_activate(GtkEntry *entry, gpointer user_data) {
    FileApp *app = user_data;
    const char *text = gtk_editable_get_text(GTK_EDITABLE(entry));
    if (!*text || !app->active) return;
    GFile *file = g_file_new_for_commandline_arg(text);
    if (g_file_query_file_type(file, G_FILE_QUERY_INFO_NONE, NULL) ==
        G_FILE_TYPE_REGULAR) open_file(app->active, file, FALSE);
    else navigate(app->active, file, TRUE);
    g_object_unref(file);
    gtk_stack_set_visible_child_name(GTK_STACK(app->path_stack), "crumbs");
}

static void on_search_changed(GtkEditable *editable, gpointer user_data) {
    FileApp *app = user_data;
    if (!app->active) return;
    g_free(app->active->search);
    app->active->search = g_strdup(gtk_editable_get_text(editable));
    gtk_filter_changed(GTK_FILTER(app->active->filter), GTK_FILTER_CHANGE_DIFFERENT);
    update_status(app);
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
    GFile *file = g_object_get_data(G_OBJECT(button), "file");
    if (app->active) navigate(app->active, file, TRUE);
}

static void add_place(FileApp *app, const char *label, const char *icon,
    GFile *file) {
    GtkWidget *button = gtk_button_new();
    gtk_widget_add_css_class(button, "pf-place");
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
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
    GVolume *volume = g_object_get_data(G_OBJECT(button), "volume");
    GMountOperation *operation = gtk_mount_operation_new(GTK_WINDOW(app->window));
    g_volume_mount(volume, G_MOUNT_MOUNT_NONE, operation, NULL,
        on_volume_mounted, app);
    g_object_unref(operation);
}

static void add_volume(FileApp *app, GVolume *volume) {
    char *name = g_volume_get_name(volume);
    GIcon *icon = g_volume_get_icon(volume);
    GtkWidget *button = gtk_button_new();
    gtk_widget_add_css_class(button, "pf-place");
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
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
    else if (g_str_equal(name, "search")) gtk_widget_grab_focus(app->search_entry);
    else if (g_str_equal(name, "grid")) on_view_toggle(GTK_BUTTON(app->grid_button), app);
    else if (g_str_equal(name, "list")) on_view_toggle(GTK_BUTTON(app->list_button), app);
    else if (g_str_equal(name, "compact")) set_view_mode(app, VIEW_COMPACT);
    else if (g_str_equal(name, "zoom-in")) change_icon_size(app, 1);
    else if (g_str_equal(name, "zoom-out")) change_icon_size(app, -1);
    else if (g_str_equal(name, "zoom-reset")) change_icon_size(app, 0);
    else if (g_str_equal(name, "terminal")) {
        if (!app->active) return;
        char *path = g_file_get_path(app->active->location);
        if (!path) {
            show_message(app, "Терминал можно открыть только в локальной папке.");
            return;
        }
        GError *error = NULL;
        GSubprocess *process = g_subprocess_new(G_SUBPROCESS_FLAGS_NONE, &error,
            "kitty", "--directory", path, NULL);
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
};

static GMenuModel *create_menu(void) {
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
    g_menu_append(section, "Новая вкладка", "app.new-tab");
    g_menu_append(section, "Новая папка", "app.new-folder");
    g_menu_append_section(menu, NULL, G_MENU_MODEL(section));
    g_object_unref(section);
    section = g_menu_new();
    g_menu_append(section, "Открыть", "app.open");
    g_menu_append(section, "Открыть с помощью…", "app.open-with");
    g_menu_append(section, "Открыть в новой вкладке", "app.open-new-tab");
    g_menu_append(section, "Переименовать", "app.rename");
    g_menu_append(section, "Скопировать", "app.copy");
    g_menu_append(section, "Вырезать", "app.cut");
    g_menu_append(section, "Вставить", "app.paste");
    g_menu_append(section, "Создать копию", "app.duplicate");
    g_menu_append(section, "Запаковать в .zip", "app.archive");
    g_menu_append(section, "Запаковать в .tar.gz", "app.archive-tar");
    g_menu_append(section, "Распаковать сюда", "app.extract");
    g_menu_append(section, "В корзину", "app.trash");
    g_menu_append(section, "Удалить навсегда", "app.delete");
    g_menu_append(section, "Восстановить из корзины", "app.restore");
    g_menu_append(section, "Очистить корзину", "app.empty-trash");
    g_menu_append(section, "Свойства", "app.properties");
    g_menu_append_section(menu, NULL, G_MENU_MODEL(section));
    g_object_unref(section);
    section = g_menu_new();
    g_menu_append(section, "Показать скрытые файлы", "app.hidden");
    g_menu_append(section, "Добавить/убрать закладку", "app.bookmark");
    g_menu_append(section, "Открыть терминал здесь", "app.terminal");
    g_menu_append(section, "Обновить", "app.refresh");
    g_menu_append_section(menu, NULL, G_MENU_MODEL(section));
    g_object_unref(section);
    return G_MENU_MODEL(menu);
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
    if (keyval == GDK_KEY_BackSpace && !(state & GDK_CONTROL_MASK)) {
        on_up(NULL, app);
        return TRUE;
    }
    return FALSE;
}

static void blend_hex(const char *base_hex, const char *accent_hex, int weight,
    char out[16]) {
    unsigned int br = 23, bg = 26, bb = 33;
    unsigned int ar = 47, ag = 127, ab = 230;
    if (base_hex && base_hex[0] == '#' && strlen(base_hex) == 7)
        sscanf(base_hex + 1, "%02x%02x%02x", &br, &bg, &bb);
    if (accent_hex && accent_hex[0] == '#' && strlen(accent_hex) == 7)
        sscanf(accent_hex + 1, "%02x%02x%02x", &ar, &ag, &ab);
    int r = (int)((br * (100 - weight) + ar * weight) / 100);
    int g = (int)((bg * (100 - weight) + ag * weight) / 100);
    int b = (int)((bb * (100 - weight) + ab * weight) / 100);
    g_snprintf(out, 16, "#%02x%02x%02x", CLAMP(r, 0, 255), CLAMP(g, 0, 255),
        CLAMP(b, 0, 255));
}

static void apply_theme_css(FileApp *app) {
    gboolean light = FALSE;
    char accent[16] = "#2f7fe6";
    char *path = g_build_filename(g_get_user_config_dir(), "plume", "theme.ini", NULL);
    char *content = NULL;
    if (g_file_get_contents(path, &content, NULL, NULL)) {
        char **lines = g_strsplit(content, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            char *eq = strchr(lines[i], '=');
            if (!eq) continue;
            *eq = '\0';
            char *key = g_strstrip(lines[i]);
            char *val = g_strstrip(eq + 1);
            if (strcmp(key, "mode") == 0) {
                light = strcmp(val, "light") == 0;
            } else if (strcmp(key, "accent") == 0 && strlen(val) == 7 && val[0] == '#') {
                gboolean ok = TRUE;
                for (guint j = 1; ok && j < 7; j++) ok = g_ascii_isxdigit(val[j]);
                if (ok) g_strlcpy(accent, val, sizeof(accent));
            }
        }
        g_strfreev(lines);
    }
    g_free(content);
    g_free(path);

    const char *bg        = light ? "#f3f5f9" : "#171a21";
    const char *bg_alt    = light ? "#e8ecf3" : "#13161c";
    const char *bg_hover  = light ? "#dce2ec" : "#1c212b";
    const char *border    = light ? "#cdd5e2" : "#252b37";
    const char *border_s  = light ? "#b8c3d4" : "#2b3342";
    const char *fg        = light ? "#171c26" : "#edf0f5";
    const char *fg_dim    = light ? "#434d5e" : "#cfd5df";
    const char *muted     = light ? "#667185" : "#8b96a8";

    char sel_bg[16];
    char sel_hover[16];
    blend_hex(bg, accent, light ? 20 : 28, sel_bg);
    blend_hex(bg, accent, light ? 28 : 36, sel_hover);

    if (!app->css_provider) {
        app->css_provider = gtk_css_provider_new();
        gtk_style_context_add_provider_for_display(gdk_display_get_default(),
            GTK_STYLE_PROVIDER(app->css_provider),
            GTK_STYLE_PROVIDER_PRIORITY_USER + 1);
    }

    char *css = g_strdup_printf(
        "window.pf-window, window.pf-window.background, window.pf-window.csd,"
        " window.pf-dialog, window.pf-dialog.background, window.pf-dialog.csd {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border-radius: 0; box-shadow: none;"
        "  font-family: 'Onest', 'Sora', sans-serif;"
        "}"
        "window.pf-dialog button {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid %s; border-radius: 6px; padding: 5px 12px;"
        "  box-shadow: none; transition: none;"
        "}"
        "window.pf-dialog button:hover { border-color: %s; }"
        "window.pf-dialog button.suggested-action {"
        "  background-color: %s; border-color: %s; color: #ffffff;"
        "}"
        "window.pf-dialog entry {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid %s; border-radius: 6px;"
        "}"
        "window.pf-dialog entry:focus-within { border-color: %s; }"
        "popover.pf-menu, popover.pf-menu > contents {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid %s; border-radius: 6px; box-shadow: none; opacity: 1;"
        "}"
        "popover.pf-menu > arrow { background-color: %s; border-color: %s; }"
        "popover.pf-menu modelbutton { color: %s; border-radius: 4px; transition: none; }"
        "popover.pf-menu modelbutton:hover { background-color: %s; color: #ffffff; }"
        "window.pf-window headerbar {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border-bottom: 1px solid %s; border-radius: 0; box-shadow: none;"
        "  min-height: 36px; padding: 0 4px;"
        "}"
        "window.pf-window headerbar windowhandle,"
        " window.pf-window headerbar windowhandle > box,"
        " .pf-tabs-title, scrolledwindow.pf-tabs-scroll,"
        " scrolledwindow.pf-tabs-scroll > viewport, .pf-tab-strip {"
        "  background-color: %s; background-image: none; border: 0; box-shadow: none;"
        "}"
        ".pf-tab-holder {"
        "  background-color: %s; background-image: none;"
        "  border-radius: 6px 6px 0 0; margin: 3px 2px 0 0; padding: 0 2px 0 0;"
        "}"
        ".pf-tab-holder.pf-tab-active {"
        "  background-color: %s; box-shadow: inset 0 -2px %s;"
        "}"
        "window.pf-window headerbar button {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid transparent; border-radius: 5px; box-shadow: none;"
        "  outline: none; transition: none;"
        "}"
        "window.pf-window headerbar button:hover {"
        "  background-color: %s; border-color: %s;"
        "}"
        "window.pf-window headerbar .pf-tab-holder > button {"
        "  background-color: transparent; border: 0; border-radius: 5px;"
        "}"
        "window.pf-window headerbar .pf-tab-holder.pf-tab-active > button {"
        "  background-color: %s; color: %s;"
        "}"
        "window.pf-window headerbar .pf-tab-holder.pf-tab-active > button:hover {"
        "  background-color: %s;"
        "}"
        "window.pf-window headerbar button.pf-window-close:hover {"
        "  background-color: #e04f3e; border-color: #e04f3e; color: #ffffff;"
        "}"
        "button.pf-tab {"
        "  min-width: 112px; min-height: 28px; padding: 2px 8px; box-shadow: none;"
        "}"
        "button.pf-tab-close {"
        "  padding: 2px; min-width: 24px; min-height: 24px; box-shadow: none;"
        "}"
        ".pf-toolbar {"
        "  background-color: %s; background-image: none;"
        "  border-bottom: 1px solid %s; padding: 5px 9px;"
        "}"
        ".pf-toolbar button, .pf-toolbar menubutton > button {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid transparent; border-radius: 6px;"
        "  min-width: 30px; min-height: 30px; padding: 4px;"
        "  box-shadow: none; transition: none;"
        "}"
        ".pf-toolbar button:hover, .pf-toolbar menubutton > button:hover {"
        "  background-color: %s; border-color: %s;"
        "}"
        ".pf-toolbar button:disabled { opacity: 0.4; }"
        ".pf-toolbar button.pf-active {"
        "  background-color: %s; border-color: %s; color: %s;"
        "}"
        ".pf-path {"
        "  background-color: %s; background-image: none;"
        "  border: 1px solid %s; border-radius: 6px; padding: 1px 6px;"
        "}"
        ".pf-breadcrumbs {"
        "  background-color: %s; background-image: none;"
        "}"
        ".pf-path button.pf-crumb {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid transparent; border-radius: 5px;"
        "  min-width: 0; min-height: 26px; padding: 2px 6px;"
        "  box-shadow: none; transition: none;"
        "}"
        ".pf-path button.pf-crumb:hover {"
        "  background-color: %s; border-color: %s;"
        "}"
        ".pf-path entry, entry.pf-search {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid %s; border-radius: 6px; box-shadow: none;"
        "}"
        ".pf-path entry { border: 0; }"
        "entry.pf-search { min-width: 175px; }"
        "entry.pf-search:focus-within { border-color: %s; }"
        "scrolledwindow.pf-sidebar-scroll,"
        " scrolledwindow.pf-sidebar-scroll > viewport, .pf-sidebar {"
        "  background-color: %s; background-image: none;"
        "}"
        ".pf-sidebar {"
        "  border-right: 1px solid %s; padding: 9px 7px; min-width: 165px;"
        "}"
        ".pf-section-label {"
        "  color: %s; font-size: 11px; font-weight: 600; margin: 7px 8px 4px;"
        "}"
        "button.pf-place {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid transparent; border-radius: 6px;"
        "  padding: 5px 8px; box-shadow: none; transition: none;"
        "}"
        "button.pf-place:hover {"
        "  background-color: %s; color: %s; border-color: %s;"
        "}"
        "button.pf-place.pf-active {"
        "  background-color: %s; color: %s; border-color: %s;"
        "}"
        "stack.pf-pages, stack.pf-view-stack, box.pf-list-area,"
        " scrolledwindow.pf-scroll, scrolledwindow.pf-scroll > viewport,"
        " listview.pf-list, gridview.pf-grid, gridview.pf-compact {"
        "  background-color: %s; background-image: none; color: %s;"
        "}"
        ".pf-list-head {"
        "  background-color: %s; background-image: none;"
        "  border-bottom: 1px solid %s;"
        "}"
        "button.pf-sort-button {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 0; border-radius: 0; box-shadow: none; min-height: 30px;"
        "  transition: none;"
        "}"
        "button.pf-sort-button:hover { background-color: %s; color: %s; }"
        "button.pf-sort-button:first-child { padding-left: 45px; }"
        "listview.pf-list > row {"
        "  background-color: %s; background-image: none; color: %s;"
        "  padding: 0; margin: 0; transition: none;"
        "}"
        "listview.pf-list > row:hover { background-color: %s; }"
        "listview.pf-list > row:selected, listview.pf-list > row:selected:hover {"
        "  background-color: %s; color: %s;"
        "}"
        ".pf-file-row {"
        "  min-height: 35px; border-bottom: 1px solid %s; padding: 0 9px;"
        "}"
        ".pf-file-icon { margin-right: 11px; }"
        ".pf-detail, .pf-muted { color: %s; }"
        ".pf-grid-item { min-width: 110px; min-height: 94px; padding: 12px 8px; }"
        ".pf-compact-item { min-width: 155px; min-height: 34px; padding: 3px 8px; }"
        "gridview.pf-grid > child, gridview.pf-compact > child {"
        "  background-color: %s; background-image: none; color: %s;"
        "  border: 1px solid transparent; border-radius: 6px; transition: none;"
        "}"
        "gridview.pf-grid > child:hover, gridview.pf-compact > child:hover {"
        "  background-color: %s; border-color: %s;"
        "}"
        "gridview.pf-grid > child:selected, gridview.pf-compact > child:selected {"
        "  background-color: %s; border-color: %s; color: %s;"
        "}"
        ".pf-status {"
        "  background-color: %s; background-image: none;"
        "  border-top: 1px solid %s; color: %s;"
        "  padding: 5px 12px; font-size: 11px;"
        "}",
        bg, fg,
        bg_hover, fg, border_s,
        accent,
        accent, accent,
        bg_alt, fg, border_s,
        accent,
        bg, fg, border_s,
        bg, border_s,
        fg,
        accent,
        bg_alt, fg, border,
        bg_alt,
        bg_alt,
        sel_bg, accent,
        bg_alt, fg,
        bg_hover, border_s,
        sel_bg, fg,
        sel_hover,
        bg, border,
        bg, fg,
        bg_hover, border_s,
        sel_bg, accent, fg,
        bg_alt, border_s,
        bg_alt,
        bg_alt, fg,
        bg_hover, border_s,
        bg_alt, fg, border_s,
        accent,
        bg_alt,
        border,
        muted,
        bg_alt, fg_dim,
        bg_hover, fg, border_s,
        sel_bg, fg, accent,
        bg, fg,
        bg_alt, border,
        bg_alt, muted,
        bg_hover, fg,
        bg, fg,
        bg_hover,
        sel_bg, fg,
        border,
        muted,
        bg, fg,
        bg_hover, border_s,
        sel_bg, accent, fg,
        bg_alt, border, muted);
    gtk_css_provider_load_from_string(app->css_provider, css);
    g_free(css);
    queue_window_redraw(app);
}

static gboolean refresh_theme_cb(gpointer user_data) {
    FileApp *app = user_data;
    app->theme_timer = 0;
    apply_theme_css(app);
    return G_SOURCE_REMOVE;
}

static void on_theme_changed(GFileMonitor *monitor, GFile *file,
    GFile *other_file, GFileMonitorEvent event, gpointer user_data) {
    (void)monitor; (void)event;
    FileApp *app = user_data;
    char *name = file ? g_file_get_basename(file) : NULL;
    char *other = other_file ? g_file_get_basename(other_file) : NULL;
    gboolean relevant = g_strcmp0(name, "theme.ini") == 0 ||
        g_strcmp0(other, "theme.ini") == 0;
    g_free(name);
    g_free(other);
    if (!relevant) return;
    if (app->theme_timer) g_source_remove(app->theme_timer);
    app->theme_timer = g_timeout_add(80, refresh_theme_cb, app);
}

static void watch_theme(FileApp *app) {
    if (app->theme_monitor) return;
    char *dir = g_build_filename(g_get_user_config_dir(), "plume", NULL);
    if (g_mkdir_with_parents(dir, 0700) == 0) {
        GFile *file = g_file_new_for_path(dir);
        app->theme_monitor = g_file_monitor_directory(file,
            G_FILE_MONITOR_WATCH_MOVES, NULL, NULL);
        if (app->theme_monitor)
            g_signal_connect(app->theme_monitor, "changed",
                G_CALLBACK(on_theme_changed), app);
        g_object_unref(file);
    }
    g_free(dir);
}

static void on_window_destroy(GtkWidget *window, gpointer user_data) {
    (void)window;
    FileApp *app = user_data;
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

static void on_window_minimize(GtkButton *button, gpointer user_data) {
    (void)button;
    gtk_window_minimize(GTK_WINDOW(user_data));
}

static void on_window_maximize(GtkButton *button, gpointer user_data) {
    (void)button;
    GtkWindow *window = GTK_WINDOW(user_data);
    if (gtk_window_is_maximized(window)) gtk_window_unmaximize(window);
    else gtk_window_maximize(window);
}

static void on_window_close(GtkButton *button, gpointer user_data) {
    (void)button;
    gtk_window_close(GTK_WINDOW(user_data));
}

static void on_activate(GtkApplication *application, gpointer user_data) {
    FileApp *app = user_data;
    if (app->window) {
        gtk_window_present(GTK_WINDOW(app->window));
        return;
    }
    app->application = application;
    app->tabs = g_ptr_array_new();
    app->thumb_cache = g_hash_table_new_full(g_str_hash, g_str_equal, g_free, g_object_unref);
    load_view_settings(app);
    apply_theme_css(app);
    watch_theme(app);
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
    app->window = gtk_application_window_new(application);
    g_signal_connect(app->window, "destroy", G_CALLBACK(on_window_destroy), app);
    gtk_widget_add_css_class(app->window, "pf-window");
    gtk_window_set_title(GTK_WINDOW(app->window), "Файлы");
    gtk_window_set_default_size(GTK_WINDOW(app->window), 950, 620);
    GtkWidget *header = gtk_header_bar_new();
    app->header = header;
    gtk_header_bar_set_show_title_buttons(GTK_HEADER_BAR(header), FALSE);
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
    GtkWidget *close = icon_button("window-close-symbolic", "Закрыть окно");
    GtkWidget *maximize = icon_button("window-maximize-symbolic", "Развернуть окно");
    GtkWidget *minimize = icon_button("window-minimize-symbolic", "Свернуть окно");
    gtk_widget_add_css_class(close, "pf-window-close");
    g_signal_connect(close, "clicked", G_CALLBACK(on_window_close), app->window);
    g_signal_connect(maximize, "clicked", G_CALLBACK(on_window_maximize), app->window);
    g_signal_connect(minimize, "clicked", G_CALLBACK(on_window_minimize), app->window);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(header), close);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(header), maximize);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(header), minimize);

    GtkWidget *main_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_window_set_child(GTK_WINDOW(app->window), main_box);
    GtkWidget *toolbar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 3);
    app->toolbar = toolbar;
    gtk_widget_add_css_class(toolbar, "pf-toolbar");
    app->back_button = icon_button("go-previous-symbolic", "Назад");
    app->forward_button = icon_button("go-next-symbolic", "Вперёд");
    app->up_button = icon_button("go-up-symbolic", "На уровень выше");
    GtkWidget *refresh = icon_button("view-refresh-symbolic", "Обновить");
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
    gtk_stack_add_named(GTK_STACK(app->path_stack), app->breadcrumbs, "crumbs");
    app->path_entry = gtk_entry_new();
    g_signal_connect(app->path_entry, "activate", G_CALLBACK(on_path_activate), app);
    gtk_stack_add_named(GTK_STACK(app->path_stack), app->path_entry, "entry");
    gtk_box_append(GTK_BOX(toolbar), app->path_stack);
    app->search_entry = gtk_search_entry_new();
    gtk_widget_add_css_class(app->search_entry, "pf-search");
    gtk_widget_set_tooltip_text(app->search_entry, "Поиск в текущей папке");
    g_signal_connect(app->search_entry, "changed", G_CALLBACK(on_search_changed), app);
    gtk_box_append(GTK_BOX(toolbar), app->search_entry);
    app->grid_button = icon_button("view-grid-symbolic", "Плитка");
    app->list_button = icon_button("view-list-symbolic", "Список");
    g_signal_connect(app->grid_button, "clicked", G_CALLBACK(on_view_toggle), app);
    g_signal_connect(app->list_button, "clicked", G_CALLBACK(on_view_toggle), app);
    gtk_box_append(GTK_BOX(toolbar), app->grid_button);
    gtk_box_append(GTK_BOX(toolbar), app->list_button);
    GtkWidget *menu_button = gtk_menu_button_new();
    gtk_menu_button_set_icon_name(GTK_MENU_BUTTON(menu_button), "open-menu-symbolic");
    GMenuModel *menu = create_menu();
    gtk_menu_button_set_menu_model(GTK_MENU_BUTTON(menu_button), menu);
    GtkPopover *popover = gtk_menu_button_get_popover(GTK_MENU_BUTTON(menu_button));
    gtk_widget_add_css_class(GTK_WIDGET(popover), "pf-menu");
    g_object_unref(menu);
    gtk_box_append(GTK_BOX(toolbar), menu_button);
    gtk_box_append(GTK_BOX(main_box), toolbar);

    GtkWidget *content = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_set_vexpand(content, TRUE);
    app->sidebar = gtk_box_new(GTK_ORIENTATION_VERTICAL, 1);
    gtk_widget_add_css_class(app->sidebar, "pf-sidebar");
    GtkWidget *sidebar_scroll = gtk_scrolled_window_new();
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
    app->status = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(app->status), 0);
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
    GFile *home = g_file_new_for_path(g_get_home_dir());
    new_tab(app, home);
    g_object_unref(home);
    gtk_window_present(GTK_WINDOW(app->window));
}

static void on_open(GtkApplication *application, GFile **files, gint n_files,
    const char *hint, gpointer user_data) {
    (void)hint;
    FileApp *app = user_data;
    on_activate(application, app);
    for (gint i = 0; i < n_files; i++) {
        if (g_file_query_file_type(files[i], G_FILE_QUERY_INFO_NONE, NULL) ==
            G_FILE_TYPE_DIRECTORY) new_tab(app, files[i]);
        else if (app->active) open_file(app->active, files[i], FALSE);
    }
}

int main(int argc, char **argv) {
    FileApp app = {0};
    GtkApplication *application = gtk_application_new("org.plume.Files",
        G_APPLICATION_HANDLES_OPEN);
    g_signal_connect(application, "activate", G_CALLBACK(on_activate), &app);
    g_signal_connect(application, "open", G_CALLBACK(on_open), &app);
    int status = g_application_run(G_APPLICATION(application), argc, argv);
    if (app.theme_timer) g_source_remove(app.theme_timer);
    g_clear_object(&app.theme_monitor);
    g_clear_object(&app.css_provider);
    g_clear_pointer(&app.clipboard_files, g_ptr_array_unref);
    g_clear_object(&app.clipboard_provider);
    g_clear_object(&app.volumes);
    g_clear_pointer(&app.tabs, g_ptr_array_unref);
    g_object_unref(application);
    return status;
}
