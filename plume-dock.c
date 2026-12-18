#define _GNU_SOURCE
#include "plume-ui.h"
#include <gio/gdesktopappinfo.h>
#include <gdk/wayland/gdkwayland.h>
#include <gtk4-layer-shell.h>
#include <wayland-client.h>
#include "wlr-foreign-toplevel-unstable-v1-client-protocol.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct DockState DockState;

typedef struct {
    DockState *dock;
    struct zwlr_foreign_toplevel_handle_v1 *handle;
    struct zwlr_foreign_toplevel_handle_v1 *parent;
    char *title;
    char *app_id;
    gboolean active;
    gboolean minimized;
    gboolean highlighted;
    gboolean icon_changed;
    GtkWidget *btn;
} ToplevelItem;

struct DockState {
    GtkWidget *win;
    GtkWidget *bar;
    GtkWidget *box;
    GtkCssProvider *css_provider;
    GAppLaunchContext *launch_context;
    GtkWidget *scroll;
    GtkWidget *popover;
    gboolean vertical;
    struct wl_display *wl_dpy;
    struct wl_registry *registry;
    struct zwlr_foreign_toplevel_manager_v1 *manager;
    GPtrArray *items;
    GPtrArray *pinned;
    GtkLayerShellEdge edge;
};

static void rebuild_dock_ui(DockState *d);

static void apply_dock_position(DockState *d) {
    if (!d->win || !gtk_layer_is_supported()) return;
    PlumeEdge pos = plume_panel_edge();
    GtkLayerShellEdge edge = GTK_LAYER_SHELL_EDGE_BOTTOM;
    if (pos == PLUME_BOTTOM) edge = GTK_LAYER_SHELL_EDGE_TOP;
    else if (pos == PLUME_LEFT) edge = GTK_LAYER_SHELL_EDGE_RIGHT;
    else if (pos == PLUME_RIGHT) edge = GTK_LAYER_SHELL_EDGE_LEFT;
    for (int i = 0; i < 4; i++) {
        gtk_layer_set_anchor(GTK_WINDOW(d->win), (GtkLayerShellEdge)i, (GtkLayerShellEdge)i == edge);
        gtk_layer_set_margin(GTK_WINDOW(d->win), (GtkLayerShellEdge)i, (GtkLayerShellEdge)i == edge ? 12 : 0);
    }
    d->edge = edge;
    d->vertical = pos == PLUME_LEFT || pos == PLUME_RIGHT;
    GtkOrientation orientation = d->vertical ? GTK_ORIENTATION_VERTICAL : GTK_ORIENTATION_HORIZONTAL;
    gtk_orientable_set_orientation(GTK_ORIENTABLE(d->bar), orientation);
    gtk_orientable_set_orientation(GTK_ORIENTABLE(d->box), orientation);

    GtkScrolledWindow *scroll = GTK_SCROLLED_WINDOW(d->scroll);
    gtk_scrolled_window_set_policy(scroll,
        d->vertical ? GTK_POLICY_NEVER : GTK_POLICY_AUTOMATIC,
        d->vertical ? GTK_POLICY_AUTOMATIC : GTK_POLICY_NEVER);
    gtk_scrolled_window_set_propagate_natural_width(scroll, !d->vertical);
    gtk_scrolled_window_set_propagate_natural_height(scroll, d->vertical);
    GListModel *monitors = gdk_display_get_monitors(gdk_display_get_default());
    g_autoptr(GdkMonitor) monitor = g_list_model_get_item(monitors, 0);
    GdkRectangle area = { 0, 0, 1024, 720 };
    if (monitor) gdk_monitor_get_geometry(monitor, &area);
    gtk_scrolled_window_set_max_content_width(scroll, d->vertical ? -1 : MAX(96, area.width - 80));
    gtk_scrolled_window_set_max_content_height(scroll, d->vertical ? MAX(96, area.height - 80) : -1);
}

static void free_item(gpointer data) {
    ToplevelItem *it = data;
    if (it->handle) zwlr_foreign_toplevel_handle_v1_destroy(it->handle);
    g_free(it->title);
    g_free(it->app_id);
    g_free(it);
}

static void launch_desktop_id(DockState *dock, const char *desktop_id);

