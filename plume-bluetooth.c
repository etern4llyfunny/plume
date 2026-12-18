#include "plume-network.h"

#define ADAPTER "org.bluez.Adapter1"
#define DEVICE "org.bluez.Device1"

typedef struct {
    GtkWidget *root, *power, *status, *list, *scan, *error;
    GDBusObjectManager *manager;
    GDBusProxy *adapter;
    guint redraw_id, scan_timeout;
    gboolean busy, syncing, compact, starting_scan;
} Bluetooth;

static void render(Bluetooth *bt);

static gboolean flag(GDBusProxy *proxy, const char *name) {
    if (!proxy) return FALSE;
    g_autoptr(GVariant) value = g_dbus_proxy_get_cached_property(proxy, name);
    return value && g_variant_is_of_type(value, G_VARIANT_TYPE_BOOLEAN) &&
        g_variant_get_boolean(value);
}

static char *text_property(GDBusProxy *proxy, const char *name) {
    g_autoptr(GVariant) value = g_dbus_proxy_get_cached_property(proxy, name);
    return value && g_variant_is_of_type(value, G_VARIANT_TYPE_STRING) ?
        g_variant_dup_string(value, NULL) : NULL;
}

static gboolean stop_discovery(gpointer data) {
    Bluetooth *bt = data;
    bt->scan_timeout = 0;
    if (bt->adapter)
        g_dbus_proxy_call(bt->adapter, "StopDiscovery", NULL,
            G_DBUS_CALL_FLAGS_NONE, 3000, NULL, NULL, NULL);
    return G_SOURCE_REMOVE;
}

static void stop_scan(Bluetooth *bt) {
    if (!bt->scan_timeout) return;
    g_source_remove(bt->scan_timeout);
    stop_discovery(bt);
}

static void free_bluetooth(gpointer data) {
    Bluetooth *bt = data;
    if (bt->redraw_id) g_source_remove(bt->redraw_id);
    stop_scan(bt);
    g_clear_object(&bt->adapter);
    g_clear_object(&bt->manager);
    g_free(bt);
}

static gboolean redraw(gpointer data) {
    Bluetooth *bt = data;
    bt->redraw_id = 0;
    render(bt);
    return G_SOURCE_REMOVE;
}

static void queue_redraw(GtkWidget *root) {
    Bluetooth *bt = g_object_get_data(G_OBJECT(root), "bluetooth");
    if (!bt->redraw_id) bt->redraw_id = g_timeout_add(180, redraw, bt);
}

static void done(GObject *source, GAsyncResult *result, gpointer data) {
    GtkWidget *root = data;
    Bluetooth *bt = g_object_get_data(G_OBJECT(root), "bluetooth");
    g_autoptr(GError) error = NULL;
    g_autoptr(GVariant) reply = g_dbus_proxy_call_finish(G_DBUS_PROXY(source), result, &error);
    bt->busy = FALSE;
    if (bt->starting_scan && reply) {
        if (bt->adapter == G_DBUS_PROXY(source) && gtk_widget_get_mapped(root))
            bt->scan_timeout = g_timeout_add_seconds(12, stop_discovery, bt);
        else
            g_dbus_proxy_call(G_DBUS_PROXY(source), "StopDiscovery", NULL,
                G_DBUS_CALL_FLAGS_NONE, 3000, NULL, NULL, NULL);
    }
    bt->starting_scan = FALSE;
    if (error) {
        g_dbus_error_strip_remote_error(error);
        gtk_label_set_text(GTK_LABEL(bt->error), error->message);
        gtk_widget_set_visible(bt->error, TRUE);
    }
    render(bt);
    g_object_unref(root);
}

static void request(Bluetooth *bt, GDBusProxy *proxy, const char *method, GVariant *args) {
    bt->busy = TRUE;
    gtk_widget_set_visible(bt->error, FALSE);
    gtk_widget_set_sensitive(bt->list, FALSE);
    gtk_widget_set_sensitive(bt->power, FALSE);
    gtk_widget_set_sensitive(bt->scan, FALSE);
    gtk_label_set_text(GTK_LABEL(bt->status), "Подожди…");
    g_dbus_proxy_call(proxy, method, args, G_DBUS_CALL_FLAGS_NONE,
        g_str_equal(method, "Pair") ? 60000 : 15000, NULL, done, g_object_ref(bt->root));
}

