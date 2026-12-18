#include "plume-network.h"
#include <NetworkManager.h>
#include <string.h>

/* Each section owns its client. Async operations hold the section until
 * completion, never a borrowed pointer to a row or password buffer. */
typedef struct {
    GtkWidget *root, *list, *power, *refresh, *status, *error;
    GtkWidget *prompt, *password, *prompt_label;
    NMClient *client;
    NMDeviceWifi *adapter;
    NMAccessPoint *pending;
    gboolean wireless, compact, busy, syncing;
    guint refresh_id;
} Network;

static void render(Network *net);
static void connect_network(Network *net, NMAccessPoint *ap, const char *password);

GtkWidget *plume_device_row(const char *icon, const char *name, const char *detail, GtkWidget *action) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_add_css_class(row, "device-row");
    gtk_box_append(GTK_BOX(row), gtk_image_new_from_icon_name(icon));
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_widget_set_hexpand(text, TRUE);
    GtkWidget *title = plume_label(name, "plume-title");
    gtk_label_set_ellipsize(GTK_LABEL(title), PANGO_ELLIPSIZE_END);
    gtk_label_set_max_width_chars(GTK_LABEL(title), 42);
    gtk_widget_set_tooltip_text(title, name);
    gtk_box_append(GTK_BOX(text), title);
    if (detail && *detail) {
        GtkWidget *hint = plume_label(detail, "plume-muted");
        gtk_label_set_max_width_chars(GTK_LABEL(hint), 45);
        gtk_label_set_ellipsize(GTK_LABEL(hint), PANGO_ELLIPSIZE_END);
        gtk_widget_set_tooltip_text(hint, detail);
        gtk_box_append(GTK_BOX(text), hint);
    }
    gtk_box_append(GTK_BOX(row), text);
    if (action) {
        if (GTK_IS_BUTTON(action)) gtk_widget_add_css_class(action, "ps-btn");
        gtk_widget_set_valign(action, GTK_ALIGN_CENTER);
        gtk_box_append(GTK_BOX(row), action);
    }
    return row;
}

static void network_free(gpointer data) {
    Network *net = data;
    if (net->refresh_id) g_source_remove(net->refresh_id);
    g_clear_object(&net->pending);
    g_clear_object(&net->adapter);
    g_clear_object(&net->client);
    g_free(net);
}

static void message(Network *net, const char *text) {
    gtk_label_set_text(GTK_LABEL(net->error), text);
    gtk_widget_set_visible(net->error, text && *text);
}

static void busy(Network *net, gboolean pending) {
    net->busy = pending;
    gtk_widget_set_sensitive(net->list, !pending);
    gtk_widget_set_sensitive(net->refresh, !pending);
    if (net->power) gtk_widget_set_sensitive(net->power, !pending);
    if (pending) message(net, NULL);
}

static gboolean flush(gpointer data) {
    Network *net = data;
    net->refresh_id = 0;
    render(net);
    return G_SOURCE_REMOVE;
}

static void changed(GObject *source, GParamSpec *param, gpointer data) {
    (void)source; (void)param;
    Network *net = g_object_get_data(G_OBJECT(data), "network");
    if (!net->refresh_id) net->refresh_id = g_timeout_add(120, flush, net);
}

static void watch(Network *net, GObject *object, const char *signal) {
    g_signal_connect_object(object, signal, G_CALLBACK(changed), net->root, 0);
}

static void finish(GtkWidget *root, GError *error) {
    Network *net = g_object_get_data(G_OBJECT(root), "network");
    if (gtk_widget_get_root(root)) {
        busy(net, FALSE);
        render(net);
        if (error) message(net, error->message);
    }
    g_clear_error(&error);
    g_object_unref(root);
}

static void toggled(GObject *source, GAsyncResult *result, gpointer data) {
    GError *error = NULL;
    nm_client_dbus_set_property_finish(NM_CLIENT(source), result, &error);
    finish(data, error);
}

