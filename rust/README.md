# Компоненты Plume на Rust

В автономной Rust-сборке (`rust/`) на чистый Rust переписаны **все 27 исполняемых компонентов Plume** и все общие модули (`ui`, `popup`, `notifications`, `history`, `startup`, `transfer`, `sound`, `mixer`, `brightness`, `network`, `bluetooth`, `display_settings`, `terminal`, `dock/toplevel`, `runtime`, `json`):
- **18 графических компонентов**: `plume-launcher`, `plume-dock`, `plume-power`, `plume-calendar`, `plume-monitor`, `plume-screenshot-ui`, `plume-autostart`, `plume-clip`, `plume-desktop`, `plume-image`, `plume-text`, `plume-audio`, `plume-net`, `plume-control`, `plume-osd`, `plume-terminal`, `plume-files`, `plume-settings`.
- **9 системных и сессионных утилит** (бывшие Python и shell): `plume-session`, `plume-services`, `plume-apply-theme`, `plume-pinned`, `plume-ws`, `plume-kbd`, `plume-displays`, `plume-lock`, `plume-screenshot`.

Сборка `rust/` не компилирует ни одного `.c`-файла (системные библиотеки `gtk4`, `gtk4-layer-shell`, `libpulse-mainloop-glib`, `libnm`, `vte-2.91-gtk4`, `wayland-client` вызываются напрямую по FFI). Единственный обязательный не-Rust компонент — плагин декоратора окон `../plume-decor.cpp` (`libplumedecor.so`), которому требуется C++ ABI Wayfire. Не-Rust версия в корне репозитория сохранена полностью без изменений.

Для сборки нужны зависимости Plume, включая Wayland, gtk4-layer-shell, `libpulse-mainloop-glib`, `libnm`, `vte-2.91-gtk4`, `libpcre2-8`, Wayfire headers, GTK 4.12+, Rust 1.92+ и Cargo.

Все команды выполняй **на хосте из корня репозитория**.

| Команда | Результат |
| --- | --- |
| `make -C rust` | Собирает все 27 программ на Rust в `rust/target/release/` и плагин `rust/target/libplumedecor.so`. |
| `make -C rust install DESTDIR=/tmp/plume-rust PREFIX=/usr` | Устанавливает полную автономную Rust-сборку Plume в указанный префикс без C/Python/shell-бинарников. |
| `make -C rust unit` | Выполняет модульные тесты библиотек и всех бинарников без графической сессии. |
| `make -C rust check` | Выполняет модульные тесты, все UI-проверки во вложенных сессиях Wayfire и регрессионные CLI-тесты (`displays`, `history`, `autostart`, `terminal`, `session`, `lock`, `screenshot`, `apply-theme`, `pinned`). |
| `make -C rust nested` | Открывает вложенный Plume целиком на 27 бинарниках Rust. |
| `make -C rust bench-power` | Сравнивает память и задержку открытия меню питания в версиях на C и Rust. |

## Автообновление через `sudo pacman -Syu`

После push тега вида `v*-rust` workflow [`.github/workflows/release-pacman.yml`](../.github/workflows/release-pacman.yml)
собирает пакет из `rust/`, обновляет базу `plume.db` через `repo-add` и публикует
их в rolling-релиз `pacman-rust` на GitHub.

Чтобы `sudo pacman -Syu` обновлял `plume` автоматически, добавь один раз
**на хосте** в `/etc/pacman.conf`:

```ini
[plume]
SigLevel = Optional TrustAll
Server = https://github.com/etern4llyfunny/plume/releases/download/pacman-rust
```

Затем выполни `sudo pacman -Syu`.

Команды `check`, `nested` и `bench-power` используют временные каталоги для запуска
сеансов. После выхода они удаляются. Установка в систему и права администратора не нужны.

## Лаунчер и док

Во вложенном Plume нажми Super+D или выполни `plume-launcher`. Введи
название или ключевые слова, выбери результат стрелками и нажми Enter.
В [лаунчере](src/bin/plume-launcher.rs) поиск по описаниям и командам
учитывает параметры `[Search]` в `~/.config/plume/search.ini`.
Escape, повторный вызов или клик по фону закрывают окно. Служба
`plume-launcher --daemon` загружает GTK и список приложений при первом показе.

Звёздочка у приложения закрепляет его в доке. Лаунчер и док следят за
изменениями `~/.config/plume/pinned` через [общий модуль](src/desktop.rs).
Клик по значку в доке запускает приложение, активирует окно или сворачивает
его. Правый клик открывает меню действий. Док располагается напротив панели
и скрывается, когда нет ни закреплённых приложений, ни открытых окон.