static void on_item_clicked(GtkButton *btn, gpointer user_data) {
    ToplevelItem *it = g_object_get_data(G_OBJECT(btn), "item");
    if (!it) {
        launch_desktop_id(user_data, g_object_get_data(G_OBJECT(btn), "desktop-id"));
        return;
    }
    if (!it->handle || !it->dock->wl_dpy) return;

    struct wl_seat *seat = NULL;
    GdkDisplay *gdpy = gdk_display_get_default();
    if (GDK_IS_WAYLAND_DISPLAY(gdpy)) {
        GdkSeat *gseat = gdk_display_get_default_seat(gdpy);
        if (GDK_IS_WAYLAND_SEAT(gseat)) {
            seat = gdk_wayland_seat_get_wl_seat(gseat);
        }
    }

    if (it->minimized) {
        zwlr_foreign_toplevel_handle_v1_unset_minimized(it->handle);
        if (seat) zwlr_foreign_toplevel_handle_v1_activate(it->handle, seat);
    } else if (it->active) {
        zwlr_foreign_toplevel_handle_v1_set_minimized(it->handle);
    } else {
        if (seat) zwlr_foreign_toplevel_handle_v1_activate(it->handle, seat);
    }
    wl_display_flush(it->dock->wl_dpy);
}

static const char *plume_desktop_id(const char *app_id) {
    if (g_strcmp0(app_id, "org.plume.Files") == 0) return "plume-files.desktop";
    if (g_strcmp0(app_id, "org.plume.Terminal") == 0) return "plume-terminal.desktop";
    if (g_strcmp0(app_id, "org.ouvert.plume.settings") == 0) return "plume-settings.desktop";
    if (g_strcmp0(app_id, "org.ouvert.plume.image") == 0) return "plume-image.desktop";
    if (g_strcmp0(app_id, "org.ouvert.plume.text") == 0) return "plume-text.desktop";
    if (g_strcmp0(app_id, "org.ouvert.plume.monitor") == 0) return "plume-monitor.desktop";
    return NULL;
}

static const char *plume_icon_name(const char *app_id) {
    if (g_strcmp0(app_id, "org.plume.Calendar") == 0) return "x-office-calendar";
    if (g_strcmp0(app_id, "org.plume.Net") == 0) return "network-wireless";
    if (g_strcmp0(app_id, "org.plume.Audio") == 0) return "audio-volume-high";
    if (g_strcmp0(app_id, "org.plume.Clipboard") == 0) return "edit-paste";
    if (g_strcmp0(app_id, "org.plume.ScreenshotUI") == 0) return "applets-screenshooter";
    return NULL;
}

static GtkWidget *make_icon_for_app(const char *app_id) {
    GtkWidget *img = NULL;
    GtkIconTheme *theme = gtk_icon_theme_get_for_display(gdk_display_get_default());
    if (app_id && *app_id) {
        const char *mapped = plume_desktop_id(app_id);
        char *did = mapped ? g_strdup(mapped) :
            (g_str_has_suffix(app_id, ".desktop")
                ? g_strdup(app_id) : g_strdup_printf("%s.desktop", app_id));
        GDesktopAppInfo *dinfo = g_desktop_app_info_new(did);
        if (!dinfo) {
            char *low_did = g_ascii_strdown(did, -1);
            dinfo = g_desktop_app_info_new(low_did);
            g_free(low_did);
        }
        g_free(did);

        if (dinfo) {
            GIcon *gicon = g_app_info_get_icon(G_APP_INFO(dinfo));
            if (gicon && (G_IS_FILE_ICON(gicon) || gtk_icon_theme_has_gicon(theme, gicon)))
                img = gtk_image_new_from_gicon(gicon);
            g_object_unref(dinfo);
        }

        if (!img) {
            const char *plume_icon = plume_icon_name(app_id);
            char *low = g_ascii_strdown(app_id, -1);
            const char *dot = strrchr(low, '.');
            const char *cand = (dot && *(dot + 1)) ? (dot + 1) : low;
            if (plume_icon && gtk_icon_theme_has_icon(theme, plume_icon)) {
                img = gtk_image_new_from_icon_name(plume_icon);
            } else if (gtk_icon_theme_has_icon(theme, app_id)) {
                img = gtk_image_new_from_icon_name(app_id);
            } else if (gtk_icon_theme_has_icon(theme, cand)) {
                img = gtk_image_new_from_icon_name(cand);
            } else if (gtk_icon_theme_has_icon(theme, low)) {
                img = gtk_image_new_from_icon_name(low);
            }
            g_free(low);
        }
    }
    if (!img) {
        img = gtk_image_new_from_icon_name("application-x-executable");
    }
    gtk_image_set_pixel_size(GTK_IMAGE(img), 32);
    return img;
}

