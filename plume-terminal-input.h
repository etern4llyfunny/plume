#pragma once

#include <vte/vte.h>

void terminal_input_init(VteTerminal *terminal, GMenuModel *menu);
void terminal_input_confirm_paste(VteTerminal *terminal, gboolean enabled);
