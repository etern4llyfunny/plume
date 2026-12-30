use super::{FileTab, model::is_directory};
use gtk::{gdk, gio, glib, prelude::*};

pub fn selection_menu(tab: &FileTab, selection: &gtk::Bitset, trash: bool) -> gio::Menu {
    let menu = gio::Menu::new();
    let single = selection.size() == 1;
    if trash {
        menu.append(Some("Восстановить"), Some("app.restore"));
        menu.append(Some("Удалить навсегда…"), Some("app.delete"));
        menu.append(Some("Свойства"), Some("app.properties"));
        return menu;
    }
    let info = single
        .then(|| {
            tab.sorted
                .item(selection.minimum())
                .and_downcast::<gio::FileInfo>()
        })
        .flatten();
    let folder = info.as_ref().is_some_and(is_directory);

    let open = gio::Menu::new();
    open.append(Some("Открыть"), Some("app.open"));
    if folder {
        open.append(Some("Открыть в новой вкладке"), Some("app.open-new-tab"));
        if tab.location.borrow().is_native() {
            open.append(Some("Открыть в терминале"), Some("app.terminal-selected"));
        }
    } else if single {
        open.append(Some("Открыть с помощью…"), Some("app.open-with"));
    }
    menu.append_section(None, &open);

    let edit = gio::Menu::new();
    edit.append(Some("Скопировать"), Some("app.copy"));
    edit.append(Some("Вырезать"), Some("app.cut"));
    edit.append(
        Some(if single {
            "Скопировать путь"
        } else {
            "Скопировать пути"
        }),
        Some("app.copy-path"),
    );
    if single {
        edit.append(Some("Переименовать"), Some("app.rename"));
    }
    edit.append(Some("Создать копию"), Some("app.duplicate"));
    menu.append_section(None, &edit);

    if tab.location.borrow().is_native() {
        let archive = gio::Menu::new();
        archive.append(Some("Создать ZIP"), Some("app.archive"));
        archive.append(Some("Создать TAR.GZ"), Some("app.archive-tar"));
        let has_non_dir = selection.size() > 0 && {
            let mut found = false;
            if let Some((it, first)) = gtk::BitsetIter::init_first(selection) {
                if tab
                    .sorted
                    .item(first)
                    .and_downcast::<gio::FileInfo>()
                    .is_some_and(|i| i.file_type() != gio::FileType::Directory)
                {
                    found = true;
                } else {
                    for pos in it {
                        if tab
                            .sorted
                            .item(pos)
                            .and_downcast::<gio::FileInfo>()
                            .is_some_and(|i| i.file_type() != gio::FileType::Directory)
                        {
                            found = true;
                            break;
                        }
                    }
                }
            }
            found
        };
        if !folder && has_non_dir {
            archive.append(Some("Распаковать сюда"), Some("app.extract"));
        }
        menu.append_submenu(Some("Архив"), &archive);
    }

    let actions = gio::Menu::new();
    actions.append(Some("В корзину"), Some("app.trash"));
    actions.append(Some("Удалить навсегда…"), Some("app.delete"));
    actions.append(Some("Свойства"), Some("app.properties"));
    menu.append_section(None, &actions);
    menu
}

pub fn create_menu(tab: &FileTab, header: bool) -> gio::Menu {
    let location = tab.location.borrow().clone();
    let trash = location.has_uri_scheme("trash");
    let selection = tab.selection.selection();
    let items = (!selection.is_empty()).then(|| selection_menu(tab, &selection, trash));
    if !header
        && let Some(items) = items
    {
        return items;
    }

    let menu = gio::Menu::new();
    let section = gio::Menu::new();
    let views = gio::Menu::new();
    views.append(Some("Значки"), Some("app.view::icons"));
    views.append(Some("Список"), Some("app.view::list"));
    views.append(Some("Компактный"), Some("app.view::compact"));
    section.append_submenu(Some("Вид"), &views);

    let sorting = gio::Menu::new();
    sorting.append(Some("По имени"), Some("app.sort::name"));
    sorting.append(Some("По размеру"), Some("app.sort::size"));
    sorting.append(Some("По типу"), Some("app.sort::type"));
    sorting.append(Some("По дате изменения"), Some("app.sort::modified"));
    sorting.append(Some("По убыванию"), Some("app.descending"));
    sorting.append(Some("Сначала папки"), Some("app.folders-first"));
    section.append_submenu(Some("Упорядочить"), &sorting);

    let zoom = gio::Menu::new();
    zoom.append(Some("Увеличить значки"), Some("app.zoom-in"));
    zoom.append(Some("Уменьшить значки"), Some("app.zoom-out"));
    zoom.append(Some("Обычный размер"), Some("app.zoom-reset"));
    section.append_submenu(Some("Масштаб"), &zoom);
    menu.append_section(None, &section);

    let middle = gio::Menu::new();
    if let Some(items) = items {
        middle.append_submenu(Some("Выбранные файлы"), &items);
    }
    if header {
        middle.append(Some("Новая вкладка"), Some("app.new-tab"));
    }
    if trash {
        middle.append(Some("Очистить корзину…"), Some("app.empty-trash"));
    } else {
        middle.append(Some("Новая папка"), Some("app.new-folder"));
        middle.append(Some("Вставить"), Some("app.paste"));
        if !header {
            middle.append(Some("Скопировать путь"), Some("app.copy-path"));
        }
    }
    menu.append_section(None, &middle);

    let bottom = gio::Menu::new();
    bottom.append(
        Some(if tab.show_hidden.get() {
            "Скрыть скрытые файлы"
        } else {
            "Показать скрытые файлы"
        }),
        Some("app.hidden"),
    );
    let network = location.has_uri_scheme("network");
    if !trash && !network {
        bottom.append(Some("Добавить/убрать закладку"), Some("app.bookmark"));
    }
    if location.is_native() {
        bottom.append(Some("Открыть терминал здесь"), Some("app.terminal"));
    }
    bottom.append(Some("Обновить"), Some("app.refresh"));
    menu.append_section(None, &bottom);
    menu
}

pub fn open_context_menu(view: &gtk::Widget, tab: &FileTab, x: f64, y: f64) {
    let mut slot = tab.context_popovers.borrow_mut();
    if let Some(previous) = slot.remove(view)
        && previous.parent().is_some()
    {
        previous.unparent();
    }
    let model = create_menu(tab, false);
    let popover = gtk::PopoverMenu::from_model(Some(&model));
    popover.add_css_class("pf-menu");
    popover.set_has_arrow(false);
    popover.set_parent(view);
    popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    slot.insert(view.clone(), popover.clone());
    drop(slot);
    // GTK computes section separators in an idle handler before measurement.
    glib::idle_add_local_once(move || {
        if popover.parent().is_some_and(|p| p.is_mapped()) {
            popover.popup();
        }
    });
}
