#include "plume-history.h"
#include "plume-ui.h"
#include <errno.h>
#include <fcntl.h>
#include <glib/gstdio.h>
#include <string.h>
#include <sys/file.h>
#include <unistd.h>

#define MAX_CLIPS 30
#define MAX_TEXT (64 * 1024)
#define MAX_IMAGE (16 * 1024 * 1024)
#define MAX_HISTORY (MAX_CLIPS * (MAX_TEXT * 2 + 256))

static char *cache_dir(void) {
    if (g_strcmp0(g_getenv("PLUME_NESTED"), "1") == 0) {
        const char *runtime = g_getenv("PLUME_RUNTIME");
        return runtime && *runtime ? g_build_filename(runtime, "clipboard", NULL) : NULL;
    }
    return g_build_filename(g_get_user_cache_dir(), "plume", NULL);
}

gboolean plume_history_enabled(void) {
    g_autofree char *enabled = plume_pref("privacy.ini", "clipboard_history", "true");
    return g_str_equal(enabled, "true");
}

static void free_clip(gpointer data) {
    ClipItem *item = data;
    g_free(item->data);
    g_free(item);
}

static gboolean managed_image(const char *dir, const char *path) {
    if (!dir || !path) return FALSE;
    g_autofree char *parent = g_path_get_dirname(path);
    g_autofree char *name = g_path_get_basename(path);
    if (g_strcmp0(parent, dir) || !g_regex_match_simple(
        "^clip-([0-9a-f]{64}|[0-9]{16})\\.png\\z", name, 0, 0)) return FALSE;
    GStatBuf stat;
    return g_lstat(path, &stat) == 0 && S_ISREG(stat.st_mode) && stat.st_uid == getuid() &&
        stat.st_size > 0 && stat.st_size <= MAX_IMAGE;
}

static int lock_cache(const char *dir) {
    if (!dir || g_mkdir_with_parents(dir, 0700) < 0) return -1;
    g_autofree char *path = g_build_filename(dir, ".clipboard.lock", NULL);
    g_autofd int fd = g_open(path, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (fd < 0 || flock(fd, LOCK_EX) != 0) return -1;
    return g_steal_fd(&fd);
}

GPtrArray *plume_history_read(void) {
    GPtrArray *items = g_ptr_array_new_with_free_func(free_clip);
    g_autofree char *dir = cache_dir();
    if (!dir) return items;
    g_autofree char *path = g_build_filename(dir, "clipboard.ini", NULL);
    GStatBuf stat;
    if (g_lstat(path, &stat) || !S_ISREG(stat.st_mode) || stat.st_size > MAX_HISTORY)
        return items;
    g_autoptr(GKeyFile) file = g_key_file_new();
    if (!g_key_file_load_from_file(file, path, G_KEY_FILE_NONE, NULL)) return items;
    int n = g_key_file_get_integer(file, "History", "count", NULL);
    for (int i = 0; i < n && i < MAX_CLIPS; i++) {
        g_autofree char *group = g_strdup_printf("Item%d", i);
        gboolean image = g_key_file_get_boolean(file, group, "image", NULL);
        g_autofree char *value = g_key_file_get_string(file, group, "data", NULL);
        if (!value || !*value || (image ? !managed_image(dir, value) :
            (strlen(value) > MAX_TEXT || !g_utf8_validate(value, -1, NULL)))) continue;
        ClipItem *item = g_new0(ClipItem, 1);
        item->is_image = image;
        item->data = g_steal_pointer(&value);
        g_ptr_array_add(items, item);
    }
    return items;
}

static gboolean save(const char *dir, GPtrArray *items) {
    g_autoptr(GKeyFile) file = g_key_file_new();
    g_key_file_set_integer(file, "History", "count", items->len);
    for (guint i = 0; i < items->len; i++) {
        ClipItem *item = items->pdata[i];
        g_autofree char *group = g_strdup_printf("Item%u", i);
        g_key_file_set_boolean(file, group, "image", item->is_image);
        g_key_file_set_string(file, group, "data", item->data);
    }
    gsize size = 0;
    g_autofree char *text = g_key_file_to_data(file, &size, NULL);
    g_autofree char *path = g_build_filename(dir, "clipboard.ini", NULL);
    if (!g_file_set_contents_full(path, text, size, G_FILE_SET_CONTENTS_CONSISTENT, 0600, NULL))
        return FALSE;
    return g_chmod(path, 0600) == 0;
}

static gboolean same_item(const ClipItem *a, const ClipItem *b) {
    return a->is_image == b->is_image && g_str_equal(a->data, b->data);
}

static void remove_image(const char *dir, ClipItem *item) {
    if (item->is_image && managed_image(dir, item->data)) g_unlink(item->data);
}

gboolean plume_history_remove(const ClipItem *item) {
    g_autofree char *dir = cache_dir();
    g_autofd int lock = lock_cache(dir);
    if (lock < 0) return FALSE;
    g_autoptr(GPtrArray) items = plume_history_read();
    g_autoptr(GPtrArray) removed = g_ptr_array_new_with_free_func(free_clip);
    for (guint i = items->len; i > 0; i--) {
        if (!item || same_item(item, items->pdata[i - 1]))
            g_ptr_array_add(removed, g_ptr_array_steal_index(items, i - 1));
    }
    if (!save(dir, items)) return FALSE;
    for (guint i = 0; i < removed->len; i++) remove_image(dir, removed->pdata[i]);
    return TRUE;
}

static gboolean valid_png(const guint8 *data, gsize size) {
    if (size < 45 || memcmp(data, "\x89PNG\r\n\x1a\n", 8) ||
        memcmp(data + 12, "IHDR", 4) || memcmp(data + size - 8, "IEND", 4)) return FALSE;
    guint32 w, h;
    memcpy(&w, data + 16, sizeof w);
    memcpy(&h, data + 20, sizeof h);
    guint64 pixels = (guint64)GUINT32_FROM_BE(w) * GUINT32_FROM_BE(h);
    return pixels && pixels <= 48 * 1000 * 1000;
}

static GByteArray *read_limited(int fd, gsize limit) {
    g_autoptr(GByteArray) bytes = g_byte_array_new();
    guint8 chunk[16384];
    for (;;) {
        ssize_t n = read(fd, chunk, sizeof chunk);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 || bytes->len + (gsize)n > limit) return NULL;
        if (n == 0) break;
        g_byte_array_append(bytes, chunk, n);
    }
    return bytes->len ? g_steal_pointer(&bytes) : NULL;
}

