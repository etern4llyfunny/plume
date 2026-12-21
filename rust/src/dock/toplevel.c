#include <gdk/wayland/gdkwayland.h>
#include "wlr-foreign-toplevel-unstable-v1-client-protocol.h"

/* GDK dispatches this registry on its existing Wayland connection. The
 * generated protocol's inline functions are not exported by libwayland. */
typedef struct zwlr_foreign_toplevel_manager_v1 Manager;
typedef struct zwlr_foreign_toplevel_handle_v1 Handle;

typedef struct {
    struct wl_registry *registry;
    Manager *manager;
    uint32_t name;
    void *data;
    const struct zwlr_foreign_toplevel_handle_v1_listener *listener;
    void (*opened)(void *, Handle *);
    void (*reset)(void *);
} Subscription;

static void opened(void *data, Manager *manager, Handle *handle) {
    (void)manager;
    Subscription *sub = data;
    if (zwlr_foreign_toplevel_handle_v1_add_listener(handle, sub->listener, sub->data) < 0)
        zwlr_foreign_toplevel_handle_v1_destroy(handle);
    else
        sub->opened(sub->data, handle);
}

static void finished(void *data, Manager *manager) {
    Subscription *sub = data;
    sub->manager = NULL;
    zwlr_foreign_toplevel_manager_v1_destroy(manager);
    sub->reset(sub->data);
}

static const struct zwlr_foreign_toplevel_manager_v1_listener manager_events = {
    .toplevel = opened,
    .finished = finished,
};

static void global(void *data, struct wl_registry *registry, uint32_t name,
                   const char *interface, uint32_t version) {
    Subscription *sub = data;
    const struct wl_interface *type = &zwlr_foreign_toplevel_manager_v1_interface;
    if (sub->manager || !g_str_equal(interface, type->name)) return;
    sub->name = name;
    sub->manager = wl_registry_bind(registry, name, type, MIN(version, 3u));
    if (sub->manager)
        zwlr_foreign_toplevel_manager_v1_add_listener(sub->manager, &manager_events, sub);
}

static void removed(void *data, struct wl_registry *registry, uint32_t name) {
    (void)registry;
    Subscription *sub = data;
    if (sub->manager && sub->name == name) finished(sub, sub->manager);
}

static const struct wl_registry_listener registry_events = {
    .global = global,
    .global_remove = removed,
};

Subscription *plume_toplevel_subscribe(GdkDisplay *display, void *data,
    const struct zwlr_foreign_toplevel_handle_v1_listener *listener,
    void (*add)(void *, Handle *), void (*reset)(void *)) {
    if (!GDK_IS_WAYLAND_DISPLAY(display)) return NULL;
    struct wl_display *wl = gdk_wayland_display_get_wl_display(display);
    struct wl_registry *registry = wl_display_get_registry(wl);
    if (!registry) return NULL;
    Subscription *sub = g_new0(Subscription, 1);
    sub->registry = registry;
    sub->data = data;
    sub->listener = listener;
    sub->opened = add;
    sub->reset = reset;
    wl_registry_add_listener(registry, &registry_events, sub);
    return sub;
}

void plume_toplevel_unsubscribe(Subscription *sub) {
    if (!sub) return;
    if (sub->manager) {
        zwlr_foreign_toplevel_manager_v1_stop(sub->manager);
        zwlr_foreign_toplevel_manager_v1_destroy(sub->manager);
    }
    wl_registry_destroy(sub->registry);
    g_free(sub);
}

void plume_toplevel_destroy(Handle *handle) {
    zwlr_foreign_toplevel_handle_v1_destroy(handle);
}

void plume_toplevel_activate(Handle *handle, GdkDisplay *display) {
    GdkSeat *seat = gdk_display_get_default_seat(display);
    if (GDK_IS_WAYLAND_SEAT(seat))
        zwlr_foreign_toplevel_handle_v1_activate(handle, gdk_wayland_seat_get_wl_seat(seat));
}

void plume_toplevel_minimize(Handle *handle, gboolean minimized) {
    if (minimized) zwlr_foreign_toplevel_handle_v1_set_minimized(handle);
    else zwlr_foreign_toplevel_handle_v1_unset_minimized(handle);
}

void plume_toplevel_close(Handle *handle) {
    zwlr_foreign_toplevel_handle_v1_close(handle);
}

void plume_toplevel_state(struct wl_array *state, gboolean *active, gboolean *minimized) {
    uint32_t *entry;
    *active = *minimized = FALSE;
    wl_array_for_each(entry, state) {
        if (*entry == ZWLR_FOREIGN_TOPLEVEL_HANDLE_V1_STATE_ACTIVATED) *active = TRUE;
        if (*entry == ZWLR_FOREIGN_TOPLEVEL_HANDLE_V1_STATE_MINIMIZED) *minimized = TRUE;
    }
}
