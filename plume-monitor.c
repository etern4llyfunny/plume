#include "plume-ui.h"
#include <cairo.h>
#include <errno.h>
#include <sys/stat.h>
#include <sys/pidfd.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/statvfs.h>
#include <unistd.h>

#define HISTORY_SECONDS 90
#define SAMPLE_MS 1500
#define HIST_LEN (HISTORY_SECONDS * 1000 / SAMPLE_MS + 1)

enum { COL_PROCESS, COL_PID, COL_CPU, COL_RAM };

typedef struct {
    GObject parent_instance;
    pid_t pid;
    unsigned long long started;
    unsigned long long ticks;
    char *name;
    char *search;
    double cpu_pct;
    double mem_mb;
    gboolean can_end;
} ProcEntry;

typedef GObjectClass ProcEntryClass;
G_DEFINE_TYPE(ProcEntry, proc_entry, G_TYPE_OBJECT)

static void proc_entry_finalize(GObject *object) {
    ProcEntry *entry = (ProcEntry *)object;
    g_free(entry->name);
    g_free(entry->search);
    G_OBJECT_CLASS(proc_entry_parent_class)->finalize(object);
}

static void proc_entry_class_init(ProcEntryClass *klass) {
    G_OBJECT_CLASS(klass)->finalize = proc_entry_finalize;
}

static void proc_entry_init(ProcEntry *entry) { (void)entry; }

typedef struct {
    GtkWidget *win;
    GtkWidget *cpu_lbl;
    GtkWidget *ram_lbl;
    GtkWidget *disk_lbl;
    GtkWidget *graph;
    GtkWidget *ram_key;
    GtkWidget *time_label;
    GtkWidget *search;
    GtkColumnView *table;
    GtkColumnViewColumn *ram_column;
    GListStore *processes;
    GtkCustomFilter *filter;
    GtkSingleSelection *selection;
    GtkWidget *end_button;
    GtkWidget *empty;
    char *query;
    gboolean paused;
    double cpu_hist[HIST_LEN];
    double ram_hist[HIST_LEN];
    gint64 times[HIST_LEN];
    int hist_pos;
    unsigned long long prev_total;
    unsigned long long prev_idle;
    guint samples;
    guint timer_id;
} MonApp;

static void draw_history(MonApp *st, cairo_t *cr, int width, int height, const double *values,
    const GdkRGBA *color, gboolean dashed) {
    int latest = (st->hist_pos + HIST_LEN - 1) % HIST_LEN;
    gint64 previous = 0;
    double x = 0, y = 0;
    const double pattern[] = { 5, 4 };
    cairo_save(cr);
    gdk_cairo_set_source_rgba(cr, color);
    cairo_set_line_width(cr, 2.0);
    cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
    if (dashed) cairo_set_dash(cr, pattern, G_N_ELEMENTS(pattern), 0);
    for (int i = HIST_LEN - (int)st->samples; i < HIST_LEN; i++) {
        int idx = (st->hist_pos + i) % HIST_LEN;
        double age = (st->times[latest] - st->times[idx]) / (double)G_USEC_PER_SEC;
        if (age > HISTORY_SECONDS || values[idx] < 0) continue;
        x = 4 + (width - 8) * (1 - age / HISTORY_SECONDS);
        y = 4 + (height - 8) * (1 - CLAMP(values[idx], 0.0, 100.0) / 100);
        /* Leave a gap when collection was paused or the machine slept. */
        if (!previous || st->times[idx] - previous > 3 * SAMPLE_MS * 1000)
            cairo_move_to(cr, x, y);
        else
            cairo_line_to(cr, x, y);
        previous = st->times[idx];
    }
    cairo_stroke(cr);
    if (previous && previous == st->times[latest]) {
        cairo_arc(cr, x, y, 3, 0, 2 * G_PI);
        cairo_fill(cr);
    }
    cairo_restore(cr);
}

