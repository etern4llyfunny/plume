#include "plume-transfer.h"
#include <errno.h>
#include <stdlib.h>
#include <glib/gstdio.h>

#define NOFOLLOW G_FILE_QUERY_INFO_NOFOLLOW_SYMLINKS
#define ATTRIBUTES "standard::type,id::file,etag::value,unix::mode"

typedef struct {
    GFile *source, *target;
    char *source_id, *target_id, *source_etag, *target_etag;
    gboolean directory;
} Copied;

typedef struct {
    GPtrArray *copied;
    GCancellable *cancel;
    GFileProgressCallback progress;
    gpointer data;
} Transfer;

static void free_copied(gpointer data) {
    Copied *item = data;
    g_object_unref(item->source);
    g_object_unref(item->target);
    g_free(item->source_id);
    g_free(item->target_id);
    g_free(item->source_etag);
    g_free(item->target_etag);
    g_free(item);
}

static gboolean check_parent(GFile *source, GFile *parent, GError **error) {
    if (g_file_is_native(source) && g_file_is_native(parent)) {
        /* A path through a symlink can be inside the source even if GFile's
         * lexical prefix comparison says otherwise. */
        g_autofree char *src = realpath(g_file_peek_path(source), NULL);
        g_autofree char *dest = src ? realpath(g_file_peek_path(parent), NULL) : NULL;
        if (!dest) {
            int code = errno;
            g_set_error_literal(error, G_IO_ERROR, g_io_error_from_errno(code), g_strerror(code));
            return FALSE;
        }
        g_autoptr(GFile) root = g_file_new_for_path(src);
        g_autoptr(GFile) dir = g_file_new_for_path(dest);
        if (!g_file_equal(root, dir) && !g_file_has_prefix(dir, root)) return TRUE;
    } else if (!g_file_equal(source, parent) && !g_file_has_prefix(parent, source)) {
        return TRUE;
    }
    g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_INVALID_ARGUMENT,
        "Нельзя поместить папку внутрь неё самой.");
    return FALSE;
}

static gboolean copy_file(Transfer *transfer, GFile *source, GFile *target, GError **error) {
    if (!g_file_is_native(target))
        return g_file_copy(source, target, G_FILE_COPY_NOFOLLOW_SYMLINKS, transfer->cancel,
            transfer->progress, transfer->data, error);

    /* Keep partial files out of the final namespace, including on ENOSPC. */
    g_autoptr(GFile) parent = g_file_get_parent(target);
    g_autofree char *uuid = g_uuid_string_random();
    g_autofree char *name = g_strconcat(".plume-transfer-", uuid, NULL);
    g_autoptr(GFile) tmp = g_file_get_child(parent, name);
    if (!g_file_copy(source, tmp, G_FILE_COPY_NOFOLLOW_SYMLINKS, transfer->cancel,
            transfer->progress, transfer->data, error)) {
        if (!g_error_matches(*error, G_IO_ERROR, G_IO_ERROR_EXISTS))
            g_file_delete(tmp, NULL, NULL);
        return FALSE;
    }
    if (g_file_move(tmp, target, G_FILE_COPY_NOFOLLOW_SYMLINKS | G_FILE_COPY_NO_FALLBACK_FOR_MOVE,
            transfer->cancel, NULL, NULL, error)) return TRUE;
    g_file_delete(tmp, NULL, NULL);
    return FALSE;
}