static gboolean set_wireless(GtkSwitch *widget, gboolean enabled, gpointer data) {
    (void)widget;
    Network *net = data;
    if (net->syncing) return FALSE;
    if (!net->client || net->busy) return TRUE;
    busy(net, TRUE);
    nm_client_dbus_set_property(net->client, NM_DBUS_PATH, NM_DBUS_INTERFACE, "WirelessEnabled",
        g_variant_new_boolean(enabled), 5000, NULL, toggled, g_object_ref(net->root));
    return TRUE;
}

static void scanned(GObject *source, GAsyncResult *result, gpointer data) {
    GError *error = NULL;
    nm_device_wifi_request_scan_finish(NM_DEVICE_WIFI(source), result, &error);
    finish(data, error);
}

static void disconnected(GObject *source, GAsyncResult *result, gpointer data) {
    GError *error = NULL;
    nm_client_deactivate_connection_finish(NM_CLIENT(source), result, &error);
    finish(data, error);
}

static void disconnect_clicked(GtkButton *button, gpointer data) {
    Network *net = data;
    NMActiveConnection *active = g_object_get_data(G_OBJECT(button), "active");
    if (!active || net->busy) return;
    busy(net, TRUE);
    nm_client_deactivate_connection_async(net->client, active, NULL, disconnected, g_object_ref(net->root));
}

static GtkWidget *disconnect_button(Network *net, NMActiveConnection *active) {
    if (!active) return NULL;
    GtkWidget *button = gtk_button_new_with_label("Отключить");
    g_object_set_data_full(G_OBJECT(button), "active", g_object_ref(active), g_object_unref);
    g_signal_connect(button, "clicked", G_CALLBACK(disconnect_clicked), net);
    return button;
}

static void activated(GObject *source, GAsyncResult *result, gpointer data) {
    GError *error = NULL;
    NMActiveConnection *active = nm_client_activate_connection_finish(NM_CLIENT(source), result, &error);
    g_clear_object(&active);
    finish(data, error);
}

static void added(GObject *source, GAsyncResult *result, gpointer data) {
    GError *error = NULL;
    NMActiveConnection *active = nm_client_add_and_activate_connection_finish(
        NM_CLIENT(source), result, &error);
    g_clear_object(&active);
    finish(data, error);
}

static char *network_name(NMAccessPoint *ap) {
    GBytes *ssid = nm_access_point_get_ssid(ap);
    if (!ssid || !g_bytes_get_size(ssid)) return NULL;
    gsize size;
    const guint8 *bytes = g_bytes_get_data(ssid, &size);
    char *name = nm_utils_ssid_to_utf8(bytes, size);
    if (name) g_strdelimit(name, "\r\n\t", ' ');
    return name;
}

static NMConnection *profile(Network *net, NMAccessPoint *ap) {
    const GPtrArray *profiles = nm_device_get_available_connections(NM_DEVICE(net->adapter));
    for (guint i = 0; profiles && i < profiles->len; i++) {
        NMConnection *candidate = profiles->pdata[i];
        if (nm_access_point_connection_valid(ap, candidate)) return candidate;
    }
    return NULL;
}

static void close_prompt(Network *net) {
    gtk_widget_set_visible(net->prompt, FALSE);
    gtk_editable_set_text(GTK_EDITABLE(net->password), "");
    g_clear_object(&net->pending);
}

static void cancel_prompt(GtkButton *button, gpointer data) {
    (void)button;
    close_prompt(data);
}

static void submit(GtkWidget *widget, gpointer data) {
    (void)widget;
    Network *net = data;
    if (!net->pending || net->busy) return;
    const char *password = gtk_editable_get_text(GTK_EDITABLE(net->password));
    NM80211ApSecurityFlags flags = nm_access_point_get_rsn_flags(net->pending) |
        nm_access_point_get_wpa_flags(net->pending);
    if (!*password || (!(flags & NM_802_11_AP_SEC_KEY_MGMT_SAE) &&
            !nm_utils_wpa_psk_valid(password))) {
        message(net, "Проверь длину пароля Wi-Fi.");
        gtk_widget_grab_focus(net->password);
        return;
    }
    connect_network(net, net->pending, password);
    close_prompt(net);
}