static void draw_graph(GtkDrawingArea *area, cairo_t *cr, int w, int h, gpointer data) {
    MonApp *st = data;
    GdkRGBA cpu, ram, grid;
    gtk_widget_get_color(GTK_WIDGET(area), &cpu);
    gtk_widget_get_color(st->ram_key, &ram);
    gtk_widget_get_color(st->time_label, &grid);
    grid.alpha = 0.18;
    gdk_cairo_set_source_rgba(cr, &grid);
    cairo_set_line_width(cr, 1);
    for (int i = 1; i < 4; i++) {
        double y = (int)(4 + (h - 8) * (i / 4.0)) + 0.5;
        cairo_move_to(cr, 0, y);
        cairo_line_to(cr, w, y);
    }
    cairo_stroke(cr);
    draw_history(st, cr, w, h, st->cpu_hist, &cpu, FALSE);
    draw_history(st, cr, w, h, st->ram_hist, &ram, TRUE);
}

static gboolean read_proc(pid_t pid, ProcEntry *entry) {
    char path[64];
    g_snprintf(path, sizeof path, "/proc/%d/stat", pid);
    g_autofree char *line = NULL;
    if (!g_file_get_contents(path, &line, NULL, NULL)) return FALSE;
    /* comm (field 2) may itself contain spaces or closing parentheses. */
    char *left = strchr(line, '(');
    char *right = strrchr(line, ')');
    if (!left || !right || right <= left) return FALSE;
    unsigned long long utime, stime, started;
    long rss;
    /* Fields 14, 15, 22 and 24 in /proc/pid/stat. */
    if (sscanf(right + 1, " %*s %*s %*s %*s %*s %*s %*s %*s %*s %*s %*s"
               " %llu %llu %*s %*s %*s %*s %*s %*s %llu %*s %ld",
               &utime, &stime, &started, &rss) != 4) return FALSE;
    entry->pid = pid;
    entry->started = started;
    entry->ticks = utime + stime;
    entry->mem_mb = MAX(0L, rss) * (double)sysconf(_SC_PAGESIZE) / (1024.0 * 1024.0);
    entry->name = g_utf8_make_valid(left + 1, right - left - 1);
    g_strdelimit(entry->name, "\n\r\t", ' ');
    g_autofree char *folded = g_utf8_casefold(entry->name, -1);
    entry->search = g_strdup_printf("%s %d", folded, pid);
    struct stat info;
    entry->can_end = pid > 1 && pid != getpid() && stat(path, &info) == 0 &&
        info.st_uid == geteuid();
    return TRUE;
}

typedef struct {
    GWeakRef window;
    int fd;
} EndRequest;

static void show_process_error(GtkWindow *window, const char *detail) {
    g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("Не удалось завершить процесс");
    gtk_alert_dialog_set_detail(alert, detail);
    gtk_alert_dialog_show(alert, window);
}

static void end_confirmed(GObject *source, GAsyncResult *result, gpointer data) {
    EndRequest *request = data;
    g_autoptr(GtkWindow) window = g_weak_ref_get(&request->window);
    int answer = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(source), result, NULL);
    if (answer == 1 && window && pidfd_send_signal(request->fd, SIGTERM, NULL, 0) < 0)
        show_process_error(window, g_strerror(errno));
    close(request->fd);
    g_weak_ref_clear(&request->window);
    g_free(request);
}

static void on_kill_proc(GtkButton *button, gpointer data) {
    MonApp *st = data;
    ProcEntry *entry = gtk_single_selection_get_selected_item(st->selection);
    if (!entry || !entry->can_end) return;
    GtkWindow *window = GTK_WINDOW(gtk_widget_get_root(GTK_WIDGET(button)));
    /* Hold the identity across refreshes and the asynchronous confirmation. */
    int fd = pidfd_open(entry->pid, 0);
    if (fd < 0) {
        show_process_error(window, g_strerror(errno));
        return;
    }
    g_autoptr(GObject) current = g_object_new(proc_entry_get_type(), NULL);
    ProcEntry *check = (ProcEntry *)current;
    if (!read_proc(entry->pid, check) || check->started != entry->started ||
        g_strcmp0(check->name, entry->name) || !check->can_end) {
        close(fd);
        show_process_error(window, "Процесс уже завершился или изменился.");
        return;
    }
    EndRequest *request = g_new0(EndRequest, 1);
    g_weak_ref_init(&request->window, window);
    request->fd = fd;
    const char *buttons[] = { "Отмена", "Завершить", NULL };
    g_autoptr(GtkAlertDialog) alert = gtk_alert_dialog_new("Завершить «%s» (PID %d)?",
        entry->name, entry->pid);
    gtk_alert_dialog_set_detail(alert, "Несохранённые данные приложения могут быть потеряны.");
    gtk_alert_dialog_set_buttons(alert, buttons);
    gtk_alert_dialog_set_cancel_button(alert, 0);
    gtk_alert_dialog_set_default_button(alert, 0);
    gtk_alert_dialog_choose(alert, window, NULL, end_confirmed, request);
}