В [коде дока](src/dock/) Rust обрабатывает события окон, сопоставляет их
с приложениями и обновляет интерфейс. [Обёртка на C](src/dock/toplevel.c)
связывает модуль с протоколом `wlr-foreign-toplevel` через текущее соединение
GDK. [Совместные тесты](tests/shell_ui.py) используют виртуальный экран
Wayfire и временный каталог с настройками.

## Меню питания

Во вложенном Plume нажми кнопку питания в Waybar или выполни `plume-power`.
Повторный вызов и клик по фону закрывают меню. Для выхода, перезагрузки
и выключения нажми ту же кнопку дважды за шесть секунд. Escape сначала
отменяет подтверждение, затем закрывает меню. Во вложенном сеансе доступны
только блокировка и выход из Plume.

При входе в сеанс [`plume-power --daemon`](src/bin/plume-power.rs) принимает
вызовы через D-Bus. Подключение к дисплею, загрузка темы и создание окна
отложены до первого открытия. Это экономит память до первого вызова меню,
но может увеличить время его первого показа. После закрытия GTK остаётся
загруженным. [Тесты меню](tests/power_ui.py) используют отдельную шину D-Bus
и подменяют команды питания, блокировки, выхода и уведомлений заглушками.

Для сравнения запускай `bench-power` на хосте без других вложенных сеансов.
[Скрипт](tests/bench_power.py) чередует две сборки, различающиеся только
файлом `plume-power`. Он выводит медианы за шесть пар сеансов Wayfire
с виртуальным экраном и программным рендерингом. PSS учитывает долю общей
памяти процесса. Строки «Сеанс» суммируют PSS дерева процессов вложенного
Plume и не включают остальную ОС. Задержка измеряется от запуска команды
до появления окна в списке Wayfire, по одному первому и семи повторным
открытиям в каждом сеансе.

## Календарь

Во вложенном Plume нажми Super+N, кликни по часам в Waybar или выполни
`plume-calendar`. Повторный запуск, Escape и клик по фону закрывают окно.
Кнопка «Сегодня» возвращает к текущей дате. При ширине экрана меньше
800 логических пикселей календарь и уведомления открываются на разных вкладках.

Окно, часы и выбор даты реализованы в
[`src/bin/plume-calendar.rs`](src/bin/plume-calendar.rs).
Календарь и настройки используют общие виджеты из
[`plume-notifications.c`](../plume-notifications.c) для работы с Mako.
Тесты проверяют историю уведомлений и режим «Не беспокоить»
в отдельной сессии D-Bus.

## Системный монитор

Нажми Ctrl+Shift+Esc во вложенном Plume или выполни там `plume-monitor`.
Клик по индикатору ОЗУ в Waybar запускает `plume-monitor --memory`.
Если окно уже открыто, команда переключает сортировку на убывание расхода памяти.

В [`src/monitor/`](src/monitor/) сбор данных из `/proc` вынесен в фоновую задачу.
Интервал обновления составляет 1,5 секунды, график хранит 90 секунд истории.
Для завершения процесса монитор использует `pidfd` через `rustix`. Он проверяет
владельца, имя и время запуска процесса перед показом диалога и после подтверждения.
Модульный тест отправляет SIGTERM только своему дочернему процессу `sleep`.

## Меню снимков

Если хост перехватывает Print, открой терминал внутри вложенного Plume
и выполни там `plume-screenshot-ui`.

Повторное нажатие Print отменяет отложенный снимок и возвращает меню.
Escape и клик по фону закрывают его. Комбинация Shift+Print по-прежнему
запускает выбор области напрямую.

Кнопки, таймер и обработка действий находятся в
[`src/bin/plume-screenshot-ui.rs`](src/bin/plume-screenshot-ui.rs).
Модуль [`src/lib.rs`](src/lib.rs) связывает GTK4 с общими функциями
`plume-ui.c` и `plume-popup.c`. Захват экрана и сохранение PNG выполняет
существующий скрипт `plume-screenshot`.

## Автозапуск, буфер обмена и рабочий стол

- [`src/bin/plume-autostart.rs`](src/bin/plume-autostart.rs) вызывает общий с
  `plume-settings.c` модуль [`plume-startup.c`](../plume-startup.c) через
  [`src/bridge.c`](src/bridge.c), поддерживает `--dry-run` и пропускает запуск
  при `PLUME_NESTED=1`.