static void connect_network(Network *net, NMAccessPoint *ap, const char *password) {
    if (!net->adapter || net->busy) return;
    if (!password) close_prompt(net);
    const GPtrArray *aps = nm_device_wifi_get_access_points(net->adapter);
    if (!aps || !g_ptr_array_find((GPtrArray *)aps, ap, NULL)) {
        message(net, "Сеть больше не видна. Обнови список.");
        return;
    }
    NMDevice *device = NM_DEVICE(net->adapter);
    const char *path = nm_object_get_path(NM_OBJECT(ap));
    NMConnection *saved = profile(net, ap);
    if (saved) {
        busy(net, TRUE);
        nm_client_activate_connection_async(net->client, saved, device, path, NULL, activated,
            g_object_ref(net->root));
        return;
    }

    NM80211ApSecurityFlags flags = nm_access_point_get_rsn_flags(ap) | nm_access_point_get_wpa_flags(ap);
    gboolean personal = flags & (NM_802_11_AP_SEC_KEY_MGMT_PSK | NM_802_11_AP_SEC_KEY_MGMT_SAE);
    gboolean owe = flags & (NM_802_11_AP_SEC_KEY_MGMT_OWE | NM_802_11_AP_SEC_KEY_MGMT_OWE_TM);
    if (!personal && !owe && (flags || nm_access_point_get_flags(ap) & NM_802_11_AP_FLAGS_PRIVACY)) {
        message(net, "Для этой сети нужен профиль. Настрой его в редакторе подключений.");
        return;
    }
    g_autofree char *name = network_name(ap);
    if (!name || !*name) return;
    if (personal && !password) {
        net->pending = g_object_ref(ap);
        g_autofree char *label = g_strdup_printf("Пароль для «%s»", name);
        gtk_label_set_text(GTK_LABEL(net->prompt_label), label);
        gtk_widget_set_visible(net->prompt, TRUE);
        gtk_widget_grab_focus(net->password);
        message(net, NULL);
        return;
    }
    NMConnection *connection = nm_simple_connection_new();
    NMSetting *wireless = nm_setting_wireless_new();
    g_object_set(wireless, NM_SETTING_WIRELESS_SSID, nm_access_point_get_ssid(ap), NULL);
    nm_connection_add_setting(connection, wireless);
    if (personal || owe) {
        NMSetting *security = nm_setting_wireless_security_new();
        const char *method = owe ? "owe" :
            (flags & NM_802_11_AP_SEC_KEY_MGMT_SAE) ? "sae" : "wpa-psk";
        g_object_set(security, NM_SETTING_WIRELESS_SECURITY_KEY_MGMT, method, NULL);
        if (personal) g_object_set(security, NM_SETTING_WIRELESS_SECURITY_PSK, password, NULL);
        nm_connection_add_setting(connection, security);
    }
    busy(net, TRUE);
    nm_client_add_and_activate_connection_async(net->client, connection, device, path, NULL, added,
        g_object_ref(net->root));
    g_object_unref(connection);
}

static void connect_clicked(GtkButton *button, gpointer data) {
    connect_network(data, g_object_get_data(G_OBJECT(button), "ap"), NULL);
}

static int by_signal(gconstpointer a, gconstpointer b, gpointer active) {
    NMAccessPoint *left = *(NMAccessPoint *const *)a;
    NMAccessPoint *right = *(NMAccessPoint *const *)b;
    if (left == right) return 0;
    if (left == active) return -1;
    if (right == active) return 1;
    return (int)nm_access_point_get_strength(right) - nm_access_point_get_strength(left);
}

static const char *security_label(NMAccessPoint *ap) {
    NM80211ApSecurityFlags flags = nm_access_point_get_rsn_flags(ap) | nm_access_point_get_wpa_flags(ap);
    if (flags & NM_802_11_AP_SEC_KEY_MGMT_802_1X) return "Корпоративная";
    if (flags & NM_802_11_AP_SEC_KEY_MGMT_SAE) return "WPA3";
    if (flags & NM_802_11_AP_SEC_KEY_MGMT_PSK) return nm_access_point_get_rsn_flags(ap) ? "WPA2" : "WPA";
    if (flags & (NM_802_11_AP_SEC_KEY_MGMT_OWE | NM_802_11_AP_SEC_KEY_MGMT_OWE_TM)) return "OWE";
    return nm_access_point_get_flags(ap) & NM_802_11_AP_FLAGS_PRIVACY ? "Защищённая" : "Открытая";
}