static void pins_changed(gpointer data) {
    DockState *dock = data;
    g_clear_pointer(&dock->pinned, g_ptr_array_unref);
    dock->pinned = plume_read_pins();
    rebuild_dock_ui(dock);
}

static char *normalize_desktop_id(const char *app_id) {
    if (!app_id || !*app_id) return NULL;
    const char *mapped = plume_desktop_id(app_id);
    if (mapped) return g_strdup(mapped);
    if (g_str_has_suffix(app_id, ".desktop")) return g_strdup(app_id);
    char *cand = g_strdup_printf("%s.desktop", app_id);
    GDesktopAppInfo *dinfo = g_desktop_app_info_new(cand);
    if (dinfo) {
        g_object_unref(dinfo);
        return cand;
    }
    char *low = g_ascii_strdown(cand, -1);
    g_free(cand);
    dinfo = g_desktop_app_info_new(low);
    if (dinfo) {
        g_object_unref(dinfo);
        return low;
    }
    g_free(low);
    return NULL;
}

static gboolean app_matches_desktop(const char *app_id, const char *desktop_id) {
    if (!app_id || !*app_id || !desktop_id || !*desktop_id) return FALSE;
    char *norm = normalize_desktop_id(app_id);
    gboolean eq = norm && g_ascii_strcasecmp(norm, desktop_id) == 0;
    g_free(norm);
    if (eq) return TRUE;
    char *base = g_str_has_suffix(desktop_id, ".desktop")
        ? g_strndup(desktop_id, strlen(desktop_id) - 8) : g_strdup(desktop_id);
    gboolean base_eq = g_ascii_strcasecmp(app_id, base) == 0;
    g_free(base);
    return base_eq;
}

static gboolean is_pinned_id(DockState *d, const char *desktop_id) {
    if (!d->pinned || !desktop_id) return FALSE;
    for (guint i = 0; i < d->pinned->len; i++) {
        if (g_ascii_strcasecmp((char *)g_ptr_array_index(d->pinned, i), desktop_id) == 0)
            return TRUE;
    }
    return FALSE;
}

static void launch_desktop_id(DockState *dock, const char *desktop_id) {
    if (!desktop_id) return;
    GDesktopAppInfo *dinfo = g_desktop_app_info_new(desktop_id);
    if (!dinfo) {
        char *low = g_ascii_strdown(desktop_id, -1);
        dinfo = g_desktop_app_info_new(low);
        g_free(low);
    }
    if (dinfo) {
        g_app_info_launch(G_APP_INFO(dinfo), NULL, dock->launch_context, NULL);
        g_object_unref(dinfo);
    }
}

static void on_ctx_launch(GtkButton *b, gpointer data) {
    GtkWidget *pop = g_object_get_data(G_OBJECT(b), "popover");
    const char *did = g_object_get_data(G_OBJECT(b), "desktop-id");
    launch_desktop_id(data, did);
    if (pop) gtk_popover_popdown(GTK_POPOVER(pop));
}

static void on_ctx_toggle_pin(GtkButton *b, gpointer data) {
    (void)data;
    GtkWidget *pop = g_object_get_data(G_OBJECT(b), "popover");
    const char *did = g_object_get_data(G_OBJECT(b), "desktop-id");
    g_autoptr(GError) error = NULL;
    if (did && !plume_toggle_pin(did, &error)) g_warning("%s", error->message);
    if (pop) gtk_popover_popdown(GTK_POPOVER(pop));
}

static void on_ctx_minimize(GtkButton *b, gpointer data) {
    (void)data;
    GtkWidget *pop = g_object_get_data(G_OBJECT(b), "popover");
    ToplevelItem *it = g_object_get_data(G_OBJECT(b), "item");
    if (pop) gtk_popover_popdown(GTK_POPOVER(pop));
    if (!it || !it->handle) return;
    if (it->minimized) zwlr_foreign_toplevel_handle_v1_unset_minimized(it->handle);
    else zwlr_foreign_toplevel_handle_v1_set_minimized(it->handle);
    wl_display_flush(it->dock->wl_dpy);
}