static gboolean copy_tree(Transfer *transfer, GFile *source, GFile *target,
    GFileInfo *info, GError **error) {
    GCancellable *cancel = transfer->cancel;
    GFileType type = g_file_info_get_file_type(info);
    if (g_cancellable_set_error_if_cancelled(cancel, error)) return FALSE;
    if (type == G_FILE_TYPE_DIRECTORY) {
        g_autoptr(GFileEnumerator) files = g_file_enumerate_children(source,
            "standard::name," ATTRIBUTES, NOFOLLOW, cancel, error);
        if (!files) return FALSE;
        if (g_file_is_native(target)) {
            if (g_mkdir(g_file_peek_path(target), 0700) < 0) {
                int code = errno;
                g_set_error_literal(error, G_IO_ERROR, g_io_error_from_errno(code), g_strerror(code));
                return FALSE;
            }
        } else if (!g_file_make_directory(target, cancel, error)) return FALSE;
        for (;;) {
            g_autoptr(GFileInfo) child = g_file_enumerator_next_file(files, cancel, error);
            if (!child) break;
            g_autoptr(GFile) from = g_file_enumerator_get_child(files, child);
            g_autoptr(GFile) to = g_file_get_child(target, g_file_info_get_name(child));
            if (!copy_tree(transfer, from, to, child, error)) return FALSE;
        }
        if (*error || !g_file_enumerator_close(files, cancel, error)) return FALSE;
        /* Not all volumes support Unix permissions or timestamps. */
        g_file_copy_attributes(source, target, G_FILE_COPY_NOFOLLOW_SYMLINKS, cancel, NULL);
    } else if (type == G_FILE_TYPE_REGULAR || type == G_FILE_TYPE_SYMBOLIC_LINK) {
        if (!copy_file(transfer, source, target, error)) return FALSE;
    } else {
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_NOT_SUPPORTED,
            "Копирование специальных файлов не поддерживается.");
        return FALSE;
    }
    if (transfer->copied) {
        g_autoptr(GFileInfo) dest = g_file_query_info(target, ATTRIBUTES, NOFOLLOW, cancel, error);
        if (!dest) return FALSE;
        Copied *item = g_new0(Copied, 1);
        item->source = g_object_ref(source);
        item->target = g_object_ref(target);
        item->source_id = g_strdup(g_file_info_get_attribute_string(info, G_FILE_ATTRIBUTE_ID_FILE));
        item->target_id = g_strdup(g_file_info_get_attribute_string(dest, G_FILE_ATTRIBUTE_ID_FILE));
        item->source_etag = g_strdup(g_file_info_get_etag(info));
        item->target_etag = g_strdup(g_file_info_get_etag(dest));
        item->directory = type == G_FILE_TYPE_DIRECTORY;
        g_ptr_array_add(transfer->copied, item);
    }
    return TRUE;
}

static gboolean unchanged(GFile *file, const char *id, const char *etag,
    gboolean directory, GCancellable *cancel, GError **error) {
    g_autoptr(GFileInfo) now = g_file_query_info(file, ATTRIBUTES, NOFOLLOW, cancel, error);
    if (!now) return FALSE;
    /* Removing our own children changes the directory's modification time. */
    if (g_strcmp0(id, g_file_info_get_attribute_string(now, G_FILE_ATTRIBUTE_ID_FILE)) == 0 &&
        (directory ? id && g_file_info_get_file_type(now) == G_FILE_TYPE_DIRECTORY :
         etag && g_strcmp0(etag, g_file_info_get_etag(now)) == 0)) return TRUE;
    g_autofree char *name = g_file_get_parse_name(file);
    g_set_error(error, G_IO_ERROR, G_IO_ERROR_WRONG_ETAG,
        "Не удалось подтвердить, что «%s» не изменился. Перемещение остановлено.", name);
    return FALSE;
}

gboolean plume_file_transfer(GFile *source, GFile *destination, gboolean move,
    GCancellable *cancel, GFileProgressCallback progress, gpointer data, GError **error) {
    g_autoptr(GError) failure = NULL;
    g_autoptr(GFileInfo) info = g_file_query_info(source, ATTRIBUTES, NOFOLLOW, cancel, error);
    if (!info) return FALSE;
    g_autoptr(GFile) parent = g_file_get_parent(destination);
    if (!parent) {
        g_set_error_literal(error, G_IO_ERROR, G_IO_ERROR_INVALID_ARGUMENT,
            "Некорректная папка назначения.");
        return FALSE;
    }
    if (g_file_info_get_file_type(info) == G_FILE_TYPE_DIRECTORY &&
        !check_parent(source, parent, error)) return FALSE;
    if (move) {
        if (g_file_move(source, destination,
                G_FILE_COPY_NOFOLLOW_SYMLINKS | G_FILE_COPY_NO_FALLBACK_FOR_MOVE,
                cancel, progress, data, &failure)) return TRUE;
        if (!g_error_matches(failure, G_IO_ERROR, G_IO_ERROR_NOT_SUPPORTED) &&
            !g_error_matches(failure, G_IO_ERROR, G_IO_ERROR_WOULD_RECURSE)) {
            g_propagate_error(error, g_steal_pointer(&failure));
            return FALSE;
        }
        g_clear_error(&failure);
    }

    g_autoptr(GPtrArray) copied = move ? g_ptr_array_new_with_free_func(free_copied) : NULL;
    Transfer transfer = { copied, cancel, progress, data };
    if (!copy_tree(&transfer, source, destination, info, &failure)) {
        g_propagate_error(error, g_steal_pointer(&failure));
        return FALSE;
    }
    /* On a cross-device move, never enumerate the source a second time to
     * delete it. New files were not copied and must stay in the original. */
    for (guint i = 0; copied && i < copied->len; i++) {
        Copied *item = copied->pdata[i];
        if (!unchanged(item->source, item->source_id, item->source_etag, item->directory, cancel, error) ||
            !unchanged(item->target, item->target_id, item->target_etag, item->directory, cancel, error) ||
            !g_file_delete(item->source, cancel, error)) return FALSE;
    }
    return TRUE;
}
