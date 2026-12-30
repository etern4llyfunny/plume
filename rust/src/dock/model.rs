//! Associate each pin with at most one window, preserving compositor order.

use super::toplevel::{Id, Window};
use std::collections::{HashMap, HashSet};

pub struct Pin {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub icon: String,
    pub pinned: bool,
    pub window: Option<Id>,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}

impl Item {
    // Keep a pin's icon mapped as windows open and close. Unpinned windows
    // from the same program must remain separate targets.
    pub fn same_button(&self, other: &Self) -> bool {
        self.pinned == other.pinned
            && self.icon == other.icon
            && (self.pinned || self.window == other.window)
    }
}

pub fn plume_id(app: &str) -> Option<&'static str> {
    match app {
        "org.plume.Files" => Some("plume-files.desktop"),
        "org.plume.Terminal" => Some("plume-terminal.desktop"),
        "org.ouvert.plume.settings" => Some("plume-settings.desktop"),
        "org.ouvert.plume.image" => Some("plume-image.desktop"),
        "org.ouvert.plume.text" => Some("plume-text.desktop"),
        "org.ouvert.plume.monitor" => Some("plume-monitor.desktop"),
        _ => None,
    }
}

fn matches(app: &str, pin: &str) -> bool {
    let id = plume_id(app).unwrap_or(app);
    !id.is_empty()
        && (id.eq_ignore_ascii_case(pin)
            || id.eq_ignore_ascii_case(pin.strip_suffix(".desktop").unwrap_or(pin)))
}

fn parent(window: &Window, windows: &[Window]) -> Option<Id> {
    if let Some(id) = window.parent {
        return (id != window.id && windows.iter().any(|w| w.id == id)).then_some(id);
    }
    // Wayfire sometimes only supplies the executable name for GTK dialogs.
    if !window.app_id.starts_with("plume-") {
        return None;
    }
    windows
        .iter()
        .find(|w| {
            w.id != window.id
                && plume_id(&w.app_id).and_then(|id| id.strip_suffix(".desktop"))
                    == Some(window.app_id.as_str())
        })
        .map(|w| w.id)
}

pub fn layout(pins: &[Pin], windows: &[Window]) -> Vec<Item> {
    let parents: HashMap<_, _> = windows
        .iter()
        .filter_map(|w| parent(w, windows).map(|parent| (w.id, parent)))
        .collect();
    let mut active = HashSet::new();
    for window in windows.iter().filter(|w| w.active && !w.minimized) {
        let mut id = window.id;
        // A malformed parent cycle must not block the GTK thread.
        for _ in 0..parents.len() {
            let Some(&parent) = parents.get(&id) else {
                break;
            };
            id = parent;
        }
        if windows.iter().any(|w| w.id == id && !w.minimized) {
            active.insert(id);
        }
    }

    let is_cyclic_child = |start: Id| -> bool {
        let mut cur = start;
        let mut seen = HashSet::new();
        while let Some(&p) = parents.get(&cur) {
            if !seen.insert(cur) {
                return true;
            }
            cur = p;
        }
        false
    };
    let mut remaining: Vec<_> = windows
        .iter()
        .filter(|w| {
            (!parents.contains_key(&w.id) || is_cyclic_child(w.id))
                && w.app_id != "xdg-desktop-portal-gtk"
        })
        .collect();
    let mut items = Vec::with_capacity(pins.len() + remaining.len());
    let mut push = |icon: &str, pinned, window: Option<&Window>, fallback: &str| {
        items.push(Item {
            icon: icon.to_owned(),
            pinned,
            window: window.map(|w| w.id),
            title: window
                .map(|w| w.title.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback)
                .to_owned(),
            active: window.is_some_and(|w| active.contains(&w.id)),
            minimized: window.is_some_and(|w| w.minimized),
        });
    };
    for pin in pins {
        let matched = remaining
            .iter()
            .position(|w| matches(&w.app_id, &pin.id))
            .map(|index| remaining.remove(index));
        if matched.is_some() || pin.name.is_some() {
            push(
                &pin.id,
                true,
                matched,
                pin.name.as_deref().unwrap_or(&pin.id),
            );
        }
    }
    for w in remaining {
        push(&w.app_id, false, Some(w), &w.app_id);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: Id, app: &str) -> Window {
        Window {
            id,
            app_id: app.into(),
            title: String::new(),
            active: false,
            minimized: false,
            parent: None,
        }
    }

    fn pin(id: &str) -> Pin {
        Pin {
            id: id.into(),
            name: Some("Приложение".into()),
        }
    }

    #[test]
    fn one_window_per_pin_and_distinct_extra_windows() {
        let pins = [pin("plume-files.desktop"), pin("example.desktop")];
        let windows = [
            window(1, "EXAMPLE"),
            window(2, "org.plume.Files"),
            window(3, "org.plume.Files"),
        ];
        let items = layout(&pins, &windows);
        assert_eq!(
            items.iter().map(|i| i.window).collect::<Vec<_>>(),
            [Some(2), Some(1), Some(3)]
        );
        assert!(items[0].same_button(&layout(&pins, &[])[0]));
        assert!(!items[0].same_button(&items[2]));
        assert!(!items[2].pinned);
    }

    #[test]
    fn nested_dialog_highlights_its_parent() {
        let mut dialog = window(3, "org.test.Modal");
        dialog.active = true;
        dialog.parent = Some(2);
        let windows = [
            window(1, "org.plume.Files"),
            window(2, "plume-files"),
            dialog,
            window(4, "xdg-desktop-portal-gtk"),
        ];
        let items = layout(&[], &windows);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].window, Some(1));
        assert!(items[0].active);
    }

    #[test]
    fn stale_pins_and_minimized_windows() {
        let pins = [Pin {
            id: "removed.desktop".into(),
            name: None,
        }];
        assert!(layout(&pins, &[]).is_empty());
        let mut w = window(1, "removed.desktop");
        w.active = true;
        w.minimized = true;
        w.parent = Some(42);
        let items = layout(&pins, &[w]);
        assert!(items[0].pinned && items[0].minimized && !items[0].active);
    }
}
