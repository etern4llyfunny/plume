#include "plume-popup.h"
#include "plume-notifications.h"

typedef struct {
    GtkWidget *time, *date;
    guint timer;
} Clock;

static gboolean update_clock(gpointer data) {
    Clock *clock = data;
    g_autoptr(GDateTime) now = g_date_time_new_now_local();
    g_autofree char *time = g_date_time_format(now, "%H:%M");
    g_autofree char *date = g_date_time_format(now, "%A, %e %B");
    gtk_label_set_text(GTK_LABEL(clock->time), time);
    gtk_label_set_text(GTK_LABEL(clock->date), date);
    return G_SOURCE_CONTINUE;
}

static void free_clock(gpointer data) {
    Clock *clock = data;
    if (clock->timer) g_source_remove(clock->timer);
    g_free(clock);
}

static void today(GtkButton *button, gpointer data) {
    (void)button;
    g_autoptr(GDateTime) now = g_date_time_new_now_local();
#if GTK_CHECK_VERSION(4, 20, 0)
    gtk_calendar_set_date(GTK_CALENDAR(data), now);
#else
    gtk_calendar_select_day(GTK_CALENDAR(data), now);
#endif
}

static void open_settings(GtkButton *button, gpointer data) {
    (void)button;
    if (plume_start("plume-settings", "--page=notifications"))
        gtk_window_close(GTK_WINDOW(data));
}

static void on_activate(GtkApplication *app, gpointer data) {
    (void)data;
    GtkWindow *previous = gtk_application_get_active_window(app);
    if (previous) {
        gtk_window_close(previous);
        return;
    }
    plume_style_install(app);
    GtkWidget *win = gtk_application_window_new(app);
    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    plume_popup_init(win, card, "plume-calendar");
    plume_popup_place(card, PLUME_CLOCK);

    GtkWidget *left = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    GtkWidget *right = plume_notification_list();
    GtkWidget *heading = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *clock_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_widget_set_hexpand(clock_box, TRUE);
    Clock *clock = g_new0(Clock, 1);
    g_object_set_data_full(G_OBJECT(card), "clock", clock, free_clock);
    clock->time = plume_label(NULL, "cal-time");
    clock->date = plume_label(NULL, "cal-muted");
    gtk_box_append(GTK_BOX(clock_box), clock->time);
    gtk_box_append(GTK_BOX(clock_box), clock->date);
    update_clock(clock);
    clock->timer = g_timeout_add_seconds(1, update_clock, clock);
    gtk_box_append(GTK_BOX(heading), clock_box);
    GtkWidget *go_today = gtk_button_new_with_label("Сегодня");
    gtk_widget_set_valign(go_today, GTK_ALIGN_CENTER);
    gtk_box_append(GTK_BOX(heading), go_today);
    gtk_box_append(GTK_BOX(left), heading);

    GtkWidget *cal_sec = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_add_css_class(cal_sec, "cal-section");
    GtkWidget *cal = gtk_calendar_new();
    gtk_box_append(GTK_BOX(cal_sec), cal);
    gtk_box_append(GTK_BOX(left), cal_sec);
    g_signal_connect(go_today, "clicked", G_CALLBACK(today), cal);

    GtkWidget *quiet = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    gtk_widget_add_css_class(quiet, "plume-section");
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_widget_set_hexpand(text, TRUE);
    gtk_box_append(GTK_BOX(text), plume_label("Не беспокоить", "plume-title"));
    GtkWidget *status = plume_label("Проверка…", "plume-muted");
    gtk_box_append(GTK_BOX(text), status);
    gtk_box_append(GTK_BOX(quiet), text);
    gtk_box_append(GTK_BOX(quiet), plume_quiet_switch(status));
    GtkWidget *settings = plume_icon_button("preferences-system-symbolic", "Параметры уведомлений");
    g_signal_connect(settings, "clicked", G_CALLBACK(open_settings), win);
    gtk_box_append(GTK_BOX(quiet), settings);

    GListModel *monitors = gdk_display_get_monitors(gdk_display_get_default());
    g_autoptr(GdkMonitor) monitor = g_list_model_get_item(monitors, 0);
    GdkRectangle geometry = { 0 };
    if (monitor) gdk_monitor_get_geometry(monitor, &geometry);
    if (geometry.width < 800) {
        GtkWidget *stack = gtk_stack_new();
        gtk_stack_add_titled(GTK_STACK(stack), left, "date", "Календарь");
        gtk_stack_add_titled(GTK_STACK(stack), right, "notices", "Уведомления");
        GtkWidget *tabs = gtk_stack_switcher_new();
        gtk_stack_switcher_set_stack(GTK_STACK_SWITCHER(tabs), GTK_STACK(stack));
        gtk_widget_set_halign(tabs, GTK_ALIGN_CENTER);
        gtk_box_append(GTK_BOX(card), tabs);
        gtk_box_append(GTK_BOX(card), stack);
        gtk_box_append(GTK_BOX(card), quiet);
    } else {
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 16);
        gtk_box_append(GTK_BOX(left), quiet);
        gtk_box_append(GTK_BOX(row), left);
        gtk_box_append(GTK_BOX(row), gtk_separator_new(GTK_ORIENTATION_VERTICAL));
        gtk_box_append(GTK_BOX(row), right);
        gtk_box_append(GTK_BOX(card), row);
    }
    gtk_widget_set_visible(win, TRUE);
}

int main(int argc, char **argv) {
    g_autoptr(GtkApplication) app = gtk_application_new("org.plume.Calendar", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), NULL);
    return g_application_run(G_APPLICATION(app), argc, argv);
}
