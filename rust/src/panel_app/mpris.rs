//! Pure Rust MPRIS2 client for `plume-panel` (`org.mpris.MediaPlayer2.*`).

#![allow(deprecated)]

use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

fn child_at(v: &glib::Variant, idx: usize) -> Option<glib::Variant> {
    (v.is_container() && idx < v.n_children()).then(|| v.child_value(idx))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaState {
    pub bus_name: String,
    pub playing: bool,
    pub title: String,
    pub artist: String,
}

impl MediaState {
    pub fn display_text(&self) -> String {
        if !self.artist.is_empty() && !self.title.is_empty() {
            format!("{} — {}", self.artist, self.title)
        } else if !self.title.is_empty() {
            self.title.clone()
        } else {
            String::new()
        }
    }
}

#[derive(Default)]
struct Inner {
    conn: Option<gio::DBusConnection>,
    players: Vec<String>,
    state: Option<MediaState>,
    on_change: Vec<Box<dyn Fn()>>,
    subs: Vec<gio::SignalSubscriptionId>,
}

pub struct MprisClient {
    inner: RefCell<Inner>,
}

impl MprisClient {
    pub fn new() -> Rc<Self> {
        let client = Rc::new(Self {
            inner: RefCell::new(Inner::default()),
        });
        if let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
            client.inner.borrow_mut().conn = Some(conn.clone());
            client.subscribe(&conn);
            client.discover(&conn);
        }
        client
    }

    pub fn on_change(&self, cb: impl Fn() + 'static) {
        self.inner.borrow_mut().on_change.push(Box::new(cb));
    }

    pub fn state(&self) -> Option<MediaState> {
        self.inner.borrow().state.clone()
    }

    fn notify(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(c) = weak.upgrade() else { return };
            let cbs = std::mem::take(&mut c.inner.borrow_mut().on_change);
            for cb in &cbs {
                cb();
            }
            let mut inner = c.inner.borrow_mut();
            let extra = std::mem::take(&mut inner.on_change);
            inner.on_change = cbs;
            inner.on_change.extend(extra);
        });
    }

    fn subscribe(self: &Rc<Self>, conn: &gio::DBusConnection) {
        let w1 = Rc::downgrade(self);
        let s1 = conn.signal_subscribe(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            None,
            gio::DBusSignalFlags::NONE,
            move |conn, _, _, _, _, params| {
                let Some(client) = w1.upgrade() else { return };
                let name = child_at(params, 0)
                    .and_then(|v| v.get::<String>())
                    .unwrap_or_default();
                if !name.starts_with(MPRIS_PREFIX) {
                    return;
                }
                let new_owner = child_at(params, 2)
                    .and_then(|v| v.get::<String>())
                    .unwrap_or_default();
                let removed_active = {
                    let mut inner = client.inner.borrow_mut();
                    if new_owner.is_empty() {
                        inner.players.retain(|p| p != &name);
                        if inner.state.as_ref().is_some_and(|s| s.bus_name == name) {
                            inner.state = None;
                            true
                        } else {
                            false
                        }
                    } else {
                        if !inner.players.contains(&name) {
                            inner.players.push(name.clone());
                        }
                        false
                    }
                };
                if removed_active {
                    client.notify();
                }
                client.refresh_all(conn);
            },
        );
        let w2 = Rc::downgrade(self);
        let s2 = conn.signal_subscribe(
            None,
            Some("org.freedesktop.DBus.Properties"),
            Some("PropertiesChanged"),
            Some(MPRIS_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |conn, _, _, _, _, params| {
                let Some(client) = w2.upgrade() else { return };
                let iface = child_at(params, 0)
                    .and_then(|v| v.get::<String>())
                    .unwrap_or_default();
                if iface == PLAYER_IFACE {
                    client.refresh_all(conn);
                }
            },
        );
        let mut inner = self.inner.borrow_mut();
        inner.subs.push(s1);
        inner.subs.push(s2);
    }

    fn discover(self: &Rc<Self>, conn: &gio::DBusConnection) {
        let weak = Rc::downgrade(self);
        let conn_cb = conn.clone();
        conn.call(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ListNames",
            None,
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
            move |res| {
                let Some(client) = weak.upgrade() else { return };
                let Ok(val) = res else { return };
                if let Some(names) = child_at(&val, 0).and_then(|v| v.get::<Vec<String>>()) {
                    let mut inner = client.inner.borrow_mut();
                    for name in names {
                        if name.starts_with(MPRIS_PREFIX) && !inner.players.contains(&name) {
                            inner.players.push(name);
                        }
                    }
                    drop(inner);
                    client.refresh_all(&conn_cb);
                }
            },
        );
    }

    fn refresh_all(self: &Rc<Self>, conn: &gio::DBusConnection) {
        let players = self.inner.borrow().players.clone();
        if players.is_empty() {
            if self.inner.borrow_mut().state.take().is_some() {
                self.notify();
            }
            return;
        }
        for bus in players {
            let weak = Rc::downgrade(self);
            let bus_cb = bus.clone();
            conn.call(
                Some(&bus),
                MPRIS_PATH,
                "org.freedesktop.DBus.Properties",
                "GetAll",
                Some(&(PLAYER_IFACE,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                1500,
                gio::Cancellable::NONE,
                move |res| {
                    let Some(client) = weak.upgrade() else { return };
                    let Ok(val) = res else { return };
                    let Some(dict) = child_at(&val, 0) else {
                        return;
                    };
                    let mut st = MediaState {
                        bus_name: bus_cb.clone(),
                        ..MediaState::default()
                    };
                    if dict.is_container() {
                        for i in 0..dict.n_children() {
                            let kv = dict.child_value(i);
                            let key = child_at(&kv, 0)
                                .and_then(|v| v.get::<String>())
                                .unwrap_or_default();
                            let Some(raw_v) = child_at(&kv, 1) else {
                                continue;
                            };
                            let v = raw_v.as_variant().unwrap_or(raw_v);
                            match key.as_str() {
                                "PlaybackStatus" => {
                                    st.playing = v.get::<String>().as_deref() == Some("Playing");
                                }
                                "Metadata" if v.is_container() => {
                                    for j in 0..v.n_children() {
                                        let mv = v.child_value(j);
                                        let mk = child_at(&mv, 0)
                                            .and_then(|v| v.get::<String>())
                                            .unwrap_or_default();
                                        let Some(raw_inner) = child_at(&mv, 1) else {
                                            continue;
                                        };
                                        let inner = raw_inner.as_variant().unwrap_or(raw_inner);
                                        if mk == "xesam:title" {
                                            st.title = inner
                                                .get::<String>()
                                                .unwrap_or_default()
                                                .chars()
                                                .take(256)
                                                .collect();
                                        } else if mk == "xesam:artist"
                                            && let Some(list) = inner.get::<Vec<String>>()
                                        {
                                            st.artist = list
                                                .join(", ")
                                                .chars()
                                                .take(256)
                                                .collect();
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    let (changed, paused_with_others) = {
                        let mut inner = client.inner.borrow_mut();
                        if !inner.players.contains(&st.bus_name) {
                            (false, false)
                        } else {
                            let (should_replace, was_playing) = match &inner.state {
                                None => (true, false),
                                Some(cur) if cur.bus_name == st.bus_name => (true, cur.playing),
                                Some(cur) => (st.playing && !cur.playing, false),
                            };
                            let paused_others =
                                was_playing && !st.playing && inner.players.len() > 1;
                            if should_replace && inner.state.as_ref() != Some(&st) {
                                inner.state = Some(st);
                                (true, paused_others)
                            } else {
                                (false, false)
                            }
                        }
                    };
                    if changed {
                        client.notify();
                    }
                    if paused_with_others
                        && let Some(conn_r) = client.inner.borrow().conn.clone()
                    {
                        client.refresh_all(&conn_r);
                    }
                },
            );
        }
    }

    pub fn command(&self, method: &str) {
        let (conn, bus) = {
            let inner = self.inner.borrow();
            (inner.conn.clone(), inner.state.as_ref().map(|s| s.bus_name.clone()))
        };
        if let (Some(conn), Some(bus)) = (conn, bus) {
            conn.call(
                Some(&bus),
                MPRIS_PATH,
                PLAYER_IFACE,
                method,
                None,
                None,
                gio::DBusCallFlags::NONE,
                1500,
                gio::Cancellable::NONE,
                |_| {},
            );
        }
    }
}

impl Drop for MprisClient {
    fn drop(&mut self) {
        let mut inner = self.inner.borrow_mut();
        if let Some(conn) = inner.conn.take() {
            for id in inner.subs.drain(..) {
                conn.signal_unsubscribe(id);
            }
        }
    }
}