static void on_ctx_close(GtkButton *b, gpointer data) {
    (void)data;
    GtkWidget *pop = g_object_get_data(G_OBJECT(b), "popover");
    ToplevelItem *it = g_object_get_data(G_OBJECT(b), "item");
    if (pop) gtk_popover_popdown(GTK_POPOVER(pop));
    if (!it || !it->handle) return;
    zwlr_foreign_toplevel_handle_v1_close(it->handle);
    wl_display_flush(it->dock->wl_dpy);
}

static GtkWidget *make_ctx_btn(const char *label, GtkWidget *pop,
    const char *did, ToplevelItem *it, GCallback cb, DockState *d) {
    GtkWidget *b = gtk_button_new_with_label(label);
    gtk_widget_add_css_class(b, "plume-action");
    GtkWidget *lbl = gtk_button_get_child(GTK_BUTTON(b));
    if (GTK_IS_LABEL(lbl)) gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
    g_object_set_data(G_OBJECT(b), "popover", pop);
    if (did) g_object_set_data_full(G_OBJECT(b), "desktop-id", g_strdup(did), g_free);
    if (it) g_object_set_data(G_OBJECT(b), "item", it);
    g_signal_connect(b, "clicked", cb, d);
    return b;
}

static void close_menu(DockState *d) {
    if (!d->popover) return;
    GtkWidget *pop = d->popover;
    d->popover = NULL;
    gtk_widget_unparent(pop);
}

static void on_item_right_click(GtkGestureClick *g, int n, double x, double y, gpointer data) {
    (void)g; (void)n; (void)x; (void)y;
    GtkWidget *btn = gtk_event_controller_get_widget(GTK_EVENT_CONTROLLER(g));
    DockState *d = data;
    ToplevelItem *it = g_object_get_data(G_OBJECT(btn), "item");
    const char *did = g_object_get_data(G_OBJECT(btn), "desktop-id");
    char *norm_did = did ? g_strdup(did) : (it ? normalize_desktop_id(it->app_id) : NULL);

    close_menu(d);
    GtkWidget *pop = d->popover = gtk_popover_new();
    gtk_widget_add_css_class(pop, "dock-menu");
    g_signal_connect_swapped(pop, "closed", G_CALLBACK(close_menu), d);
    PlumeEdge panel = plume_panel_edge();
    GtkPositionType side = panel == PLUME_LEFT ? GTK_POS_LEFT :
        panel == PLUME_RIGHT ? GTK_POS_RIGHT :
        panel == PLUME_BOTTOM ? GTK_POS_BOTTOM : GTK_POS_TOP;
    gtk_popover_set_position(GTK_POPOVER(pop), side);
    gtk_widget_set_parent(pop, btn);
    gtk_popover_set_has_arrow(GTK_POPOVER(pop), FALSE);
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_add_css_class(box, "plume-dock-ctx");

    if (norm_did) {
        gtk_box_append(GTK_BOX(box), make_ctx_btn("Новое окно", pop, norm_did, NULL,
            G_CALLBACK(on_ctx_launch), d));
        gboolean pinned = is_pinned_id(d, norm_did);
        gtk_box_append(GTK_BOX(box), make_ctx_btn(
            pinned ? "Открепить от дока" : "Закрепить в доке",
            pop, norm_did, NULL, G_CALLBACK(on_ctx_toggle_pin), d));
    }
    if (it) {
        gtk_box_append(GTK_BOX(box), make_ctx_btn(
            it->minimized ? "Восстановить" : "Свернуть",
            pop, NULL, it, G_CALLBACK(on_ctx_minimize), d));
        gtk_box_append(GTK_BOX(box), make_ctx_btn("Закрыть окно",
            pop, NULL, it, G_CALLBACK(on_ctx_close), d));
    }
    gtk_popover_set_child(GTK_POPOVER(pop), box);
    gtk_popover_popup(GTK_POPOVER(pop));
    g_free(norm_did);
}

