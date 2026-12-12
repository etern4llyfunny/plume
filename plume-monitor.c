#include <gtk/gtk.h>
#include <cairo.h>
#include <ctype.h>
#include <dirent.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/statvfs.h>
#include <unistd.h>

#define HIST_LEN 60

typedef struct {
    pid_t pid;
    char name[64];
    double cpu_pct;
    double mem_mb;
} ProcEntry;

typedef struct {
    pid_t pid;
    unsigned long long total_ticks;
} PrevTick;

typedef struct {
    GtkApplication *app;
    GtkWidget *win;
    GtkWidget *cpu_lbl;
    GtkWidget *ram_lbl;
    GtkWidget *disk_lbl;
    GtkWidget *graph;
    GtkWidget *search;
    GtkWidget *proc_box;
    GtkCssProvider *css;
    GFileMonitor *theme_mon;
    double cpu_hist[HIST_LEN];
    double ram_hist[HIST_LEN];
    int hist_pos;
    unsigned long long prev_total;
    unsigned long long prev_idle;
    GArray *prev_procs;
    guint timer_id;
    char accent[8];
    gboolean light;
} MonApp;

static void apply_theme(MonApp *st) {
    st->light = FALSE;
    g_strlcpy(st->accent, "#2f7fe6", sizeof(st->accent));
    char *path = g_build_filename(g_get_user_config_dir(), "plume", "theme.ini", NULL);
    char *content = NULL;
    if (g_file_get_contents(path, &content, NULL, NULL)) {
        char **lines = g_strsplit(content, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            if (g_str_equal(lines[i], "mode=light")) st->light = TRUE;
            if (g_str_has_prefix(lines[i], "accent=") &&
                strlen(lines[i] + 7) == 7 && lines[i][7] == '#')
                g_strlcpy(st->accent, lines[i] + 7, sizeof(st->accent));
        }
        g_strfreev(lines);
        g_free(content);
    }
    g_free(path);

    const char *bg = st->light ? "#f3f5f9" : "#171a21";
    const char *bg_alt = st->light ? "#e8ecf3" : "#13161c";
    const char *bg_hov = st->light ? "#dce2ec" : "#1c212b";
    const char *border = st->light ? "#cdd5e2" : "#252b37";
    const char *fg = st->light ? "#171c26" : "#edf0f5";
    const char *muted = st->light ? "#667185" : "#8b96a8";

    char *css = g_strdup_printf(
        "window.pm-win, window.background.pm-win { background: %s; color: %s;"
        " font-family: 'Onest', 'Sora', sans-serif; font-size: 13px; }"
        "window.pm-win headerbar { background: %s; color: %s; border-bottom: 1px solid %s;"
        " box-shadow: none; min-height: 34px; padding: 0 6px; border-radius: 0; }"
        "button.pm-wbtn { min-width: 32px; min-height: 26px; padding: 0; margin: 4px 1px;"
        " background: transparent; border: 1px solid transparent; border-radius: 5px; box-shadow: none; }"
        "button.pm-wbtn:hover { background: %s; border-color: %s; }"
        "button.pm-wbtn.pm-close:hover { background: #e04f3e; border-color: #e04f3e; color: #fff; }"
        "box.pm-card { background: %s; border: 1px solid %s; border-radius: 8px; padding: 12px 14px; }"
        "label.pm-title { font-size: 15px; font-weight: 700; }"
        "label.pm-muted { color: %s; font-size: 12px; }"
        "entry.pm-entry { background: %s; color: %s; border: 1px solid %s; border-radius: 6px; padding: 5px 10px; }"
        "box.pm-row { background: %s; border: 1px solid %s; border-radius: 6px; padding: 7px 10px; }"
        "button.pm-kill { background: %s; color: #e04f3e; border: 1px solid %s;"
        " border-radius: 5px; padding: 3px 9px; background-image: none; box-shadow: none; }"
        "button.pm-kill:hover { background: #e04f3e; color: #fff; border-color: #e04f3e; }",
        bg, fg, bg_alt, fg, border,
        bg_hov, border,
        bg_alt, border, muted,
        bg_alt, fg, border,
        bg_alt, border,
        bg_hov, border);
    gtk_css_provider_load_from_string(st->css, css);
    g_free(css);
}

