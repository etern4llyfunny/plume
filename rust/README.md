# Компоненты Plume на Rust (0.4.3)

В автономной сборке (`rust/`) на чистый Rust переписаны **все 28 исполняемых компонентов Plume** и общие модули (`ui`, `popup`, `notifications`, `history`, `startup`, `transfer`, `sound`, `mixer`, `brightness`, `network`, `bluetooth`, `display_settings`, `terminal`, `toplevel`, `panel`, `keybindings`, `runtime`, `json`):

- **19 графических компонентов**: `plume-panel`, `plume-launcher`, `plume-dock`, `plume-power`, `plume-calendar`, `plume-monitor`, `plume-screenshot-ui`, `plume-autostart`, `plume-clip`, `plume-desktop`, `plume-image`, `plume-text`, `plume-audio`, `plume-net`, `plume-control`, `plume-osd`, `plume-terminal`, `plume-files`, `plume-settings`.
- **9 системных и сессионных утилит**: `plume-session`, `plume-services`, `plume-apply-theme`, `plume-pinned`, `plume-ws`, `plume-kbd`, `plume-displays`, `plume-lock`, `plume-screenshot`, а также `plume-kill-window`.

Сборка `rust/` не компилирует ни одного `.c`-файла (системные библиотеки `gtk4`, `gtk4-layer-shell`, `libpulse-mainloop-glib`, `libnm`, `vte-2.91-gtk4`, `wayland-client` вызываются напрямую по FFI). Единственный обязательный не-Rust компонент — плагин декоратора окон `../plume-decor.cpp` (`libplumedecor.so`), которому требуется C++ ABI Wayfire.

Все команды выполняй **на хосте из корня репозитория**.

| Команда | Результат |
| --- | --- |
| `make -C rust` | Собирает все бинарники на Rust в `rust/target/release/` и плагин `rust/target/libplumedecor.so`. |
| `make -C rust install DESTDIR=/tmp/plume-rust PREFIX=/usr` | Устанавливает автономную Rust-сборку Plume в указанный префикс. |
| `make -C rust unit` | Выполняет модульные тесты библиотеки и всех бинарников без графической сессии. |
| `make -C rust check` | Выполняет модульные тесты, UI-проверки во вложенных сессиях Wayfire и CLI-регрессии (`displays`, `history`, `autostart`, `terminal`, `session`, `lock`, `screenshot`, `apply-theme`, `pinned`). |
| `make -C rust nested` | Открывает вложенный Plume целиком на бинарниках Rust. |
| `make -C rust bench-power` | Сравнивает память и задержку открытия меню питания в старой и Rust-сборках. |

## Автообновление через `sudo pacman -Syu`

После push тега вида `v*-rust` (например `v0.4.3-rust`) workflow [`.github/workflows/release-pacman.yml`](../.github/workflows/release-pacman.yml)
собирает пакет из `rust/`, запускает `make -C rust unit` и `tests/cli_regression.py`,
обновляет базу `plume.db` через `repo-add` и публикует их в rolling-релиз `pacman-rust` на GitHub.

Чтобы `sudo pacman -Syu` обновлял `plume` автоматически, добавь один раз
**на хосте** в `/etc/pacman.conf`:

```ini
[plume]
SigLevel = Optional TrustAll
Server = https://github.com/etern4llyfunny/plume/releases/download/pacman-rust
```

Затем выполни `sudo pacman -Syu`.

## Панель `plume-panel` (вместо Waybar)

[`src/panel_app/`](src/panel_app/) реализует нативную панель Plume на Rust/GTK4 + `gtk4-layer-shell`
без зависимости от Waybar и без генерации JSON/CSS:

- Общий с конструктором панели (`src/settings/panel_editor.rs`) генератор стилей `plume::panel::build_panel_css`
  и живое GTK4-превью в редакторе настроек (превью совпадает с реальной панелью).
- Посимвольная обрезка заголовков открытых окон (`plume::panel::truncate_chars`), без повреждения кириллицы.
- Прямые модули для рабочих столов (Wayfire IPC), открытых окон (`plume::toplevel`), часов (`strftime` + `LC_TIME`),
  управления медиа (`mpris` / `org.mpris.MediaPlayer2.*`, автоскрытие без активного плеера),
  ОЗУ, ЦП, температуры, диска, подсветки, батареи, звука (`plume::sound`), сети, раскладки, индикатора микрофона
  и системного трея (`org.kde.StatusNotifierWatcher` / `StatusNotifierItem` + `com.canonical.dbusmenu`).
- Живая перезагрузка при изменении `panel.ini`, `panel-custom.css`, `theme.ini`, `typography.ini`, `accessibility.ini`
  и сигналов `SIGUSR1` (рабочие столы/раскладка) / `SIGUSR2` (конфигурация/тема).

## Лаунчер и док

