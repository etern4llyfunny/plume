//! wlr-foreign-toplevel on the Wayland queue already dispatched by GDK.

use gtk::{gdk, glib, prelude::*};
use std::{
    cell::RefCell,
    ffi::{CStr, c_char, c_void},
    rc::Rc,
};

// Compositor IDs and pointer addresses can both be reused after a close.
pub type Id = u64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub id: Id,
    pub parent: Option<Id>,
    pub app_id: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}

type Handle = *mut c_void;
type Data = *const c_void;

// Field order and signatures match zwlr_foreign_toplevel_handle_v1_listener
// in the checked-in wayland-scanner header (up to protocol version 3).
#[repr(C)]
struct Listener {
    title: unsafe extern "C" fn(Data, Handle, *const c_char),
    app_id: unsafe extern "C" fn(Data, Handle, *const c_char),
    output_enter: unsafe extern "C" fn(Data, Handle, *mut c_void),
    output_leave: unsafe extern "C" fn(Data, Handle, *mut c_void),
    state: unsafe extern "C" fn(Data, Handle, *mut c_void),
    done: unsafe extern "C" fn(Data, Handle),
    closed: unsafe extern "C" fn(Data, Handle),
    parent: unsafe extern "C" fn(Data, Handle, Handle),
}

unsafe extern "C" {
    fn plume_toplevel_subscribe(
        display: *mut gdk::ffi::GdkDisplay,
        data: Data,
        listener: *const Listener,
        add: unsafe extern "C" fn(Data, Handle),
        reset: unsafe extern "C" fn(Data),
    ) -> *mut c_void;
    fn plume_toplevel_unsubscribe(subscription: *mut c_void);
    fn plume_toplevel_destroy(handle: Handle);
    fn plume_toplevel_activate(handle: Handle, display: *mut gdk::ffi::GdkDisplay);
    fn plume_toplevel_minimize(handle: Handle, minimized: glib::ffi::gboolean);
    fn plume_toplevel_close(handle: Handle);
    fn plume_toplevel_state(
        flags: *mut c_void,
        active: *mut glib::ffi::gboolean,
        minimized: *mut glib::ffi::gboolean,
    );
}

// A toplevel can receive changes across several dispatches before "done".
// Keep incomplete updates out of the dock even if another window changes.
struct Entry {
    handle: Handle,
    pending: Window,
    current: Option<Window>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        // SAFETY: opened gives each entry sole ownership of its proxy.
        unsafe { plume_toplevel_destroy(self.handle) }
    }
}

#[derive(Default)]
struct Windows {
    entries: Vec<Entry>,
    last_id: Id,
}

impl Windows {
    fn find(&mut self, handle: Handle) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.handle == handle)
    }

    fn remove(&mut self, handle: Handle) {
        let Some(index) = self.entries.iter().position(|entry| entry.handle == handle) else {
            return;
        };
        let id = self.entries.remove(index).pending.id;
        for entry in &mut self.entries {
            for window in entry.current.iter_mut().chain([&mut entry.pending]) {
                if window.parent == Some(id) {
                    window.parent = None;
                }
            }
        }
    }
}

struct State {
    windows: RefCell<Windows>,
    changed: Rc<dyn Fn()>,
    queued: Rc<RefCell<Option<glib::SourceId>>>,
}

impl State {
    fn notify(&self) {
        // No GTK work or user callbacks from within Wayland dispatch.
        if self.queued.borrow().is_some() {
            return;
        }
        let queued = self.queued.clone();
        let callback = self.changed.clone();
        let id = glib::idle_add_local_once(move || {
            queued.take();
            callback();
        });
        self.queued.replace(Some(id));
    }
}

pub struct Tracker {
    state: Rc<State>,
    display: gdk::Display,
    subscription: *mut c_void,
}

impl Tracker {
    pub fn new(changed: impl Fn() + 'static) -> Self {
        let display = gdk::Display::default().expect("dock requires a GTK display");
        let state = Rc::new(State {
            windows: RefCell::default(),
            changed: Rc::new(changed),
            queued: Rc::default(),
        });
        // SAFETY: the Rc allocation stays fixed until after unsubscribe.
        // GDK dispatches all protocol callbacks on this same main thread.
        let subscription = unsafe {
            plume_toplevel_subscribe(
                display.as_ptr(),
                Rc::as_ptr(&state).cast(),
                &LISTENER,
                opened,
                reset,
            )
        };
        Self {
            state,
            display,
            subscription,
        }
    }