static gboolean set_power(GtkSwitch *widget, gboolean enabled, gpointer data) {
    (void)widget;
    Bluetooth *bt = data;
    if (bt->syncing) return FALSE;
    if (bt->busy || !bt->adapter) return TRUE;
    if (!enabled) stop_scan(bt);
    request(bt, bt->adapter, "org.freedesktop.DBus.Properties.Set",
        g_variant_new("(ssv)", ADAPTER, "Powered", g_variant_new_boolean(enabled)));
    return TRUE;
}

static void scan(GtkButton *button, gpointer data) {
    (void)button;
    Bluetooth *bt = data;
    if (bt->busy || !bt->adapter || bt->scan_timeout) return;
    bt->starting_scan = TRUE;
    request(bt, bt->adapter, "StartDiscovery", NULL);
}

static void activate_device(GtkButton *button, gpointer data) {
    Bluetooth *bt = data;
    GDBusProxy *proxy = g_object_get_data(G_OBJECT(button), "device");
    if (!bt->busy)
        request(bt, proxy, flag(proxy, "Connected") ? "Disconnect" :
            flag(proxy, "Paired") ? "Connect" : "Pair", NULL);
}

static void add_device(Bluetooth *bt, GDBusProxy *device) {
    gboolean connected = flag(device, "Connected");
    gboolean paired = flag(device, "Paired");
    g_autofree char *alias = text_property(device, "Alias");
    if (!alias || !*alias || (!paired && !connected && bt->compact)) return;
    g_autofree char *icon = text_property(device, "Icon");
    g_autofree char *symbolic = icon ? g_strconcat(icon, "-symbolic", NULL) : NULL;
    GtkIconTheme *theme = gtk_icon_theme_get_for_display(gtk_widget_get_display(bt->root));
    const char *name = symbolic && gtk_icon_theme_has_icon(theme, symbolic) ?
        symbolic : "bluetooth-symbolic";
    GtkWidget *button = gtk_button_new_with_label(connected ? "Отключить" :
        paired ? "Подключить" : "Создать пару");
    g_object_set_data_full(G_OBJECT(button), "device", g_object_ref(device), g_object_unref);
    g_signal_connect(button, "clicked", G_CALLBACK(activate_device), bt);
    GtkWidget *row = plume_device_row(name, alias, connected ? "Подключено" :
        paired ? "Сопряжено" : "Доступно", button);
    if (connected) gtk_widget_add_css_class(row, "connected");
    if (connected) gtk_box_prepend(GTK_BOX(bt->list), row);
    else gtk_box_append(GTK_BOX(bt->list), row);
}

static void render(Bluetooth *bt) {
    GtkWidget *row;
    while ((row = gtk_widget_get_first_child(bt->list))) gtk_box_remove(GTK_BOX(bt->list), row);
    GList *objects = bt->manager ? g_dbus_object_manager_get_objects(bt->manager) : NULL;
    g_autoptr(GDBusProxy) adapter = NULL;
    for (GList *node = objects; node; node = node->next) {
        g_autoptr(GDBusInterface) iface = g_dbus_object_get_interface(node->data, ADAPTER);
        if (!iface) continue;
        g_set_object(&adapter, G_DBUS_PROXY(iface));
        if (flag(adapter, "Powered")) break;
    }
    if (bt->adapter != adapter) {
        stop_scan(bt);
        g_set_object(&bt->adapter, adapter);
    }
    gboolean on = flag(adapter, "Powered");
    gboolean scanning = flag(adapter, "Discovering");
    bt->syncing = TRUE;
    gtk_switch_set_active(GTK_SWITCH(bt->power), on);
    gtk_switch_set_state(GTK_SWITCH(bt->power), on);
    bt->syncing = FALSE;
    gtk_widget_set_sensitive(bt->power, !bt->busy && adapter);
    gtk_widget_set_sensitive(bt->scan, !bt->busy && on && !scanning && !bt->scan_timeout);
    gtk_widget_set_sensitive(bt->list, !bt->busy && on);
    gtk_label_set_text(GTK_LABEL(bt->status), !adapter ? "Адаптер не найден" :
        !on ? "Выключено" : scanning ? "Поиск устройств…" : "Включено");
    if (on) {
        g_autofree char *prefix = g_strconcat(g_dbus_proxy_get_object_path(adapter), "/", NULL);
        for (GList *node = objects; node; node = node->next) {
            if (!g_str_has_prefix(g_dbus_object_get_object_path(node->data), prefix)) continue;
            g_autoptr(GDBusInterface) iface = g_dbus_object_get_interface(node->data, DEVICE);
            if (iface) add_device(bt, G_DBUS_PROXY(iface));
        }
        if (!gtk_widget_get_first_child(bt->list))
            gtk_box_append(GTK_BOX(bt->list), plume_label(bt->compact ?
                "Нет сопряжённых устройств" : "Устройства не найдены", "plume-muted"));
    }
    g_list_free_full(objects, g_object_unref);
}

