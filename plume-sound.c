#include "plume-sound.h"
#include <pulse/glib-mainloop.h>
#include <pulse/pulseaudio.h>

typedef struct {
    GPtrArray *devices[2];
    char *names[2];
} Snapshot;

typedef struct {
    uint32_t from, to;
    gboolean busy;
} Route;

struct PlumeSound {
    pa_glib_mainloop *loop;
    pa_context *context;
    PlumeSoundChanged changed;
    gpointer data;
    Snapshot current, next;
    Route route[2];
    guint idle, timeout;
    gboolean online, reading, dirty, stale;
};

static void queue_update(PlumeSound *sound);

static void free_device(gpointer data) {
    PlumeDevice *device = data;
    g_free(device->name);
    g_free(device->description);
    g_free(device);
}

static void clear_snapshot(Snapshot *snapshot) {
    for (int i = 0; i < 2; i++) {
        g_clear_pointer(&snapshot->devices[i], g_ptr_array_unref);
        g_clear_pointer(&snapshot->names[i], g_free);
    }
}

const GPtrArray *plume_sound_devices(PlumeSound *sound, gboolean input) {
    return sound->current.devices[!!input];
}

const PlumeDevice *plume_sound_default(PlumeSound *sound, gboolean input) {
    const GPtrArray *list = plume_sound_devices(sound, input);
    if (!list || !list->len) return NULL;
    for (guint i = 0; i < list->len; i++) {
        const PlumeDevice *device = list->pdata[i];
        if (g_strcmp0(device->name, sound->current.names[!!input]) == 0) return device;
    }
    return list->pdata[0];
}

const char *plume_sound_icon(gboolean input, gboolean muted, int percent) {
    if (input) return muted ? "microphone-sensitivity-muted-symbolic" :
        "microphone-sensitivity-high-symbolic";
    if (muted || !percent) return "audio-volume-muted-symbolic";
    return percent < 34 ? "audio-volume-low-symbolic" :
        percent < 67 ? "audio-volume-medium-symbolic" : "audio-volume-high-symbolic";
}

static void add_device(PlumeSound *sound, gboolean input, uint32_t index, const char *name,
    const char *description, const pa_cvolume *volume, int mute) {
    if (!name || !pa_cvolume_valid(volume)) return;
    PlumeDevice *device = g_new0(PlumeDevice, 1);
    device->name = g_strdup(name);
    device->description = g_utf8_make_valid(description && *description ? description : name, -1);
    device->index = index;
    device->channels = *volume;
    device->percent = (int)(pa_cvolume_max(volume) * 100.0 / PA_VOLUME_NORM + 0.5);
    device->muted = mute;
    device->input = input;
    g_ptr_array_add(sound->next.devices[input], device);
}

static gboolean submitted(pa_operation *operation) {
    if (!operation) return FALSE;
    pa_operation_unref(operation);
    return TRUE;
}

static void read_finished(PlumeSound *sound, gboolean success) {
    sound->reading = FALSE;
    if (!sound->online) return;
    if (sound->dirty) queue_update(sound);
    /* Never snap the slider back to a value read before a local edit. */
    if (sound->stale) return;
    if (success) {
        clear_snapshot(&sound->current);
        sound->current = sound->next;
        sound->next = (Snapshot){0};
    }
    sound->changed(sound, success ? PLUME_SOUND_READY : PLUME_SOUND_FAILED, sound->data);
}

static void source_info(pa_context *context, const pa_source_info *info, int end, void *data) {
    (void)context;
    PlumeSound *sound = data;
    if (end) read_finished(sound, end > 0);
    else if (info && info->monitor_of_sink == PA_INVALID_INDEX)
        add_device(sound, TRUE, info->index, info->name, info->description, &info->volume, info->mute);
}

static void sink_info(pa_context *context, const pa_sink_info *info, int end, void *data) {
    PlumeSound *sound = data;
    if (end) {
        if (end < 0 || !submitted(pa_context_get_source_info_list(context, source_info, sound)))
            read_finished(sound, FALSE);
    } else if (info) {
        add_device(sound, FALSE, info->index, info->name, info->description, &info->volume, info->mute);
    }
}

