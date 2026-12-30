use super::{
    FileApp, FileTab,
    menus::open_context_menu,
    model::{JobKind, format_modified, is_directory},
    ops::start_job,
};
use gtk::{Align, gdk, gio, glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::{Rc, Weak},
};

const MAX_CONCURRENT_THUMBS: usize = 4;

struct ThumbJob {
    app: Weak<FileApp>,
    image: glib::WeakRef<gtk::Image>,
    token: u64,
    key: String,
    path: String,
}

thread_local! {
    static THUMB_QUEUE: RefCell<VecDeque<ThumbJob>> = const { RefCell::new(VecDeque::new()) };
    static THUMB_ACTIVE: Cell<usize> = const { Cell::new(0) };
}

fn pump_thumb_queue() {
    while THUMB_ACTIVE.with(|a| a.get() < MAX_CONCURRENT_THUMBS) {
        let next = THUMB_QUEUE.with(|q| q.borrow_mut().pop_front());
        let Some(job) = next else {
            break;
        };
        let (Some(app), Some(image)) = (job.app.upgrade(), job.image.upgrade()) else {
            continue;
        };
        if app.thumb_tokens.borrow().get(&image).copied() != Some(job.token) {
            continue;
        }
        if let Some(texture) = app.thumb_cache.borrow().get(&job.key).cloned() {
            image.set_paintable(Some(&texture));
            continue;
        }
        drop(app);
        drop(image);
        THUMB_ACTIVE.with(|a| a.set(a.get() + 1));
        glib::spawn_future_local(async move {
            let path_str = job.path;
            let texture = gio::spawn_blocking(move || plume::thumbnail_texture(&path_str, 144))
                .await
                .ok()
                .flatten();
            if let (Some(app), Some(image), Some(texture)) =
                (job.app.upgrade(), job.image.upgrade(), texture)
                && app.thumb_tokens.borrow().get(&image).copied() == Some(job.token)
            {
                image.set_paintable(Some(&texture));
                let mut cache = app.thumb_cache.borrow_mut();
                if cache.len() >= 192
                    && let Some(first_key) = cache.keys().next().cloned()
                {
                    cache.remove(&first_key);
                }
                cache.insert(job.key, texture);
            }
            THUMB_ACTIVE.with(|a| a.set(a.get().saturating_sub(1)));
            pump_thumb_queue();
        });
    }
}

fn clear_thumb_token(tab: &Rc<FileTab>, container: &gtk::Widget) {
    if let Some(icon) = container.first_child().and_downcast::<gtk::Image>()
        && let Some(app) = tab.app.upgrade()
    {
        app.thumb_tokens.borrow_mut().remove(&icon);
    }
}

fn attach_drag(row: &gtk::Widget, item: &gtk::ListItem, tab: &Rc<FileTab>) {
    let drag = gtk::DragSource::new();
    drag.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
    drag.connect_prepare(glib::clone!(
        #[weak]
        tab,
        #[weak]
        item,
        #[upgrade_or]
        None,
        move |_, _, _| {
            let info = item.item().and_downcast::<gio::FileInfo>()?;
            let pos = item.position();
            let mut files = if tab.selection.is_selected(pos) {
                tab.selected_files()
            } else {
                Vec::new()
            };
            if files.is_empty() {
                files.push(tab.location.borrow().child(info.name()));
            }
            let file_list = gdk::FileList::from_array(&files);
            Some(gdk::ContentProvider::for_value(&file_list.to_value()))
        }
    ));
    row.add_controller(drag);
}