static void setup_cell(GtkSignalListItemFactory *factory, GtkListItem *item, gpointer data) {
    (void)factory;
    int column = GPOINTER_TO_INT(data);
    GtkWidget *label = gtk_label_new(NULL);
    gtk_label_set_xalign(GTK_LABEL(label), column == COL_PROCESS ? 0.0f : 1.0f);
    if (column == COL_PROCESS) gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_END);
    if (column == COL_PID) gtk_widget_add_css_class(label, "pm-muted");
    gtk_list_item_set_child(item, label);
}

static void bind_cell(GtkSignalListItemFactory *factory, GtkListItem *item, gpointer data) {
    (void)factory;
    ProcEntry *entry = gtk_list_item_get_item(item);
    GtkWidget *cell = gtk_list_item_get_child(item);
    char text[48];
    switch (GPOINTER_TO_INT(data)) {
        case COL_PROCESS:
            gtk_label_set_text(GTK_LABEL(cell), entry->name);
            return;
        case COL_PID: g_snprintf(text, sizeof text, "%d", entry->pid); break;
        case COL_CPU: g_snprintf(text, sizeof text, "%.1f %%", entry->cpu_pct); break;
        case COL_RAM: g_snprintf(text, sizeof text, "%.1f МиБ", entry->mem_mb); break;
        default: return;
    }
    gtk_label_set_text(GTK_LABEL(cell), text);
}

static gint compare_proc(gconstpointer a, gconstpointer b, gpointer data) {
    const ProcEntry *left = a, *right = b;
    double x, y;
    switch (GPOINTER_TO_INT(data)) {
        case COL_PROCESS: return g_utf8_collate(left->name, right->name);
        case COL_CPU: x = left->cpu_pct; y = right->cpu_pct; break;
        case COL_RAM: x = left->mem_mb; y = right->mem_mb; break;
        default: x = left->pid; y = right->pid; break;
    }
    if (x != y) return (x > y) - (x < y);
    return (left->pid > right->pid) - (left->pid < right->pid);
}

static gboolean matches_proc(gpointer item, gpointer data) {
    const ProcEntry *entry = item;
    MonApp *st = data;
    return !st->query || strstr(entry->search, st->query) != NULL;
}

static void update_empty(MonApp *st);

static void filter_changed(GtkEditable *editable, gpointer data) {
    MonApp *st = data;
    g_free(st->query);
    st->query = g_utf8_casefold(gtk_editable_get_text(editable), -1);
    gtk_filter_changed(GTK_FILTER(st->filter), GTK_FILTER_CHANGE_DIFFERENT);
    update_empty(st);
}

static void stop_search(GtkSearchEntry *entry, gpointer data) {
    gtk_editable_set_text(GTK_EDITABLE(entry), "");
    gtk_widget_grab_focus(GTK_WIDGET(data));
}

static void selection_changed(GObject *selection, GParamSpec *spec, gpointer data) {
    (void)selection; (void)spec;
    MonApp *st = data;
    ProcEntry *entry = gtk_single_selection_get_selected_item(st->selection);
    gtk_widget_set_sensitive(st->end_button, entry && entry->can_end);
}

static void update_empty(MonApp *st) {
    gtk_widget_set_visible(st->empty, !g_list_model_get_n_items(G_LIST_MODEL(st->selection)));
}