static GtkWidget *make_dock_button(DockState *d, const char *icon_id, const char *desktop_id) {
    GtkWidget *btn = gtk_button_new();
    gtk_widget_add_css_class(btn, "plume-dock-item");
    GtkWidget *overlay = gtk_overlay_new();
    gtk_overlay_set_child(GTK_OVERLAY(overlay), make_icon_for_app(icon_id));
    GtkWidget *dot = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(dot, "plume-dock-dot");
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), dot);
    gtk_button_set_child(GTK_BUTTON(btn), overlay);
    g_object_set_data(G_OBJECT(btn), "dot", dot);
    g_object_set_data_full(G_OBJECT(btn), "icon-id", g_strdup(icon_id), g_free);
    if (desktop_id) g_object_set_data_full(G_OBJECT(btn), "desktop-id", g_strdup(desktop_id), g_free);
    g_signal_connect(btn, "clicked", G_CALLBACK(on_item_clicked), d);

    GtkGesture *rclick = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(rclick), 3);
    g_signal_connect(rclick, "pressed", G_CALLBACK(on_item_right_click), d);
    gtk_widget_add_controller(btn, GTK_EVENT_CONTROLLER(rclick));
    return btn;
}

static GtkWidget *next_button(DockState *d, GtkWidget *previous) {
    return previous ? gtk_widget_get_next_sibling(previous) : gtk_widget_get_first_child(d->box);
}

/* Keep the image mapped when a pin starts/stops or another window appears.
 * Only the window associated with the button and its indicator change. */
static GtkWidget *place_button(DockState *d, GtkWidget *previous, const char *icon_id,
    const char *desktop_id, ToplevelItem *item, const char *tooltip) {
    GtkWidget *btn = next_button(d, previous);
    if (!GTK_IS_BUTTON(btn) || g_strcmp0(g_object_get_data(G_OBJECT(btn), "icon-id"), icon_id) ||
        g_strcmp0(g_object_get_data(G_OBJECT(btn), "desktop-id"), desktop_id)) {
        btn = make_dock_button(d, icon_id, desktop_id);
        gtk_box_insert_child_after(GTK_BOX(d->box), btn, previous);
    }
    g_object_set_data(G_OBJECT(btn), "item", item);
    gtk_widget_set_tooltip_text(btn, tooltip);
    GtkWidget *dot = g_object_get_data(G_OBJECT(btn), "dot");
    gtk_widget_set_visible(dot, item != NULL);
    if (d->vertical) gtk_widget_add_css_class(dot, "side");
    else gtk_widget_remove_css_class(dot, "side");
    gtk_widget_set_halign(dot, d->vertical
        ? (d->edge == GTK_LAYER_SHELL_EDGE_LEFT ? GTK_ALIGN_START : GTK_ALIGN_END)
        : GTK_ALIGN_CENTER);
    gtk_widget_set_valign(dot, d->vertical ? GTK_ALIGN_CENTER :
        (d->edge == GTK_LAYER_SHELL_EDGE_TOP ? GTK_ALIGN_START : GTK_ALIGN_END));
    if (item) item->btn = btn;
    else {
        gtk_widget_remove_css_class(btn, "active");
        gtk_widget_remove_css_class(btn, "minimized");
    }
    return btn;
}

/* Prefer the compositor's parent relationship. Some Wayfire versions
 * only report the executable name for GTK dialogs. */
static ToplevelItem *parent_item(ToplevelItem *item) {
    DockState *dock = item->dock;
    gboolean plume_dialog = item->app_id && g_str_has_prefix(item->app_id, "plume-");
    if (!item->parent && !plume_dialog) return NULL;
    for (guint i = 0; i < dock->items->len; i++) {
        ToplevelItem *other = dock->items->pdata[i];
        if (other == item) continue;
        if (item->parent == other->handle) return other;
        if (item->parent || !plume_dialog) continue;
        const char *desktop = plume_desktop_id(other->app_id);
        if (desktop && g_str_has_prefix(desktop, item->app_id) &&
            g_str_equal(desktop + strlen(item->app_id), ".desktop")) return other;
    }
    return NULL;
}

