//! wlr-foreign-toplevel on the Wayland queue already dispatched by GDK
//! (shared by `plume-dock` and `plume-panel`).

use gtk::{gdk, glib, prelude::*};
use std::{
    cell::RefCell,
    ffi::{CStr, c_char, c_int, c_uint, c_void},
    ptr,
    rc::Rc,
};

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

// Wayland ABI types from <wayland-util.h> / <wayland-client-core.h>.
const WL_MARSHAL_FLAG_DESTROY: u32 = 1;
const WL_DISPLAY_GET_REGISTRY: u32 = 1;
const WL_REGISTRY_BIND: u32 = 0;

const ZWLR_MGR_STOP: u32 = 0;
const ZWLR_HANDLE_SET_MINIMIZED: u32 = 2;
const ZWLR_HANDLE_UNSET_MINIMIZED: u32 = 3;
const ZWLR_HANDLE_ACTIVATE: u32 = 4;
const ZWLR_HANDLE_CLOSE: u32 = 5;
const ZWLR_HANDLE_SET_RECTANGLE: u32 = 6;
const ZWLR_HANDLE_DESTROY: u32 = 7;

const ZWLR_STATE_MINIMIZED: u32 = 1;
const ZWLR_STATE_ACTIVATED: u32 = 2;

#[repr(C)]
struct WlMessage {
    name: *const c_char,
    signature: *const c_char,
    types: *const *const WlInterface,
}
unsafe impl Sync for WlMessage {}

#[repr(C)]
struct WlInterface {
    name: *const c_char,
    version: c_int,
    method_count: c_int,
    methods: *const WlMessage,
    event_count: c_int,
    events: *const WlMessage,
}
unsafe impl Sync for WlInterface {}

#[repr(C)]
struct WlArray {
    size: usize,
    alloc: usize,
    data: *mut c_void,
}

#[repr(transparent)]
struct TypePtr(*const WlInterface);
unsafe impl Sync for TypePtr {}

unsafe extern "C" {
    static wl_registry_interface: WlInterface;
    static wl_output_interface: WlInterface;
    static wl_seat_interface: WlInterface;
    static wl_surface_interface: WlInterface;

    fn gdk_wayland_display_get_type() -> glib::ffi::GType;
    fn gdk_wayland_display_get_wl_display(display: *mut gdk::ffi::GdkDisplay) -> *mut c_void;
    fn gdk_wayland_seat_get_type() -> glib::ffi::GType;
    fn gdk_wayland_seat_get_wl_seat(seat: *mut gdk::ffi::GdkSeat) -> *mut c_void;
    fn gdk_wayland_surface_get_type() -> glib::ffi::GType;
    fn gdk_wayland_surface_get_wl_surface(surface: *mut gdk::ffi::GdkSurface) -> *mut c_void;

    fn wl_proxy_get_version(proxy: *mut c_void) -> u32;
    fn wl_proxy_destroy(proxy: *mut c_void);
    fn wl_proxy_add_listener(
        proxy: *mut c_void,
        implementation: *const c_void,
        data: *mut c_void,
    ) -> c_int;
    fn wl_proxy_marshal_flags(
        proxy: *mut c_void,
        opcode: u32,
        interface: *const WlInterface,
        version: u32,
        flags: u32,
        ...
    ) -> *mut c_void;
}

static TYPES: [TypePtr; 12] = [
    TypePtr(ptr::null()),
    TypePtr(&ZWLR_HANDLE_INTERFACE),
    TypePtr(unsafe { &wl_seat_interface }),
    TypePtr(unsafe { &wl_surface_interface }),
    TypePtr(ptr::null()),
    TypePtr(ptr::null()),
    TypePtr(ptr::null()),
    TypePtr(ptr::null()),
    TypePtr(unsafe { &wl_output_interface }),
    TypePtr(unsafe { &wl_output_interface }),
    TypePtr(unsafe { &wl_output_interface }),
    TypePtr(&ZWLR_HANDLE_INTERFACE),
];

const fn types_at(offset: usize) -> *const *const WlInterface {
    unsafe { TYPES.as_ptr().add(offset).cast() }
}

static ZWLR_MGR_REQUESTS: [WlMessage; 1] = [WlMessage {
    name: c"stop".as_ptr(),
    signature: c"".as_ptr(),
    types: types_at(0),
}];

static ZWLR_MGR_EVENTS: [WlMessage; 2] = [
    WlMessage {
        name: c"toplevel".as_ptr(),
        signature: c"n".as_ptr(),
        types: types_at(1),
    },
    WlMessage {
        name: c"finished".as_ptr(),
        signature: c"".as_ptr(),
        types: types_at(0),
    },
];