static GtkWidget *process_table(MonApp *st) {
    st->processes = g_list_store_new(proc_entry_get_type());
    st->filter = gtk_custom_filter_new(matches_proc, st, NULL);
    GtkFilterListModel *filtered = gtk_filter_list_model_new(
        G_LIST_MODEL(g_object_ref(st->processes)), GTK_FILTER(st->filter));
    GtkSortListModel *sorted = gtk_sort_list_model_new(G_LIST_MODEL(filtered), NULL);
    st->selection = gtk_single_selection_new(G_LIST_MODEL(sorted));
    gtk_single_selection_set_autoselect(st->selection, FALSE);
    gtk_single_selection_set_can_unselect(st->selection, TRUE);
    g_signal_connect(st->selection, "notify::selected-item", G_CALLBACK(selection_changed), st);
    GtkWidget *view = gtk_column_view_new(GTK_SELECTION_MODEL(st->selection));
    st->table = GTK_COLUMN_VIEW(view);
    gtk_widget_add_css_class(view, "pm-processes");
    const char *headers[] = { "Процесс", "PID", "ЦП", "Память" };
    for (guint i = 0; i < G_N_ELEMENTS(headers); i++) {
        GtkListItemFactory *factory = gtk_signal_list_item_factory_new();
        g_signal_connect(factory, "setup", G_CALLBACK(setup_cell), GINT_TO_POINTER(i));
        g_signal_connect(factory, "bind", G_CALLBACK(bind_cell), GINT_TO_POINTER(i));
        g_autoptr(GtkColumnViewColumn) column = gtk_column_view_column_new(headers[i], factory);
        if (i == COL_PROCESS) gtk_column_view_column_set_expand(column, TRUE);
        else gtk_column_view_column_set_fixed_width(column, i == COL_RAM ? 136 : 108);
        g_autoptr(GtkCustomSorter) sorter = gtk_custom_sorter_new(compare_proc, GINT_TO_POINTER(i), NULL);
        gtk_column_view_column_set_sorter(column, GTK_SORTER(sorter));
        gtk_column_view_append_column(GTK_COLUMN_VIEW(view), column);
        if (i == COL_RAM) st->ram_column = column;
        if (i == COL_CPU)
            gtk_column_view_sort_by_column(GTK_COLUMN_VIEW(view), column, GTK_SORT_DESCENDING);
    }
    gtk_sort_list_model_set_sorter(sorted, gtk_column_view_get_sorter(GTK_COLUMN_VIEW(view)));
    return view;
}

static void sample_processes(MonApp *st, unsigned long long elapsed) {
    g_autoptr(GDir) proc = g_dir_open("/proc", 0, NULL);
    if (!proc) return;
    g_autoptr(GHashTable) old = g_hash_table_new(g_direct_hash, g_direct_equal);
    guint count = g_list_model_get_n_items(G_LIST_MODEL(st->processes));
    for (guint i = 0; i < count; i++) {
        ProcEntry *entry = g_list_model_get_item(G_LIST_MODEL(st->processes), i);
        g_hash_table_insert(old, GINT_TO_POINTER(entry->pid), entry);
        g_object_unref(entry);  /* the list store holds it until splice */
    }
    long cpus = MAX(1L, sysconf(_SC_NPROCESSORS_ONLN));
    g_autoptr(GPtrArray) next = g_ptr_array_new_with_free_func(g_object_unref);
    const char *name;
    while ((name = g_dir_read_name(proc))) {
        if (!g_ascii_isdigit(*name)) continue;
        pid_t pid = (pid_t)atoi(name);
        ProcEntry *entry = g_object_new(proc_entry_get_type(), NULL);
        if (!read_proc(pid, entry)) {
            g_object_unref(entry);
            continue;
        }
        const ProcEntry *prev = g_hash_table_lookup(old, GINT_TO_POINTER(pid));
        if (prev && prev->started == entry->started && entry->ticks >= prev->ticks && elapsed)
            entry->cpu_pct = 100.0 * (entry->ticks - prev->ticks) * cpus / elapsed;
        g_ptr_array_add(next, entry);
    }
    ProcEntry *selected = gtk_single_selection_get_selected_item(st->selection);
    pid_t pid = selected ? selected->pid : 0;
    unsigned long long started = selected ? selected->started : 0;
    g_list_store_splice(st->processes, 0, count, next->pdata, next->len);
    if (pid) {
        GListModel *rows = G_LIST_MODEL(st->selection);
        for (guint i = 0; i < g_list_model_get_n_items(rows); i++) {
            g_autoptr(GObject) object = g_list_model_get_item(rows, i);
            const ProcEntry *entry = (ProcEntry *)object;
            if (entry->pid == pid && entry->started == started) {
                gtk_single_selection_set_selected(st->selection, i);
                break;
            }
        }
    }
    update_empty(st);
}