static void list_aps(Network *net, NMDeviceWifi *adapter) {
    NMDevice *device = NM_DEVICE(adapter);
    NMAccessPoint *active = nm_device_wifi_get_active_access_point(adapter);
    const GPtrArray *all = nm_device_wifi_get_access_points(adapter);
    g_autoptr(GPtrArray) ordered = g_ptr_array_new();
    for (guint i = 0; all && i < all->len; i++) g_ptr_array_add(ordered, all->pdata[i]);
    g_ptr_array_sort_with_data(ordered, by_signal, active);
    g_autoptr(GHashTable) seen = g_hash_table_new_full(g_str_hash, g_str_equal, g_free, NULL);
    for (guint i = 0; i < ordered->len; i++) {
        NMAccessPoint *ap = ordered->pdata[i];
        g_autofree char *name = network_name(ap);
        if (!name || !*name) continue;
        const char *security = security_label(ap);
        if (!g_hash_table_add(seen, g_strdup_printf("%s\n%s", name, security))) continue;
        int strength = nm_access_point_get_strength(ap);
        const char *icon = strength >= 75 ? "network-wireless-signal-excellent-symbolic" :
            strength >= 50 ? "network-wireless-signal-good-symbolic" :
            strength >= 25 ? "network-wireless-signal-ok-symbolic" : "network-wireless-signal-weak-symbolic";
        const char *state = ap == active ? "Подключено" : profile(net, ap) ? "Сохранено" : security;
        g_autofree char *detail = g_strdup_printf("%s · %d %%", state, strength);
        GtkWidget *action;
        if (ap == active) action = disconnect_button(net, nm_device_get_active_connection(device));
        else {
            action = gtk_button_new_with_label("Подключить");
            g_object_set_data_full(G_OBJECT(action), "ap", g_object_ref(ap), g_object_unref);
            g_signal_connect(action, "clicked", G_CALLBACK(connect_clicked), net);
        }
        GtkWidget *row = plume_device_row(icon, name, detail, action);
        if (ap == active) gtk_widget_add_css_class(row, "connected");
        gtk_box_append(GTK_BOX(net->list), row);
        if (net->compact && g_hash_table_size(seen) == 4) break;
    }
    if (!gtk_widget_get_first_child(net->list))
        gtk_box_append(GTK_BOX(net->list), plume_label("Сети не найдены", "plume-muted"));
}

static void render_wifi(Network *net, gboolean running) {
    NMDeviceWifi *adapter = NULL;
    const GPtrArray *devices = running ? nm_client_get_devices(net->client) : NULL;
    for (guint i = 0; devices && i < devices->len; i++) {
        if (!NM_IS_DEVICE_WIFI(devices->pdata[i])) continue;
        NMDeviceWifi *wifi = devices->pdata[i];
        if (!adapter || nm_device_wifi_get_active_access_point(wifi)) adapter = wifi;
    }
    if (net->adapter != adapter) {
        if (net->adapter) g_signal_handlers_disconnect_by_data(net->adapter, net->root);
        g_set_object(&net->adapter, adapter);
        if (adapter) {
            watch(net, G_OBJECT(adapter), "notify::" NM_DEVICE_WIFI_LAST_SCAN);
            watch(net, G_OBJECT(adapter), "notify::" NM_DEVICE_WIFI_ACTIVE_ACCESS_POINT);
            watch(net, G_OBJECT(adapter), "notify::" NM_DEVICE_WIFI_ACCESS_POINTS);
            watch(net, G_OBJECT(adapter), "notify::" NM_DEVICE_STATE);
        }
        close_prompt(net);
    }
    gboolean available = adapter && nm_client_wireless_hardware_get_enabled(net->client);
    gboolean on = available && nm_client_wireless_get_enabled(net->client);
    net->syncing = TRUE;
    gtk_switch_set_active(GTK_SWITCH(net->power), on);
    gtk_switch_set_state(GTK_SWITCH(net->power), on);
    net->syncing = FALSE;
    gtk_widget_set_sensitive(net->power, available && !net->busy);
    gtk_widget_set_sensitive(net->refresh, !net->busy && (!running || on));
    if (net->pending && !on) message(net, NULL);
    NMDeviceState state = adapter ? nm_device_get_state(NM_DEVICE(adapter)) : NM_DEVICE_STATE_UNKNOWN;
    const char *status = !running ? "NetworkManager недоступен" : !adapter ? "Адаптер не найден" :
        !available ? "Адаптер заблокирован" : !on ? "Выключено" :
        state == NM_DEVICE_STATE_ACTIVATED ? "Подключено" :
        state == NM_DEVICE_STATE_FAILED ? "Не удалось подключиться" :
        state > NM_DEVICE_STATE_DISCONNECTED && state < NM_DEVICE_STATE_ACTIVATED ? "Подключение…" :
        "Нет подключения";
    gtk_label_set_text(GTK_LABEL(net->status), status);
    if (on) list_aps(net, adapter);
    else close_prompt(net);
}

