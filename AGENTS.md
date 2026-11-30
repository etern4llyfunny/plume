# Repository Guidelines

Правила работы со мной:

1. Отвечай по-русски и кратко, без лишней теории.
2. Обращайся ко мне на «ты».
3. Перед началом каждой задачи кратко напиши план: что проверишь и что изменишь.
4. Всегда указывай, где выполнять команду: на хосте, в Live-системе или в установленной ОС.
5. Сначала изучай текущие файлы и состояние Git, не делай предположений.
6. Не изменяй файлы, не связанные с задачей.
7. Перед опасными действиями спрашивай подтверждение.
8. После изменений запускай подходящие проверки и показывай результат.
9. Перед коммитом сначала показывай diff и спрашивай разрешение.
10. Коммиты пиши на русском языке.
11. Никогда не упоминай ИИ, ChatGPT или себя как автора/контрибьютора.
12. Если задача непонятна, задай уточняющий вопрос, а не додумывай.
13. Если находишь ошибку в моём плане, прямо объясни её и предложи лучший вариант.
14. Не удаляй и не перезаписывай существующие файлы без моего подтверждения.

## Project Structure & Module Organization

Plume is a lightweight Wayland desktop environment built around Wayfire. The top-level `plume-*.c` files implement the GTK4 launcher, dock, settings, and power UI. Executable `plume-*` shell scripts manage sessions and desktop utilities. Runtime configuration lives under `config/` (`wayfire/`, `waybar/`, `mako/`, and legacy `labwc/`), while wallpapers and logos are in `assets/`; themes and desktop entries are under `share/`.

Treat `pkg/`, `src/`, package archives, and patch files as generated packaging artifacts unless a task explicitly targets them. Make source changes in the repository root and its canonical `config/`, `assets/`, or `share/` directories.

## Build, Test, and Development Commands

- `make` builds the four C binaries with GCC and `pkg-config` metadata for GTK4, gtk4-layer-shell, Wayland, and GIO.
- `make clean` removes locally built binaries.
- `PLUME_ROOT="$PWD" ./run-nested.sh` launches the working tree in a nested session for UI testing; run `make` first.
- `makepkg -si` builds and installs the Arch/CachyOS package. Note that `PKGBUILD` builds the tagged archive, not uncommitted working-tree files.
- `make DESTDIR=/tmp/plume-stage PREFIX=/usr install` stages an install without modifying the host system.

## Coding Style & Naming Conventions

Follow the existing C style: four-space indentation, opening braces on the same line, `snake_case` functions and variables, and GLib types where appropriate. Keep compiler output clean under `-Wall -Wextra`. Shell scripts target `/bin/sh`; use two-space indentation, quote expansions, and prefer uppercase names for exported environment variables. Preserve the existing naming families: `plume-*` executables and lowercase configuration paths. No formatter is configured, so keep edits consistent with nearby code.

## Testing Guidelines

There is currently no automated test framework or coverage threshold. At minimum, run `make clean && make`. For UI or configuration changes, exercise the affected launcher, dock, settings page, shortcut, or theme in the nested session. Test screen locking, login behavior, and hardware keys in a separate Plume session because nested Wayland cannot validate them reliably.

## Commit & Pull Request Guidelines

Recent history uses concise, imperative summaries, either descriptive Russian text or Conventional Commit forms such as `feat(settings): add search and notifications`. Keep each commit focused and use a scope when helpful. Pull requests should explain the user-visible change, list commands and manual checks performed, link related issues, and include screenshots for visual changes. Call out dependency or `PKGBUILD` changes explicitly.