static gboolean refresh_stats(gpointer data) {
    MonApp *st = data;
    if (!st->win) return G_SOURCE_REMOVE;
    if (st->paused) return G_SOURCE_CONTINUE;

    /* 1. CPU */
    unsigned long long u = 0, n = 0, s = 0, idle = 0, iow = 0, irq = 0, sirq = 0, steal = 0;
    FILE *f = fopen("/proc/stat", "r");
    if (!f) return G_SOURCE_CONTINUE;
    int fields = fscanf(f, "cpu %llu %llu %llu %llu %llu %llu %llu %llu",
        &u, &n, &s, &idle, &iow, &irq, &sirq, &steal);
    fclose(f);
    if (fields < 4) return G_SOURCE_CONTINUE;
    unsigned long long cur_idle = idle + iow;
    unsigned long long cur_total = u + n + s + idle + iow + irq + sirq + steal;
    unsigned long long dt_total = st->prev_total && cur_total > st->prev_total
        ? cur_total - st->prev_total : 0;
    unsigned long long dt_idle = cur_idle > st->prev_idle ? cur_idle - st->prev_idle : 0;
    double cpu_pct = dt_total ? 100.0 * (dt_total - MIN(dt_idle, dt_total)) / dt_total : -1;
    st->prev_total = cur_total;
    st->prev_idle = cur_idle;

    /* 2. RAM */
    unsigned long long mem_total = 0, mem_avail = 0;
    FILE *mf = fopen("/proc/meminfo", "r");
    if (mf) {
        char key[64];
        unsigned long long val = 0;
        while (fscanf(mf, "%63s %llu %*s", key, &val) == 2) {
            if (strcmp(key, "MemTotal:") == 0) mem_total = val;
            else if (strcmp(key, "MemAvailable:") == 0) mem_avail = val;
        }
        fclose(mf);
    }
    mem_avail = MIN(mem_avail, mem_total);
    double ram_used_gb = (double)(mem_total - mem_avail) / (1024.0 * 1024.0);
    double ram_total_gb = (double)mem_total / (1024.0 * 1024.0);
    double ram_pct = mem_total ? (100.0 * (double)(mem_total - mem_avail) / (double)mem_total) : -1.0;

    /* 3. Disk */
    struct statvfs sv;
    double disk_used = 0, disk_tot = 0;
    if (statvfs("/", &sv) == 0 && sv.f_blocks > 0) {
        disk_tot = (double)sv.f_blocks * sv.f_frsize / (1024.0 * 1024.0 * 1024.0);
        disk_used = (double)(sv.f_blocks - sv.f_bfree) * sv.f_frsize / (1024.0 * 1024.0 * 1024.0);
    }

    char buf[128];
    g_snprintf(buf, sizeof(buf), "%.1f %%", cpu_pct);
    gtk_label_set_text(GTK_LABEL(st->cpu_lbl), dt_total ? buf : "…");
    g_snprintf(buf, sizeof(buf), "%.1f из %.1f ГиБ · %.0f %%", ram_used_gb, ram_total_gb, ram_pct);
    gtk_label_set_text(GTK_LABEL(st->ram_lbl), mem_total ? buf : "—");
    g_snprintf(buf, sizeof(buf), "%.0f из %.0f ГиБ", disk_used, disk_tot);
    gtk_label_set_text(GTK_LABEL(st->disk_lbl), disk_tot > 0 ? buf : "—");

    st->times[st->hist_pos] = g_get_monotonic_time();
    st->cpu_hist[st->hist_pos] = cpu_pct;
    st->ram_hist[st->hist_pos] = ram_pct;
    st->hist_pos = (st->hist_pos + 1) % HIST_LEN;
    if (st->samples < HIST_LEN) st->samples++;
    gtk_widget_queue_draw(st->graph);

    sample_processes(st, dt_total);
    return G_SOURCE_CONTINUE;
}

