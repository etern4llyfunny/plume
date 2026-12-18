#include "plume-notifications.h"
#include "plume-ui.h"

#define SERVICE "org.freedesktop.Notifications"
#define OBJECT "/fr/emersion/Mako"
#define INTERFACE "fr.emersion.Mako"

typedef struct {
    GtkWidget *view, *list, *empty, *restore, *dismiss;
    GDBusConnection *bus;
    GVariant *active;
    guint subscription;
    gboolean loading, again;
} Notifications;

static void refresh(Notifications *center);

static void quiet_loaded(const char *output, gpointer data) {
    GtkWidget *toggle = data;
    GtkWidget *label = g_object_get_data(G_OBJECT(toggle), "status");
    gboolean quiet = output && strstr(output, "do-not-disturb");
    gtk_widget_set_sensitive(toggle, FALSE);
    gtk_switch_set_active(GTK_SWITCH(toggle), quiet);
    gtk_widget_set_sensitive(toggle, output != NULL);
    gtk_label_set_text(GTK_LABEL(label), !output ? "Служба недоступна" :
        quiet ? "Баннеры скрыты" : "Баннеры включены");
}

static void read_quiet(GtkWidget *toggle) {
    plume_query(toggle, (const char *[]){"makoctl", "mode", NULL}, quiet_loaded, toggle);
}

static void quiet_changed(const char *output, gpointer data) {
    (void)output;
    read_quiet(data);
}

static void toggle_quiet(GObject *object, GParamSpec *spec, gpointer data) {
    (void)spec; (void)data;
    GtkWidget *toggle = GTK_WIDGET(object);
    if (!gtk_widget_get_sensitive(toggle)) return;
    gboolean state = gtk_switch_get_active(GTK_SWITCH(toggle));
    gtk_widget_set_sensitive(toggle, FALSE);
    plume_query(toggle, (const char *[]){"makoctl", "mode", state ? "-a" : "-r",
        "do-not-disturb", NULL}, quiet_changed, toggle);
}

static void focus_changed(GObject *window, GParamSpec *spec, gpointer data) {
    (void)spec;
    if (gtk_window_is_active(GTK_WINDOW(window)) && gtk_widget_get_mapped(GTK_WIDGET(data)))
        read_quiet(data);
}

static void quiet_mapped(GtkWidget *toggle, gpointer data) {
    (void)data;
    if (!g_object_get_data(G_OBJECT(toggle), "connected")) {
        g_signal_connect_object(gtk_widget_get_root(toggle), "notify::is-active",
            G_CALLBACK(focus_changed), toggle, 0);
        g_object_set_data(G_OBJECT(toggle), "connected", GINT_TO_POINTER(1));
    }
    read_quiet(toggle);
}

GtkWidget *plume_quiet_switch(GtkWidget *label) {
    GtkWidget *toggle = gtk_switch_new();
    gtk_widget_set_valign(toggle, GTK_ALIGN_CENTER);
    gtk_widget_set_sensitive(toggle, FALSE);
    gtk_accessible_update_property(GTK_ACCESSIBLE(toggle), GTK_ACCESSIBLE_PROPERTY_LABEL,
        "Не беспокоить", -1);
    g_object_set_data(G_OBJECT(toggle), "status", label);
    g_signal_connect(toggle, "notify::active", G_CALLBACK(toggle_quiet), NULL);
    g_signal_connect(toggle, "map", G_CALLBACK(quiet_mapped), NULL);
    return toggle;
}

static void action_done(const char *result, gpointer data) {
    (void)result;
    refresh(data);
}

static void run_action(GtkButton *button, gpointer data) {
    Notifications *center = data;
    const char *action = g_object_get_data(G_OBJECT(button), "action");
    guint id = GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(button), "id"));
    g_autofree char *number = g_strdup_printf("%u", id);
    const char *args[] = { "makoctl", action, id ? "-n" :
        g_str_equal(action, "dismiss") ? "-a" : NULL, id ? number : NULL, NULL };
    plume_query(center->view, args, action_done, center);
    if (g_str_equal(action, "invoke"))
        gtk_window_close(GTK_WINDOW(gtk_widget_get_root(center->view)));
}