static void properties_changed(GDBusObjectManagerClient *manager, GDBusObjectProxy *object,
    GDBusProxy *proxy, GVariant *changes, const char *const *invalid, gpointer data) {
    (void)manager; (void)object;
    const char *name = g_dbus_proxy_get_interface_name(proxy);
    if (!g_str_equal(name, DEVICE) && !g_str_equal(name, ADAPTER)) return;
    /* Ignore frequent changes in signal strength during discovery. */
    const char *properties[] = { "Alias", "Icon", "Connected", "Paired", "Powered", "Discovering" };
    for (guint i = 0; i < G_N_ELEMENTS(properties); i++) {
        g_autoptr(GVariant) value = g_variant_lookup_value(changes, properties[i], NULL);
        if (value || (invalid && g_strv_contains(invalid, properties[i]))) {
            queue_redraw(data);
            return;
        }
    }
}

static void ready(GObject *source, GAsyncResult *result, gpointer data) {
    (void)source;
    GtkWidget *root = data;
    Bluetooth *bt = g_object_get_data(G_OBJECT(root), "bluetooth");
    bt->manager = g_dbus_object_manager_client_new_for_bus_finish(result, NULL);
    if (bt->manager) {
        const char *signals[] = { "object-added", "object-removed", "interface-added", "interface-removed" };
        g_signal_connect_object(bt->manager, "interface-proxy-properties-changed",
            G_CALLBACK(properties_changed), root, 0);
        for (guint i = 0; i < G_N_ELEMENTS(signals); i++)
            g_signal_connect_object(bt->manager, signals[i], G_CALLBACK(queue_redraw),
                root, G_CONNECT_SWAPPED);
    }
    render(bt);
    g_object_unref(root);
}

GtkWidget *plume_bluetooth_new(gboolean compact) {
    Bluetooth *bt = g_new0(Bluetooth, 1);
    bt->compact = compact;
    bt->root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    g_object_set_data_full(G_OBJECT(bt->root), "bluetooth", bt, free_bluetooth);
    g_signal_connect_swapped(bt->root, "unmap", G_CALLBACK(stop_scan), bt);
    gtk_widget_add_css_class(bt->root, compact ? "net-section" : "ps-card");
    GtkWidget *line = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_set_hexpand(text, TRUE);
    gtk_box_append(GTK_BOX(text), plume_label(compact ? "Bluetooth" : "Устройства", "plume-title"));
    bt->status = plume_label("Проверка…", "plume-muted");
    gtk_box_append(GTK_BOX(text), bt->status);
    gtk_box_append(GTK_BOX(line), text);
    bt->scan = plume_icon_button("view-refresh-symbolic", "Найти устройства");
    gtk_widget_set_sensitive(bt->scan, FALSE);
    gtk_widget_set_visible(bt->scan, !compact);
    gtk_box_append(GTK_BOX(line), bt->scan);
    g_signal_connect(bt->scan, "clicked", G_CALLBACK(scan), bt);
    bt->power = gtk_switch_new();
    gtk_widget_set_sensitive(bt->power, FALSE);
    gtk_widget_set_valign(bt->power, GTK_ALIGN_CENTER);
    gtk_accessible_update_property(GTK_ACCESSIBLE(bt->power),
        GTK_ACCESSIBLE_PROPERTY_LABEL, "Bluetooth", -1);
    g_signal_connect(bt->power, "state-set", G_CALLBACK(set_power), bt);
    gtk_box_append(GTK_BOX(line), bt->power);
    gtk_box_append(GTK_BOX(bt->root), line);
    bt->error = plume_label(NULL, "error");
    gtk_label_set_wrap(GTK_LABEL(bt->error), TRUE);
    gtk_label_set_wrap_mode(GTK_LABEL(bt->error), PANGO_WRAP_WORD_CHAR);
    gtk_label_set_max_width_chars(GTK_LABEL(bt->error), compact ? 32 : 60);
    gtk_widget_set_visible(bt->error, FALSE);
    gtk_box_append(GTK_BOX(bt->root), bt->error);
    bt->list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_box_append(GTK_BOX(bt->root), bt->list);
    g_dbus_object_manager_client_new_for_bus(G_BUS_TYPE_SYSTEM,
        G_DBUS_OBJECT_MANAGER_CLIENT_FLAGS_DO_NOT_AUTO_START, "org.bluez", "/",
        NULL, NULL, NULL, NULL, ready, g_object_ref(bt->root));
    return bt->root;
}