static ZWLR_MGR_INTERFACE: WlInterface = WlInterface {
    name: c"zwlr_foreign_toplevel_manager_v1".as_ptr(),
    version: 3,
    method_count: 1,
    methods: ZWLR_MGR_REQUESTS.as_ptr(),
    event_count: 2,
    events: ZWLR_MGR_EVENTS.as_ptr(),
};

static ZWLR_HANDLE_REQUESTS: [WlMessage; 10] = [
    WlMessage { name: c"set_maximized".as_ptr(), signature: c"".as_ptr(), types: types_at(0) },
    WlMessage { name: c"unset_maximized".as_ptr(), signature: c"".as_ptr(), types: types_at(0) },
    WlMessage { name: c"set_minimized".as_ptr(), signature: c"".as_ptr(), types: types_at(0) },
    WlMessage { name: c"unset_minimized".as_ptr(), signature: c"".as_ptr(), types: types_at(0) },
    WlMessage { name: c"activate".as_ptr(), signature: c"o".as_ptr(), types: types_at(2) },
    WlMessage { name: c"close".as_ptr(), signature: c"".as_ptr(), types: types_at(0) },
    WlMessage { name: c"set_rectangle".as_ptr(), signature: c"oiiii".as_ptr(), types: types_at(3) },
    WlMessage { name: c"destroy".as_ptr(), signature: c"".as_ptr(), types: types_at(0) },
    WlMessage { name: c"set_fullscreen".as_ptr(), signature: c"2?o".as_ptr(), types: types_at(8) },
    WlMessage { name: c"unset_fullscreen".as_ptr(), signature: c"2".as_ptr(), types: types_at(0) },
];

static ZWLR_HANDLE_EVENTS: [WlMessage; 8] = [
    WlMessage { name: c"title".as_ptr(), signature: c"s".as_ptr(), types: types_at(0) },
    WlMessage { name: c"app_id".as_ptr(), signature: c"s".as_ptr(), types: types_at(0) },
    WlMessage { name: c"output_enter".as_ptr(), signature: c"o".as_ptr(), types: types_at(9) },
    WlMessage { name: c"output_leave".as_ptr(), signature: c"o".as_ptr(), types: types_at(10) },
    WlMessage { name: c"state".as_ptr(), signature: c"a".as_ptr(), types: types_at(0) },
    WlMessage { name: c"done".as_ptr(), signature: c"".as_ptr(), types: types_at(0) },
    WlMessage { name: c"closed".as_ptr(), signature: c"".as_ptr(), types: types_at(0) },
    WlMessage { name: c"parent".as_ptr(), signature: c"3?o".as_ptr(), types: types_at(11) },
];

static ZWLR_HANDLE_INTERFACE: WlInterface = WlInterface {
    name: c"zwlr_foreign_toplevel_handle_v1".as_ptr(),
    version: 3,
    method_count: 10,
    methods: ZWLR_HANDLE_REQUESTS.as_ptr(),
    event_count: 8,
    events: ZWLR_HANDLE_EVENTS.as_ptr(),
};

#[repr(C)]
struct RegistryListener {
    global: unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *const c_char, u32),
    global_remove: unsafe extern "C" fn(*mut c_void, *mut c_void, u32),
}

#[repr(C)]
struct ManagerListener {
    toplevel: unsafe extern "C" fn(*mut c_void, *mut c_void, Handle),
    finished: unsafe extern "C" fn(*mut c_void, *mut c_void),
}

#[repr(C)]
struct HandleListener {
    title: unsafe extern "C" fn(Data, Handle, *const c_char),
    app_id: unsafe extern "C" fn(Data, Handle, *const c_char),
    output_enter: unsafe extern "C" fn(Data, Handle, *mut c_void),
    output_leave: unsafe extern "C" fn(Data, Handle, *mut c_void),
    state: unsafe extern "C" fn(Data, Handle, *const WlArray),
    done: unsafe extern "C" fn(Data, Handle),
    closed: unsafe extern "C" fn(Data, Handle),
    parent: unsafe extern "C" fn(Data, Handle, Handle),
}

struct Subscription {
    registry: *mut c_void,
    manager: *mut c_void,
    name: u32,
    state: Data,
}

unsafe fn destroy_handle(handle: Handle) {
    unsafe {
        wl_proxy_marshal_flags(
            handle,
            ZWLR_HANDLE_DESTROY,
            ptr::null(),
            wl_proxy_get_version(handle),
            WL_MARSHAL_FLAG_DESTROY,
        );
    }
}