pub fn add_drop_target(widget: &impl IsA<gtk::Widget>, tab: &Rc<FileTab>) {
    let target = gtk::DropTarget::new(
        gdk::FileList::static_type(),
        gdk::DragAction::COPY | gdk::DragAction::MOVE,
    );
    let chosen_action = std::rc::Rc::new(std::cell::Cell::new(gdk::DragAction::COPY));
    let action_motion = chosen_action.clone();
    target.connect_motion(move |target, _, _| {
        let action = target
            .current_drop()
            .map(|drop| {
                let actions = drop.actions();
                if actions.contains(gdk::DragAction::MOVE)
                    && !actions.contains(gdk::DragAction::COPY)
                {
                    gdk::DragAction::MOVE
                } else if actions.contains(gdk::DragAction::COPY)
                    && !actions.contains(gdk::DragAction::MOVE)
                {
                    gdk::DragAction::COPY
                } else {
                    let mods = drop.device().modifier_state();
                    if mods.contains(gdk::ModifierType::SHIFT_MASK) {
                        gdk::DragAction::MOVE
                    } else {
                        gdk::DragAction::COPY
                    }
                }
            })
            .unwrap_or(gdk::DragAction::COPY);
        action_motion.set(action);
        action
    });
    let action_leave = chosen_action.clone();
    target.connect_leave(move |_| {
        action_leave.set(gdk::DragAction::COPY);
    });
    target.connect_drop(glib::clone!(
        #[weak]
        tab,
        #[upgrade_or]
        false,
        move |target, value, _, _| {
            let Ok(file_list) = value.get::<gdk::FileList>() else {
                return false;
            };
            let destination = tab.location.borrow().clone();
            let files: Vec<gio::File> = file_list
                .files()
                .into_iter()
                .filter(|f| {
                    f.parent().is_none_or(|p| {
                        if p.equal(&destination) {
                            return false;
                        }
                        if p.is_native()
                            && destination.is_native()
                            && let (Some(pp), Some(dp)) = (p.path(), destination.path())
                            && let (Ok(pc), Ok(dc)) = (std::fs::canonicalize(pp), std::fs::canonicalize(dp))
                        {
                            return pc != dc;
                        }
                        true
                    })
                })
                .collect();
            if files.is_empty() {
                return false;
            }
            let is_move = chosen_action.replace(gdk::DragAction::COPY) == gdk::DragAction::MOVE
                || target
                    .current_drop()
                    .is_some_and(|drop| {
                        let a = drop.actions();
                        a.contains(gdk::DragAction::MOVE) && !a.contains(gdk::DragAction::COPY)
                    });
            let Some(app) = tab.app.upgrade() else {
                return false;
            };
            start_job(
                &app,
                if is_move {
                    JobKind::Move
                } else {
                    JobKind::Copy
                },
                files,
                Some(destination),
                None,
            );
            true
        }
    ));
    widget.add_controller(target);
}

pub fn add_context_menu(view: &impl IsA<gtk::Widget>, tab: &Rc<FileTab>) {
    let widget = view.as_ref();
    widget.connect_unmap(glib::clone!(
        #[weak]
        tab,
        move |view| {
            if let Some(popover) = tab.context_popovers.borrow_mut().remove(view)
                && popover.parent().is_some()
            {
                popover.unparent();
            }
        }
    ));
    let gesture = gtk::GestureClick::new();
    gesture.set_button(gdk::BUTTON_SECONDARY);
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    gesture.connect_pressed(glib::clone!(
        #[weak]
        tab,
        move |gesture, presses, x, y| {
            if presses != 1 {
                return;
            }
            let Some(view) = gesture.widget() else { return };
            let target = view.pick(x, y, gtk::PickFlags::DEFAULT);
            let mut cursor = target;
            let mut found_pos = None;
            while let Some(widget) = cursor {
                if widget == view {
                    break;
                }
                if widget.is::<gtk::Popover>() {
                    return;
                }
                if let Some(weak_item) = tab.item_positions.borrow().get(&widget)
                    && let Some(list_item) = weak_item.upgrade()
                {
                    let pos = list_item.position();
                    if pos != gtk::INVALID_LIST_POSITION {
                        found_pos = Some(pos);
                        break;
                    }
                }
                cursor = widget.parent();
            }
            match found_pos {
                None => {
                    tab.selection.unselect_all();
                }
                Some(pos) => {
                    if !tab.selection.is_selected(pos) {
                        tab.selection.select_item(pos, true);
                    }
                }
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            open_context_menu(&view, &tab, x, y);
        }
    ));
    widget.add_controller(gesture);

    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        tab,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, key, _, mods| {
            let open = key == gdk::Key::Menu
                || (key == gdk::Key::F10 && mods.contains(gdk::ModifierType::SHIFT_MASK));
            if !open {
                return glib::Propagation::Proceed;
            }
            if let Some(view) = controller.widget() {
                open_context_menu(
                    &view,
                    &tab,
                    view.width() as f64 / 2.0,
                    view.height() as f64 / 2.0,
                );
            }
            glib::Propagation::Stop
        }
    ));
    widget.add_controller(keys);
}

