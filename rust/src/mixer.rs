//! Audio mixer widget (pure Rust replacement for `plume-mixer.c`).

use crate::{
    MixerView, label,
    sound::{self, Device, Sound, SoundStatus},
    ui,
};
use gtk::{pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct Channel {
    bx: gtk::Box,
    choice: Option<gtk::DropDown>,
    mute: gtk::Button,
    scale: gtk::Scale,
    value: gtk::Label,
    empty: gtk::Label,
    boost: Option<gtk::CheckButton>,
    input: bool,
}

struct Mixer {
    status: gtk::Label,
    retry: gtk::Button,
    sound: RefCell<Option<Sound>>,
    output: Channel,
    input: Option<Channel>,
    syncing: Cell<bool>,
}

impl Mixer {
    fn set_status(&self, message: Option<&str>, retry: bool) {
        self.status.set_text(message.unwrap_or(""));
        self.status.set_visible(message.is_some());
        self.retry.set_visible(retry);
        if let Some(parent) = self.status.parent() {
            parent.set_visible(message.is_some() || retry);
        }
    }

    fn show_error(&self) {
        self.set_status(Some("Не удалось изменить звук"), true);
        if let Some(sound) = self.sound.borrow().as_ref()
            && !sound.is_online()
        {
            sound.connect();
        }
    }

    fn refresh_choices(&self, channel: &Channel, device: &Device, devices: &[Device]) {
        let Some(choice) = channel.choice.as_ref() else {
            return;
        };
        let Some(model) = choice.model().and_downcast::<gtk::StringList>() else {
            return;
        };
        let count = model.n_items();
        let mut selected = 0u32;
        let mut rebuild = count as usize != devices.len();
        for (i, item) in devices.iter().enumerate() {
            if item.name == device.name && item.index == device.index {
                selected = i as u32;
            }
            if !rebuild
                && model
                    .string(i as u32)
                    .is_none_or(|s| s.as_str() != item.description)
            {
                rebuild = true;
            }
        }
        if rebuild {
            let names: Vec<&str> = devices.iter().map(|d| d.description.as_str()).collect();
            model.splice(0, count, &names);
        }
        choice.set_selected(selected);
        choice.set_tooltip_text(Some(&device.description));
        choice.set_sensitive(devices.len() > 1);
        choice.set_show_arrow(devices.len() > 1);
    }

    fn refresh_channel(&self, channel: &Channel) {
        let sound_ref = self.sound.borrow();
        let Some(sound) = sound_ref.as_ref() else {
            return;
        };
        let device = sound.default_full(channel.input);
        let devices = sound.devices(channel.input);
        channel.bx.set_visible(device.is_some());
        channel.empty.set_visible(device.is_none());
        channel.bx.set_sensitive(true);
        let Some(device) = device else {
            return;
        };
        self.refresh_choices(channel, &device, &devices);
        channel.mute.set_sensitive(true);
        let icon = sound::icon(channel.input, device.muted, device.percent);
        channel.mute.set_icon_name(icon);
        let action = if channel.input {
            if device.muted {
                "Включить микрофон"
            } else {
                "Выключить микрофон"
            }
        } else if device.muted {
            "Включить звук"
        } else {
            "Выключить звук"
        };
        channel.mute.set_tooltip_text(Some(action));
        channel
            .mute
            .update_property(&[gtk::accessible::Property::Label(action)]);
        if device.muted {
            channel.mute.add_css_class("muted");
        } else {
            channel.mute.remove_css_class("muted");
        }
        if let Some(boost) = channel.boost.as_ref()
            && device.percent > 100
        {
            boost.set_active(true);
        }
        let max = if channel.boost.as_ref().is_some_and(|b| b.is_active()) {
            device.percent.max(150)
        } else {
            device.percent.max(100)
        };
        channel.scale.set_range(0.0, f64::from(max));
        channel.scale.set_value(f64::from(device.percent));
        channel.value.set_text(&format!("{}%", device.percent));
    }

    fn update(&self, state: SoundStatus) {
        self.syncing.set(true);
        let offline = state == SoundStatus::Offline;
        let msg = match state {
            SoundStatus::Offline => Some("Служба звука недоступна"),
            SoundStatus::Failed => Some("Ошибка управления звуком"),
            SoundStatus::Ready => None,
        };
        self.set_status(msg, state != SoundStatus::Ready);
        self.refresh_channel(&self.output);
        if offline {
            self.output.empty.set_visible(false);
        }
        if let Some(input) = self.input.as_ref() {
            self.refresh_channel(input);
            if offline {
                input.empty.set_visible(false);
            }
        }
        self.syncing.set(false);
    }
}

fn build_channel(root: &gtk::Box, view: MixerView, input: bool) -> Channel {
    let simple = matches!(view, MixerView::Level);
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 8);
    bx.set_visible(false);
    root.append(&bx);

    let empty = label(
        if input {
            "Микрофон не найден"
        } else {
            "Устройство вывода не найдено"
        },
        "plume-muted",
    );
    empty.set_visible(false);
    root.append(&empty);

    let choice = if !simple {
        bx.add_css_class(if matches!(view, MixerView::Settings) {
            "ps-card"
        } else {
            "audio-section"
        });
        let title = if input { "Микрофон" } else { "Вывод звука" };
        bx.append(&label(title, "plume-title"));
        let dd = gtk::DropDown::new(Some(gtk::StringList::new(&[])), gtk::Expression::NONE);
        let factory = gtk::SignalListItemFactory::new();
        let width = if matches!(view, MixerView::Settings) {
            44
        } else {
            27
        };
        factory.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let lbl = label("", "");
            lbl.set_ellipsize(pango::EllipsizeMode::End);
            lbl.set_max_width_chars(width);
            item.set_child(Some(&lbl));
        });
        factory.connect_bind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let Some(obj) = item.item().and_downcast::<gtk::StringObject>() else {
                return;
            };
            let Some(lbl) = item.child().and_downcast::<gtk::Label>() else {
                return;
            };
            let name = obj.string();
            lbl.set_text(&name);
            lbl.set_tooltip_text(Some(&name));
        });
        dd.set_factory(Some(&factory));
        dd.update_property(&[gtk::accessible::Property::Label(title)]);
        bx.append(&dd);
        Some(dd)
    } else {
        None
    };

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bx.append(&row);
    let mute = ui::icon_button("audio-volume-high-symbolic", "Звук");
    row.append(&mute);

    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    scale.set_hexpand(true);
    scale.set_round_digits(0);
    scale.update_property(&[gtk::accessible::Property::Label(if input {
        "Громкость микрофона"
    } else {
        "Громкость"
    })]);
    row.append(&scale);

    let value = label("", "audio-value");
    value.set_xalign(1.0);
    row.append(&value);

    let boost = if matches!(view, MixerView::Settings) {
        let btn = gtk::CheckButton::with_label("Разрешить усиление до 150%");
        let sc = scale.clone();
        btn.connect_toggled(move |b| {
            let limit = if b.is_active() { 150.0 } else { 100.0 };
            sc.set_range(0.0, limit);
        });
        bx.append(&btn);
        Some(btn)
    } else {
        None
    };

    Channel {
        bx,
        choice,
        mute,
        scale,
        value,
        empty,
        boost,
        input,
    }
}