unsafe extern "C" fn mgr_opened(data: *mut c_void, _manager: *mut c_void, handle: Handle) {
    let sub = unsafe { &*data.cast::<Subscription>() };
    let rc = unsafe {
        wl_proxy_add_listener(
            handle,
            (&HANDLE_LISTENER as *const HandleListener).cast(),
            sub.state.cast_mut(),
        )
    };
    if rc < 0 {
        unsafe { destroy_handle(handle) };
    } else {
        unsafe { opened(sub.state, handle) };
    }
}

unsafe extern "C" fn mgr_finished(data: *mut c_void, manager: *mut c_void) {
    let sub = unsafe { &mut *data.cast::<Subscription>() };
    sub.manager = ptr::null_mut();
    unsafe { wl_proxy_destroy(manager) };
    unsafe { reset(sub.state) };
}

static MANAGER_LISTENER: ManagerListener = ManagerListener {
    toplevel: mgr_opened,
    finished: mgr_finished,
};

unsafe extern "C" fn reg_global(
    data: *mut c_void,
    registry: *mut c_void,
    name: u32,
    interface: *const c_char,
    version: u32,
) {
    let sub = unsafe { &mut *data.cast::<Subscription>() };
    if !sub.manager.is_null() || interface.is_null() {
        return;
    }
    let iface = unsafe { CStr::from_ptr(interface) };
    if iface != c"zwlr_foreign_toplevel_manager_v1" {
        return;
    }
    let bound_ver = version.min(3);
    sub.name = name;
    sub.manager = unsafe {
        wl_proxy_marshal_flags(
            registry,
            WL_REGISTRY_BIND,
            &ZWLR_MGR_INTERFACE,
            bound_ver,
            0,
            name as c_uint,
            ZWLR_MGR_INTERFACE.name,
            bound_ver as c_uint,
            ptr::null::<c_void>(),
        )
    };
    if !sub.manager.is_null() {
        unsafe {
            wl_proxy_add_listener(
                sub.manager,
                (&MANAGER_LISTENER as *const ManagerListener).cast(),
                data,
            );
        }
    }
}

unsafe extern "C" fn reg_removed(data: *mut c_void, _registry: *mut c_void, name: u32) {
    let sub = unsafe { &mut *data.cast::<Subscription>() };
    if !sub.manager.is_null() && sub.name == name {
        let manager = sub.manager;
        unsafe { mgr_finished(data, manager) };
    }
}

static REGISTRY_LISTENER: RegistryListener = RegistryListener {
    global: reg_global,
    global_remove: reg_removed,
};

struct Entry {
    handle: Handle,
    pending: Window,
    current: Option<Window>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        unsafe { destroy_handle(self.handle) };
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
    subscription: *mut Subscription,
}

impl Tracker {
    pub fn new(changed: impl Fn() + 'static) -> Self {
        let display = gdk::Display::default().expect("toplevel tracker requires a GTK display");
        let state = Rc::new(State {
            windows: RefCell::default(),
            changed: Rc::new(changed),
            queued: Rc::default(),
        });
        let subscription = unsafe {
            let is_wayland = glib::gobject_ffi::g_type_check_instance_is_a(
                display.as_ptr().cast(),
                gdk_wayland_display_get_type(),
            ) != 0;
            if !is_wayland {
                ptr::null_mut()
            } else {
                let wl = gdk_wayland_display_get_wl_display(display.as_ptr());
                let registry = wl_proxy_marshal_flags(
                    wl,
                    WL_DISPLAY_GET_REGISTRY,
                    &wl_registry_interface,
                    wl_proxy_get_version(wl),
                    0,
                    ptr::null::<c_void>(),
                );
                if registry.is_null() {
                    ptr::null_mut()
                } else {
                    let sub = Box::into_raw(Box::new(Subscription {
                        registry,
                        manager: ptr::null_mut(),
                        name: 0,
                        state: Rc::as_ptr(&state).cast(),
                    }));
                    wl_proxy_add_listener(
                        registry,
                        (&REGISTRY_LISTENER as *const RegistryListener).cast(),
                        sub.cast(),
                    );
                    sub
                }
            }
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
            send(handle);
            self.display.flush();
        }
    }

    pub fn activate(&self, id: Id) {
        self.request(id, |handle| {
            let Some(seat) = self.display.default_seat() else {
                return;
            };
            unsafe {
                let is_wl = glib::gobject_ffi::g_type_check_instance_is_a(
                    seat.as_ptr().cast(),
                    gdk_wayland_seat_get_type(),
                ) != 0;
                if is_wl {
                    let wl_seat = gdk_wayland_seat_get_wl_seat(seat.as_ptr());
                    if !wl_seat.is_null() {
                        wl_proxy_marshal_flags(
                            handle,
                            ZWLR_HANDLE_ACTIVATE,
                            ptr::null(),
                            wl_proxy_get_version(handle),
                            0,
                            wl_seat,
                        );
                    }
                }
            }
        });
    }