static GtkWidget *action_button(Notifications *center, const char *icon, const char *title,
    const char *action, guint id) {
    GtkWidget *button = plume_icon_button(icon, title);
    g_object_set_data(G_OBJECT(button), "id", GUINT_TO_POINTER(id));
    g_object_set_data(G_OBJECT(button), "action", (gpointer)action);
    g_signal_connect(button, "clicked", G_CALLBACK(run_action), center);
    return button;
}

/* Notification markup comes from the sender. Only display its plain text. */
static GtkWidget *message_label(const char *value, const char *style, int lines) {
    g_autofree char *text = NULL;
    if (strlen(value) < 65536)
        pango_parse_markup(value, -1, 0, NULL, &text, NULL, NULL);
    GtkWidget *label = plume_label(text ? text : value, style);
    gtk_label_set_wrap(GTK_LABEL(label), lines > 1);
    gtk_label_set_wrap_mode(GTK_LABEL(label), PANGO_WRAP_WORD_CHAR);
    gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_END);
    gtk_label_set_lines(GTK_LABEL(label), lines);
    gtk_label_set_max_width_chars(GTK_LABEL(label), 32);
    gtk_widget_set_hexpand(label, TRUE);
    return label;
}

static void append_message(Notifications *center, GVariant *item, gboolean active) {
    const char *app = "", *summary = "", *body = "";
    guint id = 0;
    g_variant_lookup(item, "app-name", "&s", &app);
    g_variant_lookup(item, "summary", "&s", &summary);
    g_variant_lookup(item, "body", "&s", &body);
    g_variant_lookup(item, "id", "u", &id);
    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_add_css_class(card, "notice");
    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    GtkWidget *name = message_label(*app ? app : "Уведомление", "plume-muted", 1);
    gtk_box_append(GTK_BOX(head), name);
    if (active && id) {
        g_autoptr(GVariant) actions = g_variant_lookup_value(item, "actions", G_VARIANT_TYPE("a{ss}"));
        const char *title = NULL;
        if (actions && g_variant_lookup(actions, "default", "&s", &title))
            gtk_box_append(GTK_BOX(head), action_button(center, "go-next-symbolic",
                *title ? title : "Открыть", "invoke", id));
        gtk_box_append(GTK_BOX(head), action_button(center, "window-close-symbolic",
            "Закрыть уведомление", "dismiss", id));
    }
    gtk_box_append(GTK_BOX(card), head);
    if (*summary) gtk_box_append(GTK_BOX(card), message_label(summary, "plume-title", 2));
    if (*body) gtk_box_append(GTK_BOX(card), message_label(body, "notice-body", 4));
    gtk_box_append(GTK_BOX(center->list), card);
}

static guint append_group(Notifications *center, GVariant *reply, gboolean active) {
    if (!reply || !g_variant_is_of_type(reply, G_VARIANT_TYPE("(aa{sv})"))) return 0;
    g_autoptr(GVariant) items = g_variant_get_child_value(reply, 0);
    guint count = MIN(g_variant_n_children(items), 40);
    if (count && !active)
        gtk_box_append(GTK_BOX(center->list), plume_label("Недавние", "section-label"));
    for (guint i = 0; i < count; i++) {
        g_autoptr(GVariant) item = g_variant_get_child_value(items, i);
        append_message(center, item, active);
    }
    return count;
}

static void history_loaded(GObject *object, GAsyncResult *result, gpointer data) {
    g_autoptr(GtkWidget) view = data;
    g_autoptr(GVariant) reply = g_dbus_connection_call_finish(G_DBUS_CONNECTION(object), result, NULL);
    Notifications *center = g_object_get_data(G_OBJECT(view), "center");
    if (!gtk_widget_get_root(view)) return;
    center->loading = FALSE;
    GtkWidget *child;
    while ((child = gtk_widget_get_first_child(center->list)))
        gtk_box_remove(GTK_BOX(center->list), child);
    guint active = append_group(center, center->active, TRUE);
    guint history = append_group(center, reply, FALSE);
    gtk_widget_set_sensitive(center->dismiss, active > 0);
    gtk_widget_set_sensitive(center->restore, history > 0);
    gtk_widget_set_visible(center->empty, !active && !history);
    gtk_label_set_text(GTK_LABEL(center->empty), center->active || reply ?
        "Пока нет уведомлений" : "Служба уведомлений недоступна");
    g_clear_pointer(&center->active, g_variant_unref);
    if (center->again) refresh(center);
}