static void update_active_items(DockState *dock) {
    for (guint i = 0; i < dock->items->len; i++) {
        ToplevelItem *item = dock->items->pdata[i];
        item->highlighted = FALSE;
    }
    for (guint i = 0; i < dock->items->len; i++) {
        ToplevelItem *item = dock->items->pdata[i];
        if (!item->active || item->minimized) continue;
        for (guint n = 0; item && !item->btn && n < dock->items->len; n++)
            item = parent_item(item);
        if (item) item->highlighted = TRUE;
    }
    for (guint i = 0; i < dock->items->len; i++) {
        ToplevelItem *item = dock->items->pdata[i];
        if (!item->btn) continue;
        if (item->highlighted) gtk_widget_add_css_class(item->btn, "active");
        else gtk_widget_remove_css_class(item->btn, "active");
        if (item->minimized) gtk_widget_add_css_class(item->btn, "minimized");
        else gtk_widget_remove_css_class(item->btn, "minimized");
    }
}

static void rebuild_dock_ui(DockState *d) {
    if (!d->box) return;
    close_menu(d);
    GtkWidget *previous = NULL;

    GHashTable *used = g_hash_table_new(g_direct_hash, g_direct_equal);
    guint pinned_rendered = 0;
    for (guint i = 0; i < d->items->len; i++) {
        ToplevelItem *it = d->items->pdata[i];
        it->btn = NULL;
        if (parent_item(it) || g_strcmp0(it->app_id, "xdg-desktop-portal-gtk") == 0)
            g_hash_table_add(used, it);
    }

    if (d->pinned) {
        for (guint p = 0; p < d->pinned->len; p++) {
            const char *did = g_ptr_array_index(d->pinned, p);
            ToplevelItem *matched = NULL;
            for (guint i = 0; i < d->items->len; i++) {
                ToplevelItem *it = d->items->pdata[i];
                if (g_hash_table_contains(used, it)) continue;
                if (app_matches_desktop(it->app_id, did)) {
                    matched = it;
                    g_hash_table_add(used, it);
                    break;
                }
            }
            const char *tip = matched && matched->title && *matched->title ? matched->title : did;
            char *nice_tip = NULL;
            if (!matched) {
                GDesktopAppInfo *di = g_desktop_app_info_new(did);
                if (di) {
                    nice_tip = g_strdup(g_app_info_get_display_name(G_APP_INFO(di)));
                    g_object_unref(di);
                } else {
                    continue;
                }
            }
            previous = place_button(d, previous, did, did, matched, nice_tip ? nice_tip : tip);
            g_free(nice_tip);
            pinned_rendered++;
        }
    }

    gboolean sep_added = FALSE;
    for (guint i = 0; i < d->items->len; i++) {
        ToplevelItem *it = d->items->pdata[i];
        if (g_hash_table_contains(used, it)) continue;
        if (pinned_rendered > 0 && !sep_added) {
            GtkWidget *sep = next_button(d, previous);
            if (!GTK_IS_SEPARATOR(sep)) {
                sep = gtk_separator_new(GTK_ORIENTATION_VERTICAL);
                gtk_box_insert_child_after(GTK_BOX(d->box), sep, previous);
            }
            gtk_orientable_set_orientation(GTK_ORIENTABLE(sep), d->vertical ?
                GTK_ORIENTATION_HORIZONTAL : GTK_ORIENTATION_VERTICAL);
            previous = sep;
            sep_added = TRUE;
        }
        const char *tip = (it->title && *it->title) ? it->title : it->app_id;
        previous = place_button(d, previous, it->app_id, NULL, it, tip);
    }
    GtkWidget *unused;
    while ((unused = next_button(d, previous)))
        gtk_box_remove(GTK_BOX(d->box), unused);
    g_hash_table_destroy(used);
    update_active_items(d);

    gtk_widget_set_visible(d->win, gtk_widget_get_first_child(d->box) != NULL);
}

static void tl_title(void *data, struct zwlr_foreign_toplevel_handle_v1 *h, const char *title) {
    (void)h;
    ToplevelItem *it = data;
    g_free(it->title);
    it->title = g_strdup(title ? title : "");
}

static void tl_app_id(void *data, struct zwlr_foreign_toplevel_handle_v1 *h, const char *app_id) {
    (void)h;
    ToplevelItem *it = data;
    if (g_strcmp0(it->app_id, app_id) == 0) return;
    g_free(it->app_id);
    it->app_id = g_strdup(app_id ? app_id : "");
    it->icon_changed = TRUE;
}