static void on_theme_changed(GFileMonitor *m, GFile *f, GFile *o,
    GFileMonitorEvent ev, gpointer d) {
    (void)m; (void)f; (void)o; (void)ev;
    apply_theme(d);
}

static void parse_hex(const char *hex, double *r, double *g, double *b) {
    unsigned int ur = 47, ug = 127, ub = 230;
    if (hex && hex[0] == '#') sscanf(hex + 1, "%02x%02x%02x", &ur, &ug, &ub);
    *r = ur / 255.0; *g = ug / 255.0; *b = ub / 255.0;
}

static void draw_graph(GtkDrawingArea *area, cairo_t *cr, int w, int h, gpointer data) {
    (void)area;
    MonApp *st = data;
    cairo_set_source_rgba(cr, st->light ? 0.91 : 0.09, st->light ? 0.93 : 0.10, st->light ? 0.96 : 0.13, 1.0);
    cairo_rectangle(cr, 0, 0, w, h);
    cairo_fill(cr);

    cairo_set_source_rgba(cr, 0.5, 0.55, 0.65, 0.18);
    cairo_set_line_width(cr, 1.0);
    for (int i = 1; i < 4; i++) {
        double y = h * (i / 4.0);
        cairo_move_to(cr, 0, y);
        cairo_line_to(cr, w, y);
    }
    cairo_stroke(cr);

    double ar, ag, ab;
    parse_hex(st->accent, &ar, &ag, &ab);

    /* CPU кривая */
    cairo_set_source_rgba(cr, ar, ag, ab, 0.95);
    cairo_set_line_width(cr, 2.0);
    for (int i = 0; i < HIST_LEN; i++) {
        int idx = (st->hist_pos + i) % HIST_LEN;
        double x = (double)i / (HIST_LEN - 1) * w;
        double y = h - CLAMP(st->cpu_hist[idx], 0.0, 100.0) / 100.0 * (h - 6) - 3;
        if (i == 0) cairo_move_to(cr, x, y);
        else cairo_line_to(cr, x, y);
    }
    cairo_stroke(cr);

    /* RAM кривая */
    cairo_set_source_rgba(cr, 0.25, 0.78, 0.52, 0.85);
    cairo_set_line_width(cr, 1.6);
    for (int i = 0; i < HIST_LEN; i++) {
        int idx = (st->hist_pos + i) % HIST_LEN;
        double x = (double)i / (HIST_LEN - 1) * w;
        double y = h - CLAMP(st->ram_hist[idx], 0.0, 100.0) / 100.0 * (h - 6) - 3;
        if (i == 0) cairo_move_to(cr, x, y);
        else cairo_line_to(cr, x, y);
    }
    cairo_stroke(cr);
}

static unsigned long long find_prev_ticks(GArray *arr, pid_t pid) {
    for (guint i = 0; i < arr->len; i++) {
        PrevTick *p = &g_array_index(arr, PrevTick, i);
        if (p->pid == pid) return p->total_ticks;
    }
    return 0;
}

static int cmp_proc(const void *a, const void *b) {
    const ProcEntry *pa = a, *pb = b;
    if (pb->cpu_pct != pa->cpu_pct) return (pb->cpu_pct > pa->cpu_pct) ? 1 : -1;
    return (pb->mem_mb > pa->mem_mb) ? 1 : -1;
}

static void on_kill_proc(GtkButton *b, gpointer data) {
    (void)data;
    pid_t pid = (pid_t)GPOINTER_TO_INT(g_object_get_data(G_OBJECT(b), "pid"));
    if (pid > 1) kill(pid, SIGTERM);
}