static void render_devices(Network *net, gboolean running) {
    const GPtrArray *devices = running ? nm_client_get_devices(net->client) : NULL;
    for (guint i = 0; devices && i < devices->len; i++) {
        NMDevice *device = devices->pdata[i];
        const char *iface = nm_device_get_iface(device);
        if (!iface || g_str_equal(iface, "lo")) continue;
        NMActiveConnection *active = nm_device_get_active_connection(device);
        const char *title = active ? nm_active_connection_get_id(active) : iface;
        NMIPConfig *ip = nm_device_get_ip4_config(device);
        if (!ip) ip = nm_device_get_ip6_config(device);
        GPtrArray *addresses = ip ? nm_ip_config_get_addresses(ip) : NULL;
        const char *address = addresses && addresses->len ?
            nm_ip_address_get_address(addresses->pdata[0]) : NULL;
        const char *desc = address ? address : active ? "Подключение…" : "Нет подключения";
        g_autofree char *details = active ? g_strdup_printf("%s · %s", iface, desc) : g_strdup(desc);
        const char *icon = NM_IS_DEVICE_WIFI(device) ? "network-wireless-symbolic" :
            NM_IS_DEVICE_ETHERNET(device) ? "network-wired-symbolic" : "network-workgroup-symbolic";
        GtkWidget *row = plume_device_row(icon, title, details, disconnect_button(net, active));
        gtk_box_append(GTK_BOX(net->list), row);
    }
    gtk_label_set_text(GTK_LABEL(net->status), !running ? "NetworkManager недоступен" :
        gtk_widget_get_first_child(net->list) ? "Сетевые интерфейсы" : "Устройства не найдены");
}

static void render(Network *net) {
    GtkWidget *child;
    while ((child = gtk_widget_get_first_child(net->list))) gtk_box_remove(GTK_BOX(net->list), child);
    gboolean running = net->client && nm_client_get_nm_running(net->client);
    if (net->wireless) render_wifi(net, running);
    else render_devices(net, running);
}

static void client_ready(GObject *source, GAsyncResult *result, gpointer data) {
    (void)source;
    GtkWidget *root = data;
    Network *net = g_object_get_data(G_OBJECT(root), "network");
    net->client = nm_client_new_finish(result, NULL);
    if (net->client) {
        watch(net, G_OBJECT(net->client), "notify::" NM_CLIENT_NM_RUNNING);
        watch(net, G_OBJECT(net->client), "notify::" NM_CLIENT_DEVICES);
        watch(net, G_OBJECT(net->client), "notify::" NM_CLIENT_STATE);
        watch(net, G_OBJECT(net->client), "notify::" NM_CLIENT_ACTIVE_CONNECTIONS);
        watch(net, G_OBJECT(net->client), "notify::" NM_CLIENT_WIRELESS_ENABLED);
        watch(net, G_OBJECT(net->client), "notify::" NM_CLIENT_WIRELESS_HARDWARE_ENABLED);
    }
    finish(root, NULL);
}

static void refresh(GtkButton *button, gpointer data) {
    (void)button;
    Network *net = data;
    if (net->busy) return;
    if (!net->client) {
        busy(net, TRUE);
        nm_client_new_async(NULL, client_ready, g_object_ref(net->root));
    } else if (net->adapter && nm_client_wireless_get_enabled(net->client)) {
        busy(net, TRUE);
        nm_device_wifi_request_scan_async(net->adapter, NULL, scanned, g_object_ref(net->root));
    } else render(net);
}