    pub fn windows(&self) -> Vec<Window> {
        self.state
            .windows
            .borrow()
            .entries
            .iter()
            .filter_map(|entry| entry.current.clone())
            .collect()
    }

    fn request(&self, id: Id, send: impl FnOnce(Handle)) {
        let proxy = self
            .state
            .windows
            .borrow()
            .entries
            .iter()
            .find(|entry| entry.pending.id == id)
            .map(|entry| entry.handle);
        if let Some(handle) = proxy {
            // No main loop iteration between lookup and marshalling, so the
            // proxy cannot have been invalidated by a concurrent closed event.
            send(handle);
            self.display.flush();
        }
    }

    pub fn activate(&self, id: Id) {
        self.request(id, |handle| unsafe {
            plume_toplevel_activate(handle, self.display.as_ptr())
        });
    }

    pub fn minimize(&self, id: Id, minimized: bool) {
        self.request(id, |handle| unsafe {
            plume_toplevel_minimize(handle, minimized.into())
        });
    }

    pub fn close(&self, id: Id) {
        self.request(id, |handle| unsafe { plume_toplevel_close(handle) });
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        if let Some(id) = self.state.queued.take() {
            id.remove();
        }
        // SAFETY: destroy every handle, then its listeners' registry, before
        // releasing the shared callback data or our display reference.
        self.state.windows.borrow_mut().entries.clear();
        unsafe { plume_toplevel_unsubscribe(self.subscription) };
    }
}

// SAFETY for all listeners below: data is the Rc allocation from new().
// Lifetime is bounded by Tracker::drop and all mutations use RefCell.
unsafe extern "C" fn opened(data: Data, handle: Handle) {
    let state = unsafe { &*data.cast::<State>() };
    let mut windows = state.windows.borrow_mut();
    windows.last_id += 1;
    let id = windows.last_id;
    windows.entries.push(Entry {
        handle,
        pending: Window {
            id,
            ..Window::default()
        },
        current: None,
    });
}

unsafe extern "C" fn reset(data: Data) {
    let state = unsafe { &*data.cast::<State>() };
    state.windows.borrow_mut().entries.clear();
    state.notify();
}

unsafe extern "C" fn title(data: Data, handle: Handle, text: *const c_char) {
    let state = unsafe { &*data.cast::<State>() };
    if let Some(entry) = state.windows.borrow_mut().find(handle) {
        // Wayland supplies non-null, NUL-terminated strings until callback return.
        entry.pending.title = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
    }
}

unsafe extern "C" fn app_id(data: Data, handle: Handle, text: *const c_char) {
    let state = unsafe { &*data.cast::<State>() };
    if let Some(entry) = state.windows.borrow_mut().find(handle) {
        entry.pending.app_id = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
    }
}

unsafe extern "C" fn flags(data: Data, handle: Handle, flags: *mut c_void) {
    let state = unsafe { &*data.cast::<State>() };
    if let Some(entry) = state.windows.borrow_mut().find(handle) {
        let (mut active, mut minimized) = (0, 0);
        // SAFETY: flags is Wayland's wl_array borrowed for this callback.
        unsafe { plume_toplevel_state(flags, &mut active, &mut minimized) };
        entry.pending.active = active != 0;
        entry.pending.minimized = minimized != 0;
    }
}

unsafe extern "C" fn parent(data: Data, handle: Handle, parent: Handle) {
    let state = unsafe { &*data.cast::<State>() };
    let mut windows = state.windows.borrow_mut();
    let id = windows.find(parent).map(|entry| entry.pending.id);
    if let Some(entry) = windows.find(handle) {
        entry.pending.parent = id;
    }
}

unsafe extern "C" fn done(data: Data, handle: Handle) {
    let state = unsafe { &*data.cast::<State>() };
    if let Some(entry) = state.windows.borrow_mut().find(handle)
        && entry.current.as_ref() != Some(&entry.pending)
    {
        entry.current = Some(entry.pending.clone());
        state.notify();
    }
}

unsafe extern "C" fn closed(data: Data, handle: Handle) {
    let state = unsafe { &*data.cast::<State>() };
    state.windows.borrow_mut().remove(handle);
    state.notify();
}

unsafe extern "C" fn output(_: Data, _: Handle, _: *mut c_void) {}

static LISTENER: Listener = Listener {
    title,
    app_id,
    output_enter: output,
    output_leave: output,
    state: flags,
    done,
    closed,
    parent,
};