static gboolean refresh_stats(gpointer data) {
    MonApp *st = data;
    if (!st->win) return G_SOURCE_REMOVE;

    /* 1. CPU */
    unsigned long long u = 0, n = 0, s = 0, idle = 0, iow = 0, irq = 0, sirq = 0, steal = 0;
    FILE *f = fopen("/proc/stat", "r");
    if (f) {
        if (fscanf(f, "cpu %llu %llu %llu %llu %llu %llu %llu %llu",
                &u, &n, &s, &idle, &iow, &irq, &sirq, &steal) >= 4) {}
        fclose(f);
    }
    unsigned long long cur_idle = idle + iow;
    unsigned long long cur_total = u + n + s + idle + iow + irq + sirq + steal;
    unsigned long long dt_total = (cur_total > st->prev_total) ? (cur_total - st->prev_total) : 1;
    unsigned long long dt_idle = (cur_idle > st->prev_idle) ? (cur_idle - st->prev_idle) : 0;
    double cpu_pct = st->prev_total ? (100.0 * (double)(dt_total - dt_idle) / (double)dt_total) : 0.0;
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
    double ram_used_gb = (double)(mem_total - mem_avail) / (1024.0 * 1024.0);
    double ram_total_gb = (double)mem_total / (1024.0 * 1024.0);
    double ram_pct = mem_total ? (100.0 * (double)(mem_total - mem_avail) / (double)mem_total) : 0.0;

    /* 3. Disk */
    struct statvfs sv;
    double disk_used = 0, disk_tot = 0;
    if (statvfs("/", &sv) == 0 && sv.f_blocks > 0) {
        disk_tot = (double)sv.f_blocks * sv.f_frsize / (1024.0 * 1024.0 * 1024.0);
        disk_used = (double)(sv.f_blocks - sv.f_bavail) * sv.f_frsize / (1024.0 * 1024.0 * 1024.0);
    }

    char buf[128];
    g_snprintf(buf, sizeof(buf), "Процессор: %.1f%%", cpu_pct);
    gtk_label_set_text(GTK_LABEL(st->cpu_lbl), buf);
    g_snprintf(buf, sizeof(buf), "Память: %.1f / %.1f ГиБ (%.0f%%)", ram_used_gb, ram_total_gb, ram_pct);
    gtk_label_set_text(GTK_LABEL(st->ram_lbl), buf);
    g_snprintf(buf, sizeof(buf), "Диск /: %.0f / %.0f ГиБ", disk_used, disk_tot);
    gtk_label_set_text(GTK_LABEL(st->disk_lbl), buf);

    st->cpu_hist[st->hist_pos] = cpu_pct;
    st->ram_hist[st->hist_pos] = ram_pct;
    st->hist_pos = (st->hist_pos + 1) % HIST_LEN;
    gtk_widget_queue_draw(st->graph);

    /* 4. Процессы */
    long page_kb = sysconf(_SC_PAGESIZE) / 1024;
    long ncpu = sysconf(_SC_NPROCESSORS_ONLN);
    if (ncpu < 1) ncpu = 1;

    GArray *new_prev = g_array_new(FALSE, FALSE, sizeof(PrevTick));
    GArray *procs = g_array_new(FALSE, FALSE, sizeof(ProcEntry));
    const char *needle_raw = gtk_editable_get_text(GTK_EDITABLE(st->search));
    char *needle = needle_raw && *needle_raw ? g_utf8_casefold(needle_raw, -1) : NULL;

    DIR *dir = opendir("/proc");
    if (dir) {
        struct dirent *de;
        while ((de = readdir(dir)) != NULL) {
            if (!isdigit((unsigned char)de->d_name[0])) continue;
            pid_t pid = (pid_t)atoi(de->d_name);
            char spath[64];
            g_snprintf(spath, sizeof(spath), "/proc/%d/stat", pid);
            FILE *pf = fopen(spath, "r");
            if (!pf) continue;
            char line[512];
            if (!fgets(line, sizeof(line), pf)) { fclose(pf); continue; }
            fclose(pf);

            char *lp = strchr(line, '(');
            char *rp = strrchr(line, ')');
            if (!lp || !rp || rp <= lp) continue;
            ProcEntry pe = {0};
            pe.pid = pid;
            size_t nlen = (size_t)(rp - lp - 1);
            if (nlen >= sizeof(pe.name)) nlen = sizeof(pe.name) - 1;
            memcpy(pe.name, lp + 1, nlen);

            unsigned long long ut = 0, stime = 0;
            long rss = 0;
            /* skip state + 10 fields to utime(14), stime(15), ... rss(24) */
            if (sscanf(rp + 2,
                "%*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %llu %llu %*d %*d %*d %*d %*d %*d %*u %*u %ld",
                &ut, &stime, &rss) >= 2) {
                unsigned long long ticks = ut + stime;
                PrevTick pt = { pid, ticks };
                g_array_append_val(new_prev, pt);
                unsigned long long prev_t = find_prev_ticks(st->prev_procs, pid);
                if (prev_t > 0 && ticks >= prev_t && dt_total > 0) {
                    pe.cpu_pct = 100.0 * (double)(ticks - prev_t) / (double)dt_total * (double)ncpu;
                }
                pe.mem_mb = (double)rss * (double)page_kb / 1024.0;
                if (needle) {
                    char *low = g_utf8_casefold(pe.name, -1);
                    gboolean match = strstr(low, needle) != NULL;
                    g_free(low);
                    if (!match) continue;
                }
                g_array_append_val(procs, pe);
            }
        }
        closedir(dir);
    }
    g_free(needle);
    g_array_unref(st->prev_procs);
    st->prev_procs = new_prev;

    qsort(procs->data, procs->len, sizeof(ProcEntry), cmp_proc);

    GtkWidget *ch;
    while ((ch = gtk_widget_get_first_child(st->proc_box)) != NULL)
        gtk_box_remove(GTK_BOX(st->proc_box), ch);

    guint lim = procs->len < 40 ? procs->len : 40;
    for (guint i = 0; i < lim; i++) {
        ProcEntry *pe = &g_array_index(procs, ProcEntry, i);
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
        gtk_widget_add_css_class(row, "pm-row");

        char pid_s[16];
        g_snprintf(pid_s, sizeof(pid_s), "%d", pe->pid);
        GtkWidget *pid_l = gtk_label_new(pid_s);
        gtk_widget_add_css_class(pid_l, "pm-muted");
        gtk_widget_set_size_request(pid_l, 56, -1);
        gtk_label_set_xalign(GTK_LABEL(pid_l), 0.0f);

        GtkWidget *name_l = gtk_label_new(pe->name);
        gtk_label_set_xalign(GTK_LABEL(name_l), 0.0f);
        gtk_label_set_ellipsize(GTK_LABEL(name_l), PANGO_ELLIPSIZE_END);
        gtk_widget_set_hexpand(name_l, TRUE);

        char cpu_s[24], mem_s[24];
        g_snprintf(cpu_s, sizeof(cpu_s), "CPU %.1f%%", pe->cpu_pct);
        g_snprintf(mem_s, sizeof(mem_s), "%.0f МиБ", pe->mem_mb);
        GtkWidget *cpu_l = gtk_label_new(cpu_s);
        gtk_widget_set_size_request(cpu_l, 88, -1);
        gtk_label_set_xalign(GTK_LABEL(cpu_l), 1.0f);
        GtkWidget *mem_l = gtk_label_new(mem_s);
        gtk_widget_set_size_request(mem_l, 78, -1);
        gtk_label_set_xalign(GTK_LABEL(mem_l), 1.0f);

        GtkWidget *kill_b = gtk_button_new_with_label("Завершить");
        gtk_widget_add_css_class(kill_b, "pm-kill");
        g_object_set_data(G_OBJECT(kill_b), "pid", GINT_TO_POINTER(pe->pid));
        g_signal_connect(kill_b, "clicked", G_CALLBACK(on_kill_proc), st);

        gtk_box_append(GTK_BOX(row), pid_l);
        gtk_box_append(GTK_BOX(row), name_l);
        gtk_box_append(GTK_BOX(row), cpu_l);
        gtk_box_append(GTK_BOX(row), mem_l);
        gtk_box_append(GTK_BOX(row), kill_b);
        gtk_box_append(GTK_BOX(st->proc_box), row);
    }
    g_array_unref(procs);
    return G_SOURCE_CONTINUE;
}