GBytes *plume_history_bytes(const ClipItem *item) {
    if (!item->is_image) return g_bytes_new(item->data, strlen(item->data));
    g_autofree char *dir = cache_dir();
    if (!managed_image(dir, item->data)) return NULL;
    g_autofd int fd = g_open(item->data, O_RDONLY | O_NOFOLLOW | O_CLOEXEC, 0);
    if (fd < 0) return NULL;
    g_autoptr(GByteArray) bytes = read_limited(fd, MAX_IMAGE);
    if (!bytes || !valid_png(bytes->data, bytes->len)) return NULL;
    return g_byte_array_free_to_bytes(g_steal_pointer(&bytes));
}

gboolean plume_history_store(gboolean image) {
    /* wl-paste --watch provides the exact selection via stdin. */
    const char *state = g_getenv("CLIPBOARD_STATE");
    if ((state && !g_str_equal(state, "data")) || !plume_history_enabled()) return TRUE;
    g_autoptr(GByteArray) bytes = read_limited(STDIN_FILENO, image ? MAX_IMAGE : MAX_TEXT);
    if (!bytes || (image ? !valid_png(bytes->data, bytes->len) :
        !g_utf8_validate((char *)bytes->data, bytes->len, NULL))) return TRUE;

    g_autofree char *dir = cache_dir();
    g_autofd int lock = lock_cache(dir);
    if (lock < 0) return FALSE;
    if (!plume_history_enabled()) return TRUE;
    g_autoptr(GPtrArray) items = plume_history_read();
    g_autofree char *value = NULL;
    if (image) {
        g_autofree char *hash = g_compute_checksum_for_data(G_CHECKSUM_SHA256, bytes->data, bytes->len);
        value = g_strdup_printf("%s/clip-%s.png", dir, hash);
    } else {
        value = g_strndup((const char *)bytes->data, bytes->len);
    }
    ClipItem incoming = { image, value };
    for (guint i = 0; i < items->len; i++) {
        if (!same_item(&incoming, items->pdata[i])) continue;
        if (i == 0) return TRUE;
        g_ptr_array_remove_index(items, i);
        break;
    }

    gboolean created = image && !managed_image(dir, value);
    if (created && !g_file_set_contents_full(value, (const char *)bytes->data, bytes->len,
            G_FILE_SET_CONTENTS_CONSISTENT, 0600, NULL)) return FALSE;
    ClipItem *entry = g_new0(ClipItem, 1);
    entry->is_image = image;
    entry->data = g_steal_pointer(&value);
    g_ptr_array_insert(items, 0, entry);
    ClipItem *evicted = items->len > MAX_CLIPS ? g_ptr_array_steal_index(items, MAX_CLIPS) : NULL;
    gboolean saved = save(dir, items);
    if (!saved && created) remove_image(dir, entry);
    if (evicted) {
        if (saved) remove_image(dir, evicted);
        free_clip(evicted);
    }
    return saved;
}