- [`src/bin/plume-clip.rs`](src/bin/plume-clip.rs) реализует окно истории
  буфера обмена (Super+V) и режимы `--store`/`--store-image` поверх
  [`src/history.rs`](src/history.rs) и [`plume-history.c`](../plume-history.c).
  Тесты [`tests/clip_ui.py`](tests/clip_ui.py) проверяют поиск, копирование
  текста и PNG, закрытие по фону и двухшаговую очистку истории.
- [`src/bin/plume-desktop.rs`](src/bin/plume-desktop.rs) рисует обои и значки
  рабочего стола на фоновом слое Wayland для каждого монитора, следит за
  `wallpaper`, `theme.ini`, `panel.ini` и `desktop.ini` и показывает меню по
  правому клику. Тесты [`tests/desktop_ui.py`](tests/desktop_ui.py) проверяют
  живую смену обоев, значки, меню и подключение второго виртуального экрана.

## Просмотр изображений и текстовый редактор

- [`src/bin/plume-image.rs`](src/bin/plume-image.rs) открывает изображения с
  асинхронным декодированием, навигацией по папке, масштабированием, поворотом
  на 90° по часовой стрелке через `TextureDownloader` и установкой фона через
  `plume_set_wallpaper`.
- [`src/bin/plume-text.rs`](src/bin/plume-text.rs) поддерживает вкладки,
  проверку UTF-8, сохранение с проверкой ETag, подтверждение закрытия
  несохранённых вкладок и поиск с заменой (включая русскую раскладку).
- Тесты [`tests/apps_ui.py`](tests/apps_ui.py) проверяют навигацию, поворот,
  масштабирование, полный экран, битый файл, поиск, замену, отмену закрытия и
  сохранение документа во вложенном Wayfire.

## Звук, сеть, быстрые настройки и OSD

- [`src/bin/plume-audio.rs`](src/bin/plume-audio.rs),
  [`src/bin/plume-net.rs`](src/bin/plume-net.rs) и
  [`src/bin/plume-control.rs`](src/bin/plume-control.rs) используют общие с
  `plume-settings.c` виджеты из `plume-mixer.c`, `plume-brightness.c`,
  `plume-network.c` и `plume-bluetooth.c`. Опросы `nmcli`, `bluetoothctl`,
  `makoctl` и `brightnessctl` в `plume-control` и `plume-osd` идут через
  `plume::query` с таймаутом 5 секунд.
- [`src/bin/plume-osd.rs`](src/bin/plume-osd.rs) обрабатывает очередь команд
  `volume`, `mic`, `brightness` и `caps` поверх безопасной обёртки
  [`src/sound.rs`](src/sound.rs) и прозрачного для ввода слоя из `src/bridge.c`.
- Тесты [`tests/status_ui.py`](tests/status_ui.py) проверяют окна звука, сети и
  быстрых настроек, а также `plume-osd` с заглушками `nmcli`, `bluetoothctl`,
  `makoctl` и `brightnessctl`.

## Терминал

- [`src/bin/plume-terminal.rs`](src/bin/plume-terminal.rs) использует общие с
  C-сборкой модули [`plume-terminal-settings.c`](../plume-terminal-settings.c)
  и [`plume-terminal-input.c`](../plume-terminal-input.c) через
  [`src/terminal.c`](src/terminal.c) и [`src/terminal.rs`](src/terminal.rs).
- Параметры командной строки разбираются и проверяются до подключения к
  дисплею; регрессионные тесты `tests/test_terminal.py` и сценарии терминала
  из `tests/nested.py` запускаются против Rust-версии внутри `make -C rust check`.

## Файлы и настройки

- [`src/files/`](src/files/) реализует `plume-files` (`org.plume.Files`):
  вкладки, боковую панель с местами/закладками/устройствами, режимы списка,
  значков и компактный, сортировку, поиск, миниатюры изображений в фоне,
  архивы ZIP/TAR.GZ, свойства, «Открыть с помощью…», корзину и передачу файлов
  поверх общего модуля [`plume-transfer.c`](../plume-transfer.c).
- [`src/settings/`](src/settings/) реализует `plume-settings`
  (`org.ouvert.plume.settings`) со всеми 19 разделами, ленивой загрузкой
  страниц, поиском, компактным режимом, `--page`/`-p`, профилями тем и
  повторным использованием `plume-display-settings.c`, `plume-notifications.c`,
  `plume-startup.c`, `plume-network.c`, `plume-bluetooth.c`, `plume-mixer.c`.
- Тесты [`tests/files_ui.py`](tests/files_ui.py) и
  [`tests/settings_ui.py`](tests/settings_ui.py) проверяют оба приложения во
  вложенном Wayfire; сценарии файлов и настроек из `tests/nested.py` также
  используют Rust-сборку.