static void server_info(pa_context *context, const pa_server_info *info, void *data) {
    PlumeSound *sound = data;
    if (info) {
        sound->next.names[0] = g_strdup(info->default_sink_name);
        sound->next.names[1] = g_strdup(info->default_source_name);
        if (submitted(pa_context_get_sink_info_list(context, sink_info, sound))) return;
    }
    read_finished(sound, FALSE);
}

static gboolean update(gpointer data) {
    PlumeSound *sound = data;
    sound->idle = 0;
    if (!sound->online) return G_SOURCE_REMOVE;
    sound->reading = TRUE;
    sound->stale = sound->dirty = FALSE;
    clear_snapshot(&sound->next);
    for (int i = 0; i < 2; i++)
        sound->next.devices[i] = g_ptr_array_new_with_free_func(free_device);
    if (!submitted(pa_context_get_server_info(sound->context, server_info, sound)))
        read_finished(sound, FALSE);
    return G_SOURCE_REMOVE;
}

static void queue_update(PlumeSound *sound) {
    if (!sound->online) return;
    if (sound->reading) sound->dirty = TRUE;
    else if (!sound->idle) sound->idle = g_timeout_add(32, update, sound);
}

static void event(pa_context *context, pa_subscription_event_type_t type, uint32_t id, void *data) {
    (void)context; (void)type; (void)id;
    queue_update(data);
}

static void disconnected(PlumeSound *sound) {
    sound->online = FALSE;
    g_clear_handle_id(&sound->timeout, g_source_remove);
    g_clear_handle_id(&sound->idle, g_source_remove);
    clear_snapshot(&sound->current);
    sound->changed(sound, PLUME_SOUND_OFFLINE, sound->data);
}

static gboolean expired(gpointer data) {
    PlumeSound *sound = data;
    sound->timeout = 0;
    pa_context_set_state_callback(sound->context, NULL, NULL);
    pa_context_disconnect(sound->context);
    disconnected(sound);
    return G_SOURCE_REMOVE;
}

static void state_changed(pa_context *context, void *data) {
    PlumeSound *sound = data;
    switch (pa_context_get_state(context)) {
    case PA_CONTEXT_READY:
        g_clear_handle_id(&sound->timeout, g_source_remove);
        sound->online = TRUE;
        pa_context_set_subscribe_callback(context, event, sound);
        submitted(pa_context_subscribe(context, PA_SUBSCRIPTION_MASK_SERVER |
            PA_SUBSCRIPTION_MASK_SINK | PA_SUBSCRIPTION_MASK_SOURCE, NULL, NULL));
        queue_update(sound);
        break;
    case PA_CONTEXT_FAILED:
    case PA_CONTEXT_TERMINATED:
        disconnected(sound);
        break;
    default:
        break;
    }
}

static void close_context(PlumeSound *sound) {
    sound->online = sound->reading = FALSE;
    g_clear_handle_id(&sound->timeout, g_source_remove);
    g_clear_handle_id(&sound->idle, g_source_remove);
    if (sound->context) {
        pa_context_set_state_callback(sound->context, NULL, NULL);
        pa_context_set_subscribe_callback(sound->context, NULL, NULL);
        pa_context_disconnect(sound->context);
        pa_context_unref(sound->context);
        sound->context = NULL;
    }
    for (int i = 0; i < 2; i++) sound->route[i].busy = FALSE;
    clear_snapshot(&sound->current);
    clear_snapshot(&sound->next);
}

PlumeSound *plume_sound_new(PlumeSoundChanged changed, gpointer data) {
    PlumeSound *sound = g_new0(PlumeSound, 1);
    sound->loop = pa_glib_mainloop_new(NULL);
    sound->changed = changed;
    sound->data = data;
    return sound;
}

