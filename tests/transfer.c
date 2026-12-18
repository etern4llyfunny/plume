#include "plume-transfer.h"

typedef struct {
    GCancellable *cancel;
    const char *action;
    const char *source;
    gboolean done;
} Test;

static void progress(goffset bytes, goffset total, gpointer data) {
    (void)total;
    Test *test = data;
    if (test->done || bytes == 0) return;
    test->done = TRUE;
    if (g_str_equal(test->action, "cancel")) {
        g_cancellable_cancel(test->cancel);
    } else if (g_str_equal(test->action, "add") || g_str_equal(test->action, "change")) {
        g_autofree char *path = g_build_filename(test->source,
            g_str_equal(test->action, "add") ? "new" : "file", NULL);
        g_assert_true(g_file_set_contents(path, "changed", -1, NULL));
    }
}

int main(int argc, char **argv) {
    g_assert_cmpint(argc, ==, 5);
    g_autoptr(GFile) source = g_file_new_for_path(argv[1]);
    g_autoptr(GFile) dest = g_file_new_for_path(argv[2]);
    g_autoptr(GCancellable) cancel = g_cancellable_new();
    g_autoptr(GError) error = NULL;
    Test test = { cancel, argv[4], argv[1], FALSE };
    if (plume_file_transfer(source, dest, g_str_equal(argv[3], "move"), cancel,
            progress, &test, &error)) return 0;
    g_assert_nonnull(error);
    g_printerr("%s\n", error->message);
    return g_error_matches(error, G_IO_ERROR, G_IO_ERROR_CANCELLED) ? 2 : 1;
}