- [`src/bin/plume-launcher.rs`](src/bin/plume-launcher.rs) — поиск приложений с параметрами `[Search]` из `~/.config/plume/search.ini`, закрепление в доке и режим службы `--daemon`.
- [`src/dock/`](src/dock/) использует общий модуль [`src/toplevel.rs`](src/toplevel.rs) (`wlr-foreign-toplevel` на соединении GDK).
- В `panel.ini` и **Настройках → Внешний вид → Док** поддерживаются:
  - `dock_enabled` — включение и выключение дока;
  - `dock_position` — независимое положение (`opposite`, `top`, `bottom`, `left`, `right`);
  - `dock_autohide` — автоскрытие с полосой-триггером у края экрана;
  - `dock_icon_size` — размер иконок (`24..=64 px`) с динамическим размером плитки;
  - `dock_opacity` — непрозрачность дока (`20..=100 %`);
  - `taskbar_only_when_dock_hidden` — показ открытых окон на `plume-panel` только когда док скрыт (синхронизируется через `$PLUME_RUNTIME/dock-state`).

## Горячие клавиши

[`src/keybindings.rs`](src/keybindings.rs) описывает редактируемые сочетания `[command]`, `[core]`, `[scale]`,
`[expo]`, `[wm-actions]` (включая `toggle_always_on_top`), `[grid]` (половины и четверти экрана) и `[vswitch]`. В **Настройках → Окна и рабочие столы** можно
переназначать комбинации, выбирать анимацию сетки (`crossfade` / `none`), видеть конфликты и сбрасывать сочетания по одному или все сразу; изменения сохраняются
в `~/.config/plume/keybindings.ini` и применяются к `wayfire.ini` на лету через `plume-apply-theme --keybindings`.

## Темы, профили и уведомления

- Поддерживаются четыре режима темы (`theme.ini`): `light`, `dark`, `purple` («Фиолетовая» с обоями `assets/flight-purple.png` и профилем `Amethyst`) и `custom` (генератор полной палитры из одного цвета `tint=#rrggbb` в [`src/palette.rs`](src/palette.rs)).
- Профили в `~/.config/plume/themes/` теперь сохраняют и восстанавливают тему, обои, логотип, секцию `[panel]` (стиль панели, док, лаунчер, всплывающие окна) и `[windows]` (форма, скругление, прозрачность); старые плоские профили остаются совместимыми.
- В **Настройках → Уведомления** добавлены параметры оформления баннеров `mako` (`anchor`, `opacity`, `radius`, `timeout_secs` в `~/.config/plume/notifications.ini`).
- В `plume-control` плитка темы циклически переключает `light → dark → purple`, а в нижней панели добавлена кнопка «Док».
- В `plume-clip` ([`src/history.rs`](src/history.rs)) можно закреплять записи: закреплённые держатся сверху и не удаляются общей очисткой.
- В `plume-desktop` ([`src/wallpaper.rs`](src/wallpaper.rs), [`src/settings/wallpaper_editor.rs`](src/settings/wallpaper_editor.rs)) добавлены живые обои на `ffmpeg`/`ffprobe`: видеоформаты (`mp4`, `mkv`, `webm`, `mov`, `avi`, `wmv`, `flv`, `ogv`, `ts` и др.), `gif`, `apng`, анимированный `webp`, расширенные фотоформаты, пресеты эффектов, цветокоррекция, масштаб/позиция/поворот, звук, умная пауза, плейлист и постер для `plume-lock`.

## Остальные компоненты

- [`src/bin/plume-power.rs`](src/bin/plume-power.rs) — меню питания (D-Bus служба `--daemon`, подтверждение выхода/перезагрузки/выключения).
- [`src/bin/plume-calendar.rs`](src/bin/plume-calendar.rs) — календарь, уведомления и режим «Не беспокоить» поверх [`src/notifications.rs`](src/notifications.rs).
- [`src/monitor/`](src/monitor/) — системный монитор с `pidfd` через `rustix`.
- [`src/bin/plume-screenshot-ui.rs`](src/bin/plume-screenshot-ui.rs) и [`src/bin/plume-screenshot.rs`](src/bin/plume-screenshot.rs) — меню и утилита снимков экрана.
- [`src/bin/plume-autostart.rs`](src/bin/plume-autostart.rs), [`src/bin/plume-clip.rs`](src/bin/plume-clip.rs), [`src/bin/plume-desktop.rs`](src/bin/plume-desktop.rs) — автозапуск, буфер обмена, обои и значки рабочего стола.
- [`src/bin/plume-image.rs`](src/bin/plume-image.rs), [`src/bin/plume-text.rs`](src/bin/plume-text.rs), [`src/bin/plume-terminal.rs`](src/bin/plume-terminal.rs) — просмотр изображений, текстовый редактор и терминал (VTE4).
- [`src/bin/plume-audio.rs`](src/bin/plume-audio.rs), [`src/bin/plume-net.rs`](src/bin/plume-net.rs), [`src/bin/plume-control.rs`](src/bin/plume-control.rs), [`src/bin/plume-osd.rs`](src/bin/plume-osd.rs) — звук (`src/sound.rs` / `src/mixer.rs`), сеть (`src/network.rs` / `src/bluetooth.rs`), яркость (`src/brightness.rs`) и OSD.
- [`src/files/`](src/files/) и [`src/settings/`](src/settings/) — файловый менеджер (`src/transfer.rs`) и центр настроек (`src/display_settings.rs`, `panel_editor.rs`, `shape_editor.rs`).