fn load_scaled_thumb(tab: &Rc<FileTab>, image: &gtk::Image, info: &gio::FileInfo) {
    let Some(app) = tab.app.upgrade() else {
        return;
    };
    let token = app.next_thumb_token();
    app.thumb_tokens.borrow_mut().insert(image.clone(), token);
    image.set_from_gicon(&info.icon().unwrap_or_else(|| gio::ThemedIcon::new("text-x-generic").upcast()));
    let Some(ctype) = info.content_type() else {
        return;
    };
    if !ctype.starts_with("image/")
        || ctype == "image/svg+xml"
        || info.file_type() != gio::FileType::Regular
        || info.size() > 25 * 1024 * 1024
    {
        return;
    }
    let file = tab.location.borrow().child(info.name());
    let Some(path) = file.path() else { return };
    let key = format!(
        "{}.{}:{}:{}",
        info.attribute_uint64("time::modified"),
        info.attribute_uint32("time::modified-usec"),
        info.size(),
        path.to_string_lossy()
    );
    if let Some(texture) = app.thumb_cache.borrow().get(&key).cloned() {
        image.set_paintable(Some(&texture));
        return;
    }
    THUMB_QUEUE.with(|q| {
        let mut queue = q.borrow_mut();
        if queue.len() > 256 {
            queue.pop_front();
        }
        queue.push_back(ThumbJob {
            app: Rc::downgrade(&app),
            image: image.downgrade(),
            token,
            key,
            path: path.to_string_lossy().into_owned(),
        });
    });
    pump_thumb_queue();
}

pub fn list_factory(tab: &Rc<FileTab>, date_head: &gtk::Button) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let date_head = date_head.clone();
    factory.connect_setup(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.add_css_class("pf-file-row");
            let icon = gtk::Image::new();
            icon.set_pixel_size(24);
            icon.add_css_class("pf-file-icon");
            let name = gtk::Label::new(None);
            name.set_xalign(0.0);
            name.set_ellipsize(pango::EllipsizeMode::Middle);
            show_truncated_name(&name);
            name.set_hexpand(true);
            let size = gtk::Label::new(None);
            size.set_xalign(1.0);
            size.set_size_request(104, -1);
            size.add_css_class("pf-detail");
            let modified = gtk::Label::new(None);
            modified.set_xalign(1.0);
            modified.set_size_request(152, -1);
            modified.add_css_class("pf-detail");
            date_head
                .bind_property("visible", &modified, "visible")
                .sync_create()
                .build();
            row.append(&icon);
            row.append(&name);
            row.append(&size);
            row.append(&modified);
            attach_drag(row.upcast_ref(), item, &tab);
            item.set_child(Some(&row));
        }
    ));
    factory.connect_bind(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(row) = item.child().and_downcast::<gtk::Box>() else {
                return;
            };
            let Some(info) = item.item().and_downcast::<gio::FileInfo>() else {
                return;
            };
            let weak_item = glib::WeakRef::new();
            weak_item.set(Some(item));
            tab.item_positions
                .borrow_mut()
                .insert(row.clone().upcast(), weak_item);
            let icon = row.first_child().and_downcast::<gtk::Image>().unwrap();
            let name = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
            let size = name.next_sibling().and_downcast::<gtk::Label>().unwrap();
            let modified = size.next_sibling().and_downcast::<gtk::Label>().unwrap();
            load_scaled_thumb(&tab, &icon, &info);
            let display = info.display_name();
            name.set_text(&display);
            size.set_text(&if is_directory(&info) {
                glib::GString::from("—")
            } else {
                glib::format_size(info.size().max(0) as u64)
            });
            modified.set_text(&format_modified(&info));
        }
    ));
    factory.connect_unbind(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            if let Some(row) = obj
                .downcast_ref::<gtk::ListItem>()
                .and_then(gtk::ListItem::child)
            {
                clear_thumb_token(&tab, &row);
                tab.item_positions.borrow_mut().remove(&row);
            }
        }
    ));
    factory
}

pub fn grid_factory(tab: &Rc<FileTab>, app: &Rc<FileApp>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let app_weak = Rc::downgrade(app);
    factory.connect_setup(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let size = app_weak.upgrade().map_or(64, |a| a.icon_size.get());
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 8);
            cell.add_css_class("pf-grid-item");
            cell.set_size_request(size + 72, size + 60);
            let icon = gtk::Image::new();
            icon.add_css_class("pf-scaled-icon");
            icon.set_pixel_size(size);
            let name = gtk::Label::new(None);
            name.set_ellipsize(pango::EllipsizeMode::End);
            show_truncated_name(&name);
            name.set_max_width_chars(15);
            name.set_lines(2);
            name.set_wrap_mode(pango::WrapMode::WordChar);
            name.set_justify(gtk::Justification::Center);
            name.set_wrap(true);
            cell.append(&icon);
            cell.append(&name);
            attach_drag(cell.upcast_ref(), item, &tab);
            item.set_child(Some(&cell));
        }
    ));
    factory.connect_bind(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(cell) = item.child().and_downcast::<gtk::Box>() else {
                return;
            };
            let Some(info) = item.item().and_downcast::<gio::FileInfo>() else {
                return;
            };
            let weak_item = glib::WeakRef::new();
            weak_item.set(Some(item));
            tab.item_positions
                .borrow_mut()
                .insert(cell.clone().upcast(), weak_item);
            let icon = cell.first_child().and_downcast::<gtk::Image>().unwrap();
            let name = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
            load_scaled_thumb(&tab, &icon, &info);
            name.set_text(&info.display_name());
        }
    ));
    factory.connect_unbind(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            if let Some(cell) = obj
                .downcast_ref::<gtk::ListItem>()
                .and_then(gtk::ListItem::child)
            {
                clear_thumb_token(&tab, &cell);
                tab.item_positions.borrow_mut().remove(&cell);
            }
        }
    ));
    factory
}