static GtkWidget *password_prompt(Network *net) {
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    net->prompt_label = plume_label(NULL, "plume-title");
    gtk_label_set_ellipsize(GTK_LABEL(net->prompt_label), PANGO_ELLIPSIZE_MIDDLE);
    net->password = gtk_password_entry_new();
    gtk_password_entry_set_show_peek_icon(GTK_PASSWORD_ENTRY(net->password), TRUE);
    g_object_set(net->password, "placeholder-text", "Пароль Wi-Fi", NULL);
    gtk_widget_add_css_class(net->password, "ps-entry");
    g_signal_connect(net->password, "activate", G_CALLBACK(submit), net);
    GtkWidget *controls = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_halign(controls, GTK_ALIGN_END);
    GtkWidget *cancel = gtk_button_new_with_label("Отмена");
    gtk_widget_add_css_class(cancel, "ps-btn");
    g_signal_connect(cancel, "clicked", G_CALLBACK(cancel_prompt), net);
    GtkWidget *ok = gtk_button_new_with_label("Подключить");
    gtk_widget_add_css_class(ok, net->compact ? "primary" : "ps-btn-primary");
    g_signal_connect(ok, "clicked", G_CALLBACK(submit), net);
    gtk_box_append(GTK_BOX(controls), cancel);
    gtk_box_append(GTK_BOX(controls), ok);
    gtk_box_append(GTK_BOX(box), net->prompt_label);
    gtk_box_append(GTK_BOX(box), net->password);
    gtk_box_append(GTK_BOX(box), controls);
    gtk_widget_set_visible(box, FALSE);
    return box;
}

GtkWidget *plume_network_new(gboolean wireless, gboolean compact) {
    Network *net = g_new0(Network, 1);
    net->root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    net->wireless = wireless;
    net->compact = compact;
    g_object_set_data_full(G_OBJECT(net->root), "network", net, network_free);
    gtk_widget_add_css_class(net->root, compact ? "net-section" : "ps-card");

    GtkWidget *line = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_set_hexpand(text, TRUE);
    gtk_box_append(GTK_BOX(text), plume_label(wireless ? (compact ? "Wi-Fi" : "Беспроводная сеть") :
        "Подключения", "plume-title"));
    net->status = plume_label("Проверка…", "plume-muted");
    gtk_label_set_wrap(GTK_LABEL(net->status), TRUE);
    gtk_box_append(GTK_BOX(text), net->status);
    gtk_box_append(GTK_BOX(line), text);
    net->refresh = plume_icon_button("view-refresh-symbolic", "Обновить список");
    g_signal_connect(net->refresh, "clicked", G_CALLBACK(refresh), net);
    gtk_box_append(GTK_BOX(line), net->refresh);
    gtk_box_append(GTK_BOX(net->root), line);
    if (wireless) {
        net->power = gtk_switch_new();
        gtk_widget_set_valign(net->power, GTK_ALIGN_CENTER);
        gtk_accessible_update_property(GTK_ACCESSIBLE(net->power),
            GTK_ACCESSIBLE_PROPERTY_LABEL, "Wi-Fi", -1);
        g_signal_connect(net->power, "state-set", G_CALLBACK(set_wireless), net);
        gtk_box_append(GTK_BOX(line), net->power);
        net->prompt = password_prompt(net);
        gtk_box_append(GTK_BOX(net->root), net->prompt);
    }
    net->error = plume_label(NULL, "error");
    gtk_widget_set_visible(net->error, FALSE);
    gtk_label_set_wrap(GTK_LABEL(net->error), TRUE);
    gtk_label_set_max_width_chars(GTK_LABEL(net->error), compact ? 32 : 60);
    gtk_label_set_wrap_mode(GTK_LABEL(net->error), PANGO_WRAP_WORD_CHAR);
    gtk_box_append(GTK_BOX(net->root), net->error);
    net->list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_box_append(GTK_BOX(net->root), net->list);
    refresh(NULL, net);
    return net->root;
}
