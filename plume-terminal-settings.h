#pragma once

#include "plume-ui.h"
#include <vte/vte.h>

typedef struct {
    char *family, *shell, *directory;
    int size, padding, opacity, scrollback;
    guint scheme, shape;
    GdkRGBA foreground, background, cursor;
    gboolean blink, bell, scrollbar, scroll_output, inherit_directory, confirm_close, confirm_paste;
} TerminalPrefs;

TerminalPrefs *terminal_prefs_load(void);
void terminal_prefs_free(TerminalPrefs *prefs);
G_DEFINE_AUTOPTR_CLEANUP_FUNC(TerminalPrefs, terminal_prefs_free)
void terminal_prefs_apply(const TerminalPrefs *prefs, VteTerminal *terminal);
void terminal_prefs_show(GtkApplication *app, GtkWidget *parent);