fn wire_channel(mixer: &Rc<Mixer>, input: bool) {
    let channel = if input {
        mixer.input.as_ref().unwrap()
    } else {
        &mixer.output
    };

    if let Some(choice) = channel.choice.as_ref() {
        let weak = Rc::downgrade(mixer);
        choice.connect_selected_notify(move |dd| {
            let Some(m) = weak.upgrade() else { return };
            if m.syncing.get() {
                return;
            }
            let idx = dd.selected() as usize;
            let selected = {
                let sound_ref = m.sound.borrow();
                let Some(sound) = sound_ref.as_ref() else {
                    return;
                };
                let devices = sound.devices(input);
                let Some(dev) = devices.get(idx).cloned() else {
                    return;
                };
                if sound
                    .default_full(input)
                    .is_some_and(|cur| cur.name == dev.name && cur.index == dev.index)
                {
                    return;
                }
                let ch = if input { m.input.as_ref().unwrap() } else { &m.output };
                ch.bx.set_sensitive(false);
                sound.select(&dev)
            };
            if !selected {
                let ch = if input { m.input.as_ref().unwrap() } else { &m.output };
                ch.bx.set_sensitive(true);
                m.show_error();
            }
        });
    }

    let weak_mute = Rc::downgrade(mixer);
    channel.mute.connect_clicked(move |btn| {
        let Some(m) = weak_mute.upgrade() else { return };
        let ok = {
            let sound_ref = m.sound.borrow();
            let Some(sound) = sound_ref.as_ref() else {
                return;
            };
            let Some(dev) = sound.default_full(input) else {
                return;
            };
            btn.set_sensitive(false);
            sound.set_mute(&dev, !dev.muted)
        };
        if !ok {
            btn.set_sensitive(true);
            m.show_error();
        }
    });

    let weak_vol = Rc::downgrade(mixer);
    channel.scale.connect_value_changed(move |sc| {
        let Some(m) = weak_vol.upgrade() else { return };
        if m.syncing.get() {
            return;
        }
        let val = sc.value().round() as i32;
        let ch = if input { m.input.as_ref().unwrap() } else { &m.output };
        ch.value.set_text(&format!("{val}%"));
        let ok = {
            let sound_ref = m.sound.borrow();
            let Some(sound) = sound_ref.as_ref() else {
                return;
            };
            let Some(dev) = sound.default_full(input) else {
                return;
            };
            sound.set_volume(&dev, val)
        };
        if !ok {
            m.show_error();
        }
    });
}