pub fn compact_factory(tab: &Rc<FileTab>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let cell = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            cell.add_css_class("pf-compact-item");
            let icon = gtk::Image::new();
            icon.set_pixel_size(20);
            let name = gtk::Label::new(None);
            name.set_xalign(0.0);
            name.set_ellipsize(pango::EllipsizeMode::End);
            show_truncated_name(&name);
            name.set_size_request(120, -1);
            cell.append(&icon);
            cell.append(&name);
            attach_drag(cell.upcast_ref(), item, &tab);
            item.set_child(Some(&cell));
        }
    ));
    factory.connect_bind(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(cell) = item.child().and_downcast::<gtk::Box>() else {
                return;
            };
            let Some(info) = item.item().and_downcast::<gio::FileInfo>() else {
                return;
            };
            let weak_item = glib::WeakRef::new();
            weak_item.set(Some(item));
            tab.item_positions
                .borrow_mut()
                .insert(cell.clone().upcast(), weak_item);
            let icon = cell.first_child().and_downcast::<gtk::Image>().unwrap();
            let name = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
            load_scaled_thumb(&tab, &icon, &info);
            name.set_text(&info.display_name());
        }
    ));
    factory.connect_unbind(glib::clone!(
        #[weak]
        tab,
        move |_, obj| {
            if let Some(cell) = obj
                .downcast_ref::<gtk::ListItem>()
                .and_then(gtk::ListItem::child)
            {
                clear_thumb_token(&tab, &cell);
                tab.item_positions.borrow_mut().remove(&cell);
            }
        }
    ));
    factory
}

pub fn update_icon_widgets(widget: &gtk::Widget, size: i32) {
    if widget.has_css_class("pf-scaled-icon")
        && let Some(image) = widget.downcast_ref::<gtk::Image>()
    {
        image.set_pixel_size(size);
    }
    if widget.has_css_class("pf-grid-item") {
        widget.set_size_request(size + 72, size + 60);
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        update_icon_widgets(&next, size);
        child = next.next_sibling();
    }
}

fn show_truncated_name(name: &gtk::Label) {
    name.set_has_tooltip(true);
    name.connect_query_tooltip(|label, _, _, _, tooltip| {
        if !label.layout().is_ellipsized() {
            return false;
        }
        tooltip.set_text(Some(&label.text()));
        true
    });
}

pub fn make_sort_button(
    label: &str,
    mode: super::model::SortMode,
    tab: &Rc<FileTab>,
) -> (gtk::Button, gtk::Image) {
    let button = gtk::Button::new();
    button.add_css_class("pf-sort-button");
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    content.set_halign(if mode == super::model::SortMode::Name {
        Align::Start
    } else {
        Align::End
    });
    let arrow = gtk::Image::new();
    if mode == super::model::SortMode::Name {
        content.append(&gtk::Label::new(Some(label)));
    }
    content.append(&arrow);
    if mode != super::model::SortMode::Name {
        content.append(&gtk::Label::new(Some(label)));
    }
    button.set_child(Some(&content));
    button.connect_clicked(glib::clone!(
        #[weak]
        tab,
        move |_| {
            if tab.sort_mode.get() == mode {
                tab.descending.set(!tab.descending.get());
            } else {
                tab.sort_mode.set(mode);
                tab.descending.set(false);
            }
            tab.sorter.changed(gtk::SorterChange::Different);
            if let Some(app) = tab.app.upgrade() {
                app.default_sort_mode.set(tab.sort_mode.get());
                app.default_descending.set(tab.descending.get());
                app.update_view_actions();
                app.save_view_settings();
            }
        }
    ));
    (button, arrow)
}