static void on_pause(GtkButton *button, gpointer data) {
    MonApp *st = data;
    st->paused = !st->paused;
    gtk_button_set_icon_name(button, st->paused ? "media-playback-start-symbolic" :
        "media-playback-pause-symbolic");
    const char *label = st->paused ? "Продолжить обновление" : "Приостановить обновление";
    gtk_widget_set_tooltip_text(GTK_WIDGET(button), label);
    gtk_accessible_update_property(GTK_ACCESSIBLE(button), GTK_ACCESSIBLE_PROPERTY_LABEL, label, -1);
    gtk_label_set_text(GTK_LABEL(st->time_label), st->paused ? "Пауза" : "Сейчас");
    if (!st->paused) {
        st->prev_total = st->prev_idle = 0;
        refresh_stats(st);
    }
}

static GtkWidget *stat_column(GtkWidget *row, const char *name, const char *style, GtkWidget **key) {
    GtkWidget *column = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    GtkWidget *heading = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    if (style) {
        GtkWidget *sample = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
        gtk_widget_set_valign(sample, GTK_ALIGN_CENTER);
        gtk_widget_add_css_class(sample, style);
        gtk_box_append(GTK_BOX(heading), sample);
        if (key) *key = sample;
    }
    gtk_box_append(GTK_BOX(heading), plume_label(name, "pm-muted"));
    gtk_box_append(GTK_BOX(column), heading);
    GtkWidget *value = plume_label("…", "pm-value");
    gtk_label_set_ellipsize(GTK_LABEL(value), PANGO_ELLIPSIZE_END);
    gtk_box_append(GTK_BOX(column), value);
    gtk_widget_set_hexpand(column, TRUE);
    gtk_box_append(GTK_BOX(row), column);
    return value;
}