static void tl_state(void *data, struct zwlr_foreign_toplevel_handle_v1 *h, struct wl_array *state) {
    (void)h;
    ToplevelItem *it = data;
    gboolean active = FALSE;
    gboolean minimized = FALSE;
    uint32_t *entry;
    wl_array_for_each(entry, state) {
        if (*entry == ZWLR_FOREIGN_TOPLEVEL_HANDLE_V1_STATE_ACTIVATED) active = TRUE;
        if (*entry == ZWLR_FOREIGN_TOPLEVEL_HANDLE_V1_STATE_MINIMIZED) minimized = TRUE;
    }
    it->active = active;
    it->minimized = minimized;
}

static void tl_done(void *data, struct zwlr_foreign_toplevel_handle_v1 *h) {
    (void)h;
    ToplevelItem *it = data;
    if (it->icon_changed) {
        it->icon_changed = FALSE;
        rebuild_dock_ui(it->dock);
        return;
    }
    if (it->btn)
        gtk_widget_set_tooltip_text(it->btn, it->title && *it->title ? it->title : it->app_id);
    update_active_items(it->dock);
}

static void tl_closed(void *data, struct zwlr_foreign_toplevel_handle_v1 *h) {
    (void)h;
    ToplevelItem *it = data;
    DockState *d = it->dock;
    close_menu(d);
    for (guint i = 0; i < d->items->len; i++) {
        ToplevelItem *child = d->items->pdata[i];
        if (child->parent == it->handle) child->parent = NULL;
    }
    g_ptr_array_remove(d->items, it);
    rebuild_dock_ui(d);
}

static void tl_noop_output(void *d, struct zwlr_foreign_toplevel_handle_v1 *h, struct wl_output *o) { (void)d; (void)h; (void)o; }
static void tl_parent(void *data, struct zwlr_foreign_toplevel_handle_v1 *handle,
    struct zwlr_foreign_toplevel_handle_v1 *parent) {
    (void)handle;
    ToplevelItem *it = data;
    if (it->parent == parent) return;
    it->parent = parent;
    it->icon_changed = TRUE;
}

static const struct zwlr_foreign_toplevel_handle_v1_listener TL_LISTENER = {
    .title = tl_title,
    .app_id = tl_app_id,
    .output_enter = tl_noop_output,
    .output_leave = tl_noop_output,
    .state = tl_state,
    .done = tl_done,
    .closed = tl_closed,
    .parent = tl_parent,
};

static void mgr_toplevel(void *data, struct zwlr_foreign_toplevel_manager_v1 *mgr,
                         struct zwlr_foreign_toplevel_handle_v1 *handle) {
    (void)mgr;
    DockState *d = data;
    ToplevelItem *it = g_new0(ToplevelItem, 1);
    it->dock = d;
    it->handle = handle;
    it->icon_changed = TRUE;
    g_ptr_array_add(d->items, it);
    zwlr_foreign_toplevel_handle_v1_add_listener(handle, &TL_LISTENER, it);
}

static void mgr_finished(void *data, struct zwlr_foreign_toplevel_manager_v1 *mgr) {
    (void)data; (void)mgr;
}

static const struct zwlr_foreign_toplevel_manager_v1_listener MGR_LISTENER = {
    .toplevel = mgr_toplevel,
    .finished = mgr_finished,
};

static void reg_global(void *data, struct wl_registry *reg, uint32_t name, const char *iface, uint32_t ver) {
    DockState *d = data;
    if (strcmp(iface, zwlr_foreign_toplevel_manager_v1_interface.name) == 0) {
        uint32_t v = ver < 3 ? ver : 3;
        d->manager = wl_registry_bind(reg, name, &zwlr_foreign_toplevel_manager_v1_interface, v);
        zwlr_foreign_toplevel_manager_v1_add_listener(d->manager, &MGR_LISTENER, d);
    }
}

static void reg_global_remove(void *data, struct wl_registry *reg, uint32_t name) {
    (void)data; (void)reg; (void)name;
}

static const struct wl_registry_listener REG_LISTENER = {
    .global = reg_global,
    .global_remove = reg_global_remove,
};