static void active_loaded(GObject *object, GAsyncResult *result, gpointer data) {
    GtkWidget *view = data;
    Notifications *center = g_object_get_data(G_OBJECT(view), "center");
    center->active = g_dbus_connection_call_finish(G_DBUS_CONNECTION(object), result, NULL);
    g_dbus_connection_call(center->bus, SERVICE, OBJECT, INTERFACE, "ListHistory", NULL,
        G_VARIANT_TYPE("(aa{sv})"), G_DBUS_CALL_FLAGS_NO_AUTO_START, 2000, NULL, history_loaded, view);
}

static void refresh(Notifications *center) {
    if (center->loading) {
        center->again = TRUE;
        return;
    }
    center->loading = TRUE;
    center->again = FALSE;
    g_dbus_connection_call(center->bus, SERVICE, OBJECT, INTERFACE, "ListNotifications", NULL,
        G_VARIANT_TYPE("(aa{sv})"), G_DBUS_CALL_FLAGS_NO_AUTO_START, 2000, NULL,
        active_loaded, g_object_ref(center->view));
}

static void changed(GDBusConnection *bus, const char *sender, const char *path,
    const char *interface, const char *signal, GVariant *params, gpointer data) {
    (void)bus; (void)sender; (void)path; (void)interface; (void)signal; (void)params;
    Notifications *center = data;
    if (gtk_widget_get_mapped(center->view)) refresh(center);
}

static void free_center(gpointer data) {
    Notifications *center = data;
    if (center->subscription)
        g_dbus_connection_signal_unsubscribe(center->bus, center->subscription);
    g_clear_pointer(&center->active, g_variant_unref);
    g_clear_object(&center->bus);
    g_free(center);
}

static void show_center(GtkWidget *view, gpointer data) {
    (void)view;
    Notifications *center = data;
    if (center->bus) refresh(center);
}

GtkWidget *plume_notification_list(void) {
    Notifications *center = g_new0(Notifications, 1);
    center->view = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    g_object_set_data_full(G_OBJECT(center->view), "center", center, free_center);
    gtk_widget_set_size_request(center->view, 304, -1);
    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    GtkWidget *title = plume_label("Уведомления", "plume-heading");
    gtk_widget_set_hexpand(title, TRUE);
    gtk_box_append(GTK_BOX(head), title);
    center->restore = action_button(center, "edit-undo-symbolic", "Вернуть последнее", "restore", 0);
    center->dismiss = action_button(center, "edit-clear-all-symbolic", "Закрыть все", "dismiss", 0);
    gtk_widget_set_sensitive(center->restore, FALSE);
    gtk_widget_set_sensitive(center->dismiss, FALSE);
    gtk_box_append(GTK_BOX(head), center->restore);
    gtk_box_append(GTK_BOX(head), center->dismiss);
    gtk_box_append(GTK_BOX(center->view), head);

    GtkWidget *overlay = gtk_overlay_new();
    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_min_content_height(GTK_SCROLLED_WINDOW(scroll), 150);
    gtk_widget_set_vexpand(scroll, TRUE);
    center->list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), center->list);
    gtk_overlay_set_child(GTK_OVERLAY(overlay), scroll);
    center->empty = gtk_label_new("Служба уведомлений недоступна");
    gtk_widget_add_css_class(center->empty, "plume-muted");
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), center->empty);
    gtk_box_append(GTK_BOX(center->view), overlay);

    GDBusConnection *bus = g_application_get_dbus_connection(g_application_get_default());
    if (bus) {
        center->bus = g_object_ref(bus);
        center->subscription = g_dbus_connection_signal_subscribe(bus, SERVICE,
            "org.freedesktop.DBus.Properties", "PropertiesChanged", OBJECT, INTERFACE,
            G_DBUS_SIGNAL_FLAGS_NONE, changed, center, NULL);
    }
    g_signal_connect(center->view, "map", G_CALLBACK(show_center), center);
    return center->view;
}