static void on_activate(GtkApplication *app, gpointer d) {
    MonApp *st = d;
    if (st->win) { gtk_window_present(GTK_WINDOW(st->win)); return; }

    st->win = plume_app_window(app);
    gtk_widget_add_css_class(st->win, "pm-win");
    gtk_window_set_title(GTK_WINDOW(st->win), "Системный монитор — Plume");
    gtk_window_set_default_size(GTK_WINDOW(st->win), 820, 600);

    GtkWidget *hb = plume_header_bar();
    GtkWidget *title = plume_label("Системный монитор", "title");
    gtk_label_set_ellipsize(GTK_LABEL(title), PANGO_ELLIPSIZE_END);
    gtk_header_bar_set_title_widget(GTK_HEADER_BAR(hb), title);
    GtkWidget *pause = plume_icon_button("media-playback-pause-symbolic", "Приостановить обновление");
    g_signal_connect(pause, "clicked", G_CALLBACK(on_pause), st);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(hb), pause);
    gtk_window_set_titlebar(GTK_WINDOW(st->win), hb);

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_set_margin_top(root, 16);
    gtk_widget_set_margin_bottom(root, 16);
    gtk_widget_set_margin_start(root, 16);
    gtk_widget_set_margin_end(root, 16);

    GtkWidget *summary = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(summary, "pm-card");
    GtkWidget *stats_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 16);
    st->cpu_lbl = stat_column(stats_row, "Процессор", "pm-cpu-key", NULL);
    st->ram_lbl = stat_column(stats_row, "Память", "pm-ram-key", &st->ram_key);
    st->disk_lbl = stat_column(stats_row, "Диск /", NULL, NULL);
    gtk_box_append(GTK_BOX(summary), stats_row);

    st->graph = gtk_drawing_area_new();
    gtk_widget_add_css_class(st->graph, "pm-graph");
    gtk_widget_set_size_request(st->graph, -1, 84);
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(st->graph), draw_graph, st, NULL);
    gtk_box_append(GTK_BOX(summary), st->graph);
    GtkWidget *axis = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    GtkWidget *span = plume_label(G_STRINGIFY(HISTORY_SECONDS) " с назад", "pm-muted");
    gtk_widget_set_hexpand(span, TRUE);
    gtk_box_append(GTK_BOX(axis), span);
    st->time_label = plume_label("Сейчас", "pm-muted");
    gtk_box_append(GTK_BOX(axis), st->time_label);
    gtk_box_append(GTK_BOX(summary), axis);
    gtk_box_append(GTK_BOX(root), summary);

    st->search = gtk_search_entry_new();
    gtk_widget_add_css_class(st->search, "pm-entry");
    g_object_set(st->search, "placeholder-text", "Название процесса или PID", NULL);
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_hexpand(st->search, TRUE);
    gtk_box_append(GTK_BOX(actions), st->search);
    st->end_button = gtk_button_new_with_label("Завершить…");
    gtk_widget_add_css_class(st->end_button, "pm-kill");
    gtk_widget_set_sensitive(st->end_button, FALSE);
    g_signal_connect(st->end_button, "clicked", G_CALLBACK(on_kill_proc), st);
    gtk_box_append(GTK_BOX(actions), st->end_button);
    gtk_box_append(GTK_BOX(root), actions);

    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(scroll, TRUE);
    GtkWidget *table_view = process_table(st);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), table_view);
    g_signal_connect(st->search, "changed", G_CALLBACK(filter_changed), st);
    g_signal_connect(st->search, "stop-search", G_CALLBACK(stop_search), table_view);
    GtkWidget *table = gtk_overlay_new();
    gtk_overlay_set_child(GTK_OVERLAY(table), scroll);
    st->empty = plume_label("Процессов не найдено", "pm-muted");
    gtk_widget_set_halign(st->empty, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(st->empty, GTK_ALIGN_CENTER);
    gtk_overlay_add_overlay(GTK_OVERLAY(table), st->empty);
    gtk_box_append(GTK_BOX(root), table);

    gtk_window_set_child(GTK_WINDOW(st->win), root);
    refresh_stats(st);
    st->timer_id = g_timeout_add(SAMPLE_MS, refresh_stats, st);
    gtk_window_present(GTK_WINDOW(st->win));
}

static int command_line(GApplication *app, GApplicationCommandLine *cmd, gpointer data) {
    MonApp *st = data;
    GVariantDict *options = g_application_command_line_get_options_dict(cmd);
    g_application_activate(app);
    if (g_variant_dict_contains(options, "memory")) {
        gtk_column_view_sort_by_column(st->table, NULL, GTK_SORT_DESCENDING);
        gtk_column_view_sort_by_column(st->table, st->ram_column, GTK_SORT_DESCENDING);
        if (g_list_model_get_n_items(G_LIST_MODEL(st->selection)))
            gtk_column_view_scroll_to(st->table, 0, NULL, GTK_LIST_SCROLL_NONE, NULL);
    }
    return 0;
}

int main(int argc, char **argv) {
    MonApp st = {0};
    GtkApplication *app = gtk_application_new("org.ouvert.plume.monitor", G_APPLICATION_HANDLES_COMMAND_LINE);
    g_application_add_main_option(G_APPLICATION(app), "memory", 0, G_OPTION_FLAG_NONE,
        G_OPTION_ARG_NONE, "Показать процессы по убыванию расхода памяти", NULL);
    g_signal_connect(app, "command-line", G_CALLBACK(command_line), &st);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    if (st.timer_id) g_source_remove(st.timer_id);
    g_clear_object(&st.processes);
    g_free(st.query);
    g_object_unref(app);
    return res;
}