static void panel_changed(gpointer data) {
    DockState *d = data;
    g_autofree char *pref = plume_pref("panel.ini", "dock_opacity", "100");
    guint64 value;
    int opacity = strlen(pref) <= 9 && g_ascii_string_to_unsigned(pref, 10, 0, 999999999, &value, NULL)
        ? CLAMP((int)value, 20, 100) : 100;
    g_autofree char *css = g_strdup_printf(
        ".plume-dock-bar { background: alpha(@plume_base, %d.%02d); }",
        opacity / 100, opacity % 100);
    gtk_css_provider_load_from_string(d->css_provider, css);
    apply_dock_position(d);
    rebuild_dock_ui(d);
}

static void on_activate(GtkApplication *app, gpointer user_data) {
    DockState *d = user_data;
    if (d->win) return;
    d->items = g_ptr_array_new_with_free_func(free_item);
    d->pinned = plume_read_pins();
    plume_style_install(app);

    d->css_provider = gtk_css_provider_new();
    gtk_style_context_add_provider_for_display(
        gdk_display_get_default(),
        GTK_STYLE_PROVIDER(d->css_provider),
        GTK_STYLE_PROVIDER_PRIORITY_USER + 4
    );
    plume_watch(G_OBJECT(app), "pinned", pins_changed, d);
    plume_watch(G_OBJECT(app), "panel.ini", panel_changed, d);

    d->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(d->win, "plume-dock-win");
    gtk_window_set_decorated(GTK_WINDOW(d->win), FALSE);
    gtk_window_set_resizable(GTK_WINDOW(d->win), FALSE);

    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(GTK_WINDOW(d->win));
        g_signal_connect_after(d->win, "hide", G_CALLBACK(gtk_widget_unrealize), NULL);
        gtk_layer_set_layer(GTK_WINDOW(d->win), GTK_LAYER_SHELL_LAYER_TOP);
        gtk_layer_auto_exclusive_zone_enable(GTK_WINDOW(d->win));
        gtk_layer_set_namespace(GTK_WINDOW(d->win), "plume-dock");
        gtk_layer_set_anchor(GTK_WINDOW(d->win), GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_margin(GTK_WINDOW(d->win), GTK_LAYER_SHELL_EDGE_BOTTOM, 12);
        gtk_layer_set_keyboard_mode(GTK_WINDOW(d->win), GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    }

    d->bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    gtk_widget_add_css_class(d->bar, "plume-dock-bar");
    gtk_window_set_child(GTK_WINDOW(d->win), d->bar);

    d->box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    d->scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(d->scroll), d->box);
    gtk_box_append(GTK_BOX(d->bar), d->scroll);
    panel_changed(d);

    GdkDisplay *gdpy = gdk_display_get_default();
    if (GDK_IS_WAYLAND_DISPLAY(gdpy)) {
        d->wl_dpy = gdk_wayland_display_get_wl_display(gdpy);
        d->registry = wl_display_get_registry(d->wl_dpy);
        wl_registry_add_listener(d->registry, &REG_LISTENER, d);
        wl_display_roundtrip(d->wl_dpy);
        /* Не вешаем свой g_unix_fd_add: GDK4 сам диспатчит d->wl_dpy */
    }

    rebuild_dock_ui(d);
}

int main(int argc, char **argv) {
    DockState d = { 0 };
    /* Avoid intermittent missing textures in the small, persistent dock on
     * NVIDIA. Leave the renderer used by other applications unchanged. */
    const char *renderer = g_getenv("GSK_RENDERER");
    if ((!renderer || g_str_equal(renderer, "gl")) &&
        g_file_test("/sys/module/nvidia_drm", G_FILE_TEST_IS_DIR)) {
        d.launch_context = g_app_launch_context_new();
        if (renderer) g_app_launch_context_setenv(d.launch_context, "GSK_RENDERER", renderer);
        else g_app_launch_context_unsetenv(d.launch_context, "GSK_RENDERER");
        g_setenv("GSK_RENDERER", "cairo", TRUE);
    }
    GtkApplication *app = gtk_application_new("org.ouvert.plume.dock", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &d);
    int status = g_application_run(G_APPLICATION(app), argc, argv);
    g_clear_object(&d.launch_context);
    g_clear_object(&d.css_provider);
    if (d.items) g_ptr_array_unref(d.items);
    if (d.pinned) g_ptr_array_unref(d.pinned);
    g_object_unref(app);
    return status;
}