void plume_sound_connect(PlumeSound *sound) {
    if (sound->online) {
        queue_update(sound);
        return;
    }
    if (sound->timeout) return;
    close_context(sound);
    sound->context = pa_context_new(pa_glib_mainloop_get_api(sound->loop), "Plume");
    if (!sound->context) {
        disconnected(sound);
        return;
    }
    sound->timeout = g_timeout_add_seconds(4, expired, sound);
    pa_context_set_state_callback(sound->context, state_changed, sound);
    if (pa_context_connect(sound->context, NULL, PA_CONTEXT_NOAUTOSPAWN, NULL) < 0 && sound->timeout)
        disconnected(sound);
}

void plume_sound_free(PlumeSound *sound) {
    if (!sound) return;
    close_context(sound);
    pa_glib_mainloop_free(sound->loop);
    g_free(sound);
}

static void saved(pa_context *context, int success, void *data) {
    (void)context;
    PlumeSound *sound = data;
    if (!sound->online) return;
    queue_update(sound);
    if (!success) sound->changed(sound, PLUME_SOUND_FAILED, sound->data);
}

gboolean plume_sound_volume(PlumeSound *sound, const PlumeDevice *device, int percent) {
    if (!sound->online || !device) return FALSE;
    pa_cvolume volume = device->channels;
    /* Preserve the channel balance set in the expanded mixer. */
    pa_cvolume_scale(&volume, (pa_volume_t)(PA_VOLUME_NORM * CLAMP(percent, 0, 150) / 100.0 + 0.5));
    sound->stale |= sound->reading;
    return submitted(device->input ?
        pa_context_set_source_volume_by_index(sound->context, device->index, &volume, saved, sound) :
        pa_context_set_sink_volume_by_index(sound->context, device->index, &volume, saved, sound));
}

gboolean plume_sound_mute(PlumeSound *sound, const PlumeDevice *device, gboolean muted) {
    if (!sound->online || !device) return FALSE;
    sound->stale |= sound->reading;
    return submitted(device->input ?
        pa_context_set_source_mute_by_index(sound->context, device->index, muted, saved, sound) :
        pa_context_set_sink_mute_by_index(sound->context, device->index, muted, saved, sound));
}

/* Move only streams that still use the old default. Keep explicitly routed
 * applications on other devices and ignore internal module streams. */
static void move_playback(pa_context *context, const pa_sink_input_info *info, int end, void *data) {
    Route *route = data;
    if (end) route->busy = FALSE;
    else if (info && info->client != PA_INVALID_INDEX && info->sink == route->from)
        submitted(pa_context_move_sink_input_by_index(context, info->index, route->to, NULL, NULL));
}

static void move_capture(pa_context *context, const pa_source_output_info *info, int end, void *data) {
    Route *route = data;
    if (end) route->busy = FALSE;
    else if (info && info->client != PA_INVALID_INDEX && info->source == route->from)
        submitted(pa_context_move_source_output_by_index(context, info->index, route->to, NULL, NULL));
}

static void selected_output(pa_context *context, int success, void *data) {
    PlumeSound *sound = data;
    Route *route = &sound->route[0];
    route->busy = success &&
        submitted(pa_context_get_sink_input_info_list(context, move_playback, route));
    saved(context, success, data);
}

static void selected_input(pa_context *context, int success, void *data) {
    PlumeSound *sound = data;
    Route *route = &sound->route[1];
    route->busy = success &&
        submitted(pa_context_get_source_output_info_list(context, move_capture, route));
    saved(context, success, data);
}

gboolean plume_sound_select(PlumeSound *sound, const PlumeDevice *device) {
    if (!sound->online || !device) return FALSE;
    Route *route = &sound->route[device->input];
    if (route->busy) return FALSE;
    const PlumeDevice *previous = plume_sound_default(sound, device->input);
    route->from = previous ? previous->index : PA_INVALID_INDEX;
    route->to = device->index;
    sound->stale |= sound->reading;
    route->busy = submitted(device->input ?
        pa_context_set_default_source(sound->context, device->name, selected_input, sound) :
        pa_context_set_default_sink(sound->context, device->name, selected_output, sound));
    return route->busy;
}
