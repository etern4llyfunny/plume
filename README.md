# Plume

Рабочее окружение Wayland для [Ouvert Linux](https://github.com/etern4llyfunny/ouvert-linux).
Актуальная версия **0.4.3** (`rust/`, тег `v0.4.3-rust`) использует **Wayfire**,
собственную панель **`plume-panel`** на Rust/GTK4, Mako и 28 компонентов на Rust/GTK4
(плюс C++ плагин декоратора `plume-decor.cpp`). Подробности по Rust-сборке и тестам —
в [rust/README.md](rust/README.md).

Старые C/Python/shell-исходники в корне, а также `config/labwc/` и `config/waybar/`
пока сохранены в репозитории для истории и обратной совместимости; текущая сессия
из `rust/` их не использует.

## Сборка и установка (Arch Linux / CachyOS)

На хосте Arch Linux / CachyOS, от обычного пользователя:

```sh
cd rust && makepkg -si
```

Либо через готовый rolling-репозиторий `pacman-rust` — см. [rust/README.md](rust/README.md).
После установки выйди из текущей сессии и выбери **Plume** на экране входа.

## Проверка из рабочего каталога

На хосте, из корня репозитория:

```sh
make -C rust          # собрать все 28 программ и libplumedecor.so
make -C rust unit     # модульные тесты без графической сессии
make -C rust check    # модульные, UI-тесты во вложенном Wayfire и CLI-регрессии
make -C rust nested   # открыть вложенный Plume
```

Блокировку экрана, вход в систему и аппаратные клавиши проверяй в отдельной сессии Plume.

## Основные сочетания

Все сочетания можно менять вживую в **Настройках → Окна и рабочие столы**
(сохраняются в `~/.config/plume/keybindings.ini` и применяются к `wayfire.ini`):

| Действие | Клавиши по умолчанию |
| --- | --- |
| Лаунчер | Super+D |
| Терминал | Super+Enter |
| Файловый менеджер Plume | Super+E (вложенно: Ctrl+Alt+E) |
| Настройки | Super+I |
| Быстрые настройки | Super+A |
| Календарь и уведомления | Super+N |
| История буфера обмена | Super+V |
| Блокировка | Super+L |
| Скриншот экрана / области | Print / Shift+Print |
| Принудительно закрыть окно | Super+Shift+Q |
| Смена рабочего стола | Ctrl+Super+Left / Right |

Настройки пользователя хранятся в `~/.config/plume/`.

## Лицензия

GPL-3.0-or-later