pub fn widget(view: MixerView) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    let root = gtk::Box::new(
        gtk::Orientation::Vertical,
        if matches!(view, MixerView::Level) { 0 } else { 10 },
    );

    let output = build_channel(&root, view, false);
    let input = (!matches!(view, MixerView::Level)).then(|| build_channel(&root, view, true));

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let status = label("Подключение к службе звука…", "plume-muted");
    status.set_hexpand(true);
    row.append(&status);
    let retry = ui::icon_button("view-refresh-symbolic", "Повторить подключение");
    retry.set_visible(false);
    row.append(&retry);
    root.append(&row);

    let mixer = Rc::new(Mixer {
        status,
        retry: retry.clone(),
        sound: RefCell::new(None),
        output,
        input,
        syncing: Cell::new(false),
    });

    let weak_cb = Rc::downgrade(&mixer);
    *mixer.sound.borrow_mut() = Some(Sound::new(move |state| {
        if let Some(m) = weak_cb.upgrade() {
            m.update(state);
        }
    }));

    wire_channel(&mixer, false);
    if mixer.input.is_some() {
        wire_channel(&mixer, true);
    }

    let weak_retry = Rc::downgrade(&mixer);
    retry.connect_clicked(move |_| {
        if let Some(m) = weak_retry.upgrade()
            && let Some(s) = m.sound.borrow().as_ref()
        {
            s.connect();
        }
    });

    let weak_map = Rc::downgrade(&mixer);
    root.connect_map(move |_| {
        if let Some(m) = weak_map.upgrade()
            && let Some(s) = m.sound.borrow().as_ref()
        {
            s.connect();
        }
    });

    // SAFETY: keeps Mixer (and its Sound connection) alive for `root`'s lifetime; steal on destroy to break cycle.
    unsafe { root.set_data("plume-mixer", mixer) };
    root.connect_destroy(|w| unsafe {
        let _ = w.steal_data::<Rc<Mixer>>("plume-mixer");
    });
    root.upcast()
}