static void on_win_min(GtkButton *b, gpointer w) { (void)b; gtk_window_minimize(GTK_WINDOW(w)); }
static void on_win_max(GtkButton *b, gpointer w) {
    (void)b;
    if (gtk_window_is_maximized(GTK_WINDOW(w))) gtk_window_unmaximize(GTK_WINDOW(w));
    else gtk_window_maximize(GTK_WINDOW(w));
}
static void on_win_close(GtkButton *b, gpointer w) { (void)b; gtk_window_close(GTK_WINDOW(w)); }

static void on_activate(GtkApplication *app, gpointer d) {
    MonApp *st = d;
    if (st->win) { gtk_window_present(GTK_WINDOW(st->win)); return; }
    st->app = app;
    st->prev_procs = g_array_new(FALSE, FALSE, sizeof(PrevTick));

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
    gtk_widget_add_css_class(st->win, "pm-win");
    gtk_window_set_title(GTK_WINDOW(st->win), "Системный монитор — Plume");
    gtk_window_set_default_size(GTK_WINDOW(st->win), 820, 600);

    GtkWidget *hb = gtk_header_bar_new();
    gtk_header_bar_set_show_title_buttons(GTK_HEADER_BAR(hb), FALSE);
    gtk_header_bar_set_title_widget(GTK_HEADER_BAR(hb), gtk_label_new("Системный монитор"));
    GtkWidget *w_close = gtk_button_new_from_icon_name("window-close-symbolic");
    GtkWidget *w_max   = gtk_button_new_from_icon_name("window-maximize-symbolic");
    GtkWidget *w_min   = gtk_button_new_from_icon_name("window-minimize-symbolic");
    gtk_widget_add_css_class(w_close, "pm-wbtn");
    gtk_widget_add_css_class(w_close, "pm-close");
    gtk_widget_add_css_class(w_max, "pm-wbtn");
    gtk_widget_add_css_class(w_min, "pm-wbtn");
    g_signal_connect(w_close, "clicked", G_CALLBACK(on_win_close), st->win);
    g_signal_connect(w_max,   "clicked", G_CALLBACK(on_win_max),   st->win);
    g_signal_connect(w_min,   "clicked", G_CALLBACK(on_win_min),   st->win);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_close);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_max);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(hb), w_min);
    gtk_window_set_titlebar(GTK_WINDOW(st->win), hb);

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_set_margin_top(root, 14);
    gtk_widget_set_margin_bottom(root, 14);
    gtk_widget_set_margin_start(root, 14);
    gtk_widget_set_margin_end(root, 14);

    GtkWidget *summary = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(summary, "pm-card");
    GtkWidget *stats_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 16);
    st->cpu_lbl = gtk_label_new("Процессор: …");
    st->ram_lbl = gtk_label_new("Память: …");
    st->disk_lbl = gtk_label_new("Диск /: …");
    gtk_widget_add_css_class(st->cpu_lbl, "pm-title");
    gtk_widget_add_css_class(st->ram_lbl, "pm-title");
    gtk_widget_add_css_class(st->disk_lbl, "pm-title");
    gtk_box_append(GTK_BOX(stats_row), st->cpu_lbl);
    gtk_box_append(GTK_BOX(stats_row), st->ram_lbl);
    gtk_box_append(GTK_BOX(stats_row), st->disk_lbl);
    gtk_box_append(GTK_BOX(summary), stats_row);

    st->graph = gtk_drawing_area_new();
    gtk_widget_set_size_request(st->graph, -1, 100);
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(st->graph), draw_graph, st, NULL);
    gtk_box_append(GTK_BOX(summary), st->graph);
    GtkWidget *legend = gtk_label_new("Синяя линия — нагрузка CPU (%), зелёная — занятая ОЗУ (%)");
    gtk_widget_add_css_class(legend, "pm-muted");
    gtk_label_set_xalign(GTK_LABEL(legend), 0.0f);
    gtk_box_append(GTK_BOX(summary), legend);
    gtk_box_append(GTK_BOX(root), summary);

    st->search = gtk_search_entry_new();
    gtk_widget_add_css_class(st->search, "pm-entry");
    g_object_set(st->search, "placeholder-text", "Фильтр процессов по имени…", NULL);
    gtk_box_append(GTK_BOX(root), st->search);

    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(scroll, TRUE);
    st->proc_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 5);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), st->proc_box);
    gtk_box_append(GTK_BOX(root), scroll);

    gtk_window_set_child(GTK_WINDOW(st->win), root);
    refresh_stats(st);
    st->timer_id = g_timeout_add(1500, refresh_stats, st);
    gtk_window_present(GTK_WINDOW(st->win));
}

int main(int argc, char **argv) {
    MonApp st = {0};
    GtkApplication *app = gtk_application_new("org.ouvert.plume.monitor", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    if (st.timer_id) g_source_remove(st.timer_id);
    if (st.prev_procs) g_array_unref(st.prev_procs);
    if (st.theme_mon) g_object_unref(st.theme_mon);
    if (st.css) g_object_unref(st.css);
    g_object_unref(app);
    return res;
}