    pub fn minimize(&self, id: Id, minimized: bool) {
        self.request(id, |handle| unsafe {
            let opcode = if minimized {
                ZWLR_HANDLE_SET_MINIMIZED
            } else {
                ZWLR_HANDLE_UNSET_MINIMIZED
            };
            wl_proxy_marshal_flags(handle, opcode, ptr::null(), wl_proxy_get_version(handle), 0);
        });
    }

    pub fn close(&self, id: Id) {
        self.request(id, |handle| unsafe {
            wl_proxy_marshal_flags(
                handle,
                ZWLR_HANDLE_CLOSE,
                ptr::null(),
                wl_proxy_get_version(handle),
                0,
            );
        });
    }

    pub fn set_rectangle(
        &self,
        id: Id,
        surface: &gdk::Surface,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> bool {
        if width < 0 || height < 0 {
            return false;
        }
        let proxy = self
            .state
            .windows
            .borrow()
            .entries
            .iter()
            .find(|entry| entry.pending.id == id)
            .map(|entry| entry.handle);
        let Some(handle) = proxy else {
            return false;
        };
        unsafe {
            let is_wl = glib::gobject_ffi::g_type_check_instance_is_a(
                surface.as_ptr().cast(),
                gdk_wayland_surface_get_type(),
            ) != 0;
            if !is_wl {
                return false;
            }
            let wl_surface = gdk_wayland_surface_get_wl_surface(surface.as_ptr());
            if wl_surface.is_null() {
                return false;
            }
            wl_proxy_marshal_flags(
                handle,
                ZWLR_HANDLE_SET_RECTANGLE,
                ptr::null(),
                wl_proxy_get_version(handle),
                0,
                wl_surface,
                x as c_int,
                y as c_int,
                width as c_int,
                height as c_int,
            );
        }
        true
    }

    pub fn flush(&self) {
        self.display.flush();
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        if let Some(id) = self.state.queued.take() {
            id.remove();
        }
        self.state.windows.borrow_mut().entries.clear();
        if !self.subscription.is_null() {
            unsafe {
                let sub = Box::from_raw(self.subscription);
                if !sub.manager.is_null() {
                    wl_proxy_marshal_flags(
                        sub.manager,
                        ZWLR_MGR_STOP,
                        ptr::null(),
                        wl_proxy_get_version(sub.manager),
                        0,
                    );
                    wl_proxy_destroy(sub.manager);
                }
                wl_proxy_destroy(sub.registry);
            }
            self.display.flush();
        }
    }
}

unsafe fn opened(data: Data, handle: Handle) {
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

unsafe fn reset(data: Data) {
    let state = unsafe { &*data.cast::<State>() };
    state.windows.borrow_mut().entries.clear();
    state.notify();
}

unsafe extern "C" fn title(data: Data, handle: Handle, text: *const c_char) {
    if text.is_null() {
        return;
    }
    let state = unsafe { &*data.cast::<State>() };
    if let Some(entry) = state.windows.borrow_mut().find(handle) {
        entry.pending.title = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
    }
}

unsafe extern "C" fn app_id(data: Data, handle: Handle, text: *const c_char) {
    if text.is_null() {
        return;
    }
    let state = unsafe { &*data.cast::<State>() };
    if let Some(entry) = state.windows.borrow_mut().find(handle) {
        entry.pending.app_id = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
    }
}

unsafe extern "C" fn flags(data: Data, handle: Handle, array: *const WlArray) {
    let state = unsafe { &*data.cast::<State>() };
    if let Some(entry) = state.windows.borrow_mut().find(handle) {
        let mut active = false;
        let mut minimized = false;
        if !array.is_null() {
            let arr = unsafe { &*array };
            let count = arr.size / std::mem::size_of::<u32>();
            if !arr.data.is_null() && count > 0 {
                let slice = unsafe { std::slice::from_raw_parts(arr.data.cast::<u32>(), count) };
                for &val in slice {
                    if val == ZWLR_STATE_ACTIVATED {
                        active = true;
                    }
                    if val == ZWLR_STATE_MINIMIZED {
                        minimized = true;
                    }
                }
            }
        }
        entry.pending.active = active;
        entry.pending.minimized = minimized;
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

static HANDLE_LISTENER: HandleListener = HandleListener {
    title,
    app_id,
    output_enter: output,
    output_leave: output,
    state: flags,
    done,
    closed,
    parent,
};
