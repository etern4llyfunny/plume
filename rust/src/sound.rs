//! Pure Rust PulseAudio/PipeWire client (replaces `plume-sound.c`).

use gtk::glib;
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_char, c_int, c_uint, c_void},
    ptr,
    rc::Rc,
    time::Duration,
};

const PA_VOLUME_NORM: u32 = 65536;
const PA_INVALID_INDEX: u32 = u32::MAX;
const PA_CHANNELS_MAX: usize = 32;

const PA_CONTEXT_READY: c_int = 4;
const PA_CONTEXT_FAILED: c_int = 5;
const PA_CONTEXT_TERMINATED: c_int = 6;
const PA_CONTEXT_NOAUTOSPAWN: c_uint = 1;

const PA_SUBSCRIPTION_MASK_SINK: c_uint = 1;
const PA_SUBSCRIPTION_MASK_SOURCE: c_uint = 2;
const PA_SUBSCRIPTION_MASK_SERVER: c_uint = 128;

// Verified offsets from <pulse/introspect.h> on Linux x86_64.
#[cfg(not(target_arch = "x86_64"))]
compile_error!("plume::sound struct offsets are only verified on x86_64 Linux");
const OFF_SERVER_DEFAULT_SINK: usize = 48;
const OFF_SERVER_DEFAULT_SOURCE: usize = 56;
const OFF_SINK_NAME: usize = 0;
const OFF_SINK_INDEX: usize = 8;
const OFF_SINK_DESC: usize = 16;
const OFF_SINK_VOLUME: usize = 172;
const OFF_SINK_MUTE: usize = 304;
const OFF_SOURCE_NAME: usize = 0;
const OFF_SOURCE_INDEX: usize = 8;
const OFF_SOURCE_DESC: usize = 16;
const OFF_SOURCE_VOLUME: usize = 172;
const OFF_SOURCE_MUTE: usize = 304;
const OFF_SOURCE_MONITOR_OF_SINK: usize = 308;
const OFF_SINK_INPUT_INDEX: usize = 0;
const OFF_SINK_INPUT_CLIENT: usize = 20;
const OFF_SINK_INPUT_SINK: usize = 24;
const OFF_SOURCE_OUTPUT_INDEX: usize = 0;
const OFF_SOURCE_OUTPUT_CLIENT: usize = 20;
const OFF_SOURCE_OUTPUT_SOURCE: usize = 24;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PaCvolume {
    pub channels: u8,
    pub values: [u32; PA_CHANNELS_MAX],
}

#[repr(C)]
struct PaGlibMainloop {
    _priv: [u8; 0],
}
#[repr(C)]
struct PaMainloopApi {
    _priv: [u8; 0],
}
#[repr(C)]
struct PaContext {
    _priv: [u8; 0],
}
#[repr(C)]
struct PaOperation {
    _priv: [u8; 0],
}

type PaContextNotifyCb = Option<unsafe extern "C" fn(*mut PaContext, *mut c_void)>;
type PaContextSuccessCb = Option<unsafe extern "C" fn(*mut PaContext, c_int, *mut c_void)>;
type PaContextSubscribeCb =
    Option<unsafe extern "C" fn(*mut PaContext, c_uint, u32, *mut c_void)>;
type PaServerInfoCb = Option<unsafe extern "C" fn(*mut PaContext, *const u8, *mut c_void)>;
type PaListInfoCb = Option<unsafe extern "C" fn(*mut PaContext, *const u8, c_int, *mut c_void)>;

unsafe extern "C" {
    fn pa_glib_mainloop_new(c: *mut glib::ffi::GMainContext) -> *mut PaGlibMainloop;
    fn pa_glib_mainloop_free(g: *mut PaGlibMainloop);
    fn pa_glib_mainloop_get_api(g: *mut PaGlibMainloop) -> *mut PaMainloopApi;

    fn pa_context_new(mainloop: *mut PaMainloopApi, name: *const c_char) -> *mut PaContext;
    fn pa_context_unref(c: *mut PaContext);
    fn pa_context_connect(
        c: *mut PaContext,
        server: *const c_char,
        flags: c_uint,
        api: *const c_void,
    ) -> c_int;
    fn pa_context_disconnect(c: *mut PaContext);
    fn pa_context_get_state(c: *const PaContext) -> c_int;
    fn pa_context_set_state_callback(c: *mut PaContext, cb: PaContextNotifyCb, data: *mut c_void);
    fn pa_context_set_subscribe_callback(
        c: *mut PaContext,
        cb: PaContextSubscribeCb,
        data: *mut c_void,
    );
    fn pa_context_subscribe(
        c: *mut PaContext,
        m: c_uint,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_get_server_info(
        c: *mut PaContext,
        cb: PaServerInfoCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_get_sink_info_list(
        c: *mut PaContext,
        cb: PaListInfoCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_get_source_info_list(
        c: *mut PaContext,
        cb: PaListInfoCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_set_sink_volume_by_index(
        c: *mut PaContext,
        idx: u32,
        volume: *const PaCvolume,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_set_source_volume_by_index(
        c: *mut PaContext,
        idx: u32,
        volume: *const PaCvolume,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_set_sink_mute_by_index(
        c: *mut PaContext,
        idx: u32,
        mute: c_int,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_set_source_mute_by_index(
        c: *mut PaContext,
        idx: u32,
        mute: c_int,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_set_default_sink(
        c: *mut PaContext,
        name: *const c_char,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_set_default_source(
        c: *mut PaContext,
        name: *const c_char,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_get_sink_input_info_list(
        c: *mut PaContext,
        cb: PaListInfoCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_get_source_output_info_list(
        c: *mut PaContext,
        cb: PaListInfoCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_move_sink_input_by_index(
        c: *mut PaContext,
        idx: u32,
        sink_idx: u32,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_context_move_source_output_by_index(
        c: *mut PaContext,
        idx: u32,
        source_idx: u32,
        cb: PaContextSuccessCb,
        data: *mut c_void,
    ) -> *mut PaOperation;
    fn pa_operation_unref(o: *mut PaOperation);
    fn pa_cvolume_valid(v: *const PaCvolume) -> c_int;
    fn pa_cvolume_max(v: *const PaCvolume) -> u32;
    fn pa_cvolume_scale(v: *mut PaCvolume, max: u32) -> *mut PaCvolume;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundStatus {
    Ready,
    Offline,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceState {
    pub percent: i32,
    pub muted: bool,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    pub description: String,
    pub index: u32,
    pub channels: PaCvolume,
    pub percent: i32,
    pub muted: bool,
    pub input: bool,
}

#[derive(Default)]
struct Snapshot {
    devices: [Vec<Device>; 2],
    names: [Option<String>; 2],
}

#[derive(Default, Clone, Copy)]
struct Route {
    from: u32,
    to: u32,
    busy: bool,
}

struct Inner {
    loop_ptr: Cell<*mut PaGlibMainloop>,
    context: Cell<*mut PaContext>,
    changed: Box<dyn Fn(SoundStatus)>,
    current: RefCell<Snapshot>,
    next: RefCell<Snapshot>,
    route: [Cell<Route>; 2],
    idle: RefCell<Option<glib::SourceId>>,
    timeout: RefCell<Option<glib::SourceId>>,
    reconnect: RefCell<Option<glib::SourceId>>,
    reconnect_backoff: Cell<u32>,
    online: Cell<bool>,
    reading: Cell<bool>,
    dirty: Cell<bool>,
    stale: Cell<bool>,
    closed: Cell<bool>,
}

pub struct Sound {
    inner: Rc<Inner>,
}

fn submitted(op: *mut PaOperation) -> bool {
    if op.is_null() {
        return false;
    }
    // SAFETY: unref a valid pa_operation returned by PulseAudio.
    unsafe { pa_operation_unref(op) };
    true
}

unsafe fn read_cstr(base: *const u8, offset: usize) -> Option<String> {
    let ptr = unsafe { *base.add(offset).cast::<*const c_char>() };
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
}

unsafe fn read_u32(base: *const u8, offset: usize) -> u32 {
    unsafe { *base.add(offset).cast::<u32>() }
}

unsafe fn read_i32(base: *const u8, offset: usize) -> i32 {
    unsafe { *base.add(offset).cast::<i32>() }
}

unsafe fn read_cvolume(base: *const u8, offset: usize) -> PaCvolume {
    unsafe { ptr::read_unaligned(base.add(offset).cast::<PaCvolume>()) }
}

impl Inner {
    fn as_ptr(self: &Rc<Self>) -> *mut c_void {
        Rc::as_ptr(self).cast_mut().cast()
    }

    fn clear_timers(&self) {
        if let Some(id) = self.timeout.borrow_mut().take() {
            id.remove();
        }
        if let Some(id) = self.idle.borrow_mut().take() {
            id.remove();
        }
        if let Some(id) = self.reconnect.borrow_mut().take() {
            id.remove();
        }
    }

    fn close_context(&self) {
        self.online.set(false);
        self.reading.set(false);
        self.clear_timers();
        let ctx = self.context.replace(ptr::null_mut());
        if !ctx.is_null() {
            unsafe {
                pa_context_set_state_callback(ctx, None, ptr::null_mut());
                pa_context_set_subscribe_callback(ctx, None, ptr::null_mut());
                pa_context_disconnect(ctx);
                pa_context_unref(ctx);
            }
        }
        for r in &self.route {
            let mut v = r.get();
            v.busy = false;
            r.set(v);
        }
        *self.current.borrow_mut() = Snapshot::default();
        *self.next.borrow_mut() = Snapshot::default();
    }

    fn disconnected(self: &Rc<Self>) {
        self.close_context();
        (self.changed)(SoundStatus::Offline);
        if !self.closed.get() {
            self.schedule_reconnect();
        }
    }

    fn schedule_reconnect(self: &Rc<Self>) {
        if self.reconnect.borrow().is_some() {
            return;
        }
        let secs = match self.reconnect_backoff.get() {
            0 => 1,
            1 => 2,
            2 => 4,
            3 => 8,
            _ => 15,
        };
        self.reconnect_backoff.set(self.reconnect_backoff.get().saturating_add(1).min(4));
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local_once(secs, move || {
            if let Some(sound) = weak.upgrade() {
                sound.reconnect.borrow_mut().take();
                sound.connect();
            }
        });
        *self.reconnect.borrow_mut() = Some(id);
    }

    fn queue_update(self: &Rc<Self>) {
        if !self.online.get() {
            return;
        }
        if self.reading.get() {
            self.dirty.set(true);
        } else if self.idle.borrow().is_none() {
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local_once(Duration::from_millis(32), move || {
                if let Some(sound) = weak.upgrade() {
                    sound.idle.borrow_mut().take();
                    sound.start_update();
                }
            });
            *self.idle.borrow_mut() = Some(id);
        }
    }

    fn start_update(self: &Rc<Self>) {
        if !self.online.get() {
            return;
        }
        self.reading.set(true);
        self.stale.set(false);
        self.dirty.set(false);
        *self.next.borrow_mut() = Snapshot::default();
        let ctx = self.context.get();
        let ok = !ctx.is_null()
            && submitted(unsafe {
                pa_context_get_server_info(ctx, Some(server_info_cb), self.as_ptr())
            });
        if !ok {
            self.read_finished(false);
        }
    }

    fn read_finished(self: &Rc<Self>, success: bool) {
        self.reading.set(false);
        if !self.online.get() {
            return;
        }
        if self.dirty.get() {
            self.queue_update();
        }
        if self.stale.get() {
            return;
        }
        if success {
            let next = std::mem::take(&mut *self.next.borrow_mut());
            *self.current.borrow_mut() = next;
        }
        (self.changed)(if success {
            SoundStatus::Ready
        } else {
            SoundStatus::Failed
        });
    }

    fn add_device(
        &self,
        input: bool,
        index: u32,
        name: Option<String>,
        description: Option<String>,
        volume: PaCvolume,
        mute: i32,
    ) {
        let Some(name) = name else { return };
        if unsafe { pa_cvolume_valid(&volume) } == 0 {
            return;
        }
        let desc = match description {
            Some(d) if !d.is_empty() => d,
            _ => name.clone(),
        };
        let max_vol = unsafe { pa_cvolume_max(&volume) };
        let percent = ((f64::from(max_vol) * 100.0) / f64::from(PA_VOLUME_NORM) + 0.5) as i32;
        self.next.borrow_mut().devices[usize::from(input)].push(Device {
            name,
            description: desc,
            index,
            channels: volume,
            percent,
            muted: mute != 0,
            input,
        });
    }

    fn connect(self: &Rc<Self>) {
        if self.online.get() {
            self.queue_update();
            return;
        }
        if self.timeout.borrow().is_some() {
            return;
        }
        self.close_context();
        let ctx = unsafe {
            let api = pa_glib_mainloop_get_api(self.loop_ptr.get());
            pa_context_new(api, c"Plume".as_ptr())
        };
        self.context.set(ctx);
        if ctx.is_null() {
            self.disconnected();
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local_once(4, move || {
            if let Some(sound) = weak.upgrade() {
                sound.timeout.borrow_mut().take();
                sound.disconnected();
            }
        });
        *self.timeout.borrow_mut() = Some(id);
        unsafe {
            pa_context_set_state_callback(ctx, Some(state_changed_cb), self.as_ptr());
            let rc = pa_context_connect(ctx, ptr::null(), PA_CONTEXT_NOAUTOSPAWN, ptr::null());
            if rc < 0 && self.timeout.borrow().is_some() {
                self.disconnected();
            }
        }
    }

    fn default_device_index(&self, input: bool) -> Option<usize> {
        let snap = self.current.borrow();
        let idx = usize::from(input);
        let list = &snap.devices[idx];
        if list.is_empty() {
            return None;
        }
        if let Some(target) = snap.names[idx].as_deref()
            && let Some(pos) = list.iter().position(|d| d.name == target)
        {
            return Some(pos);
        }
        Some(0)
    }
}

unsafe fn with_inner(data: *mut c_void, f: impl FnOnce(&Rc<Inner>)) {
    // SAFETY: `Sound` keeps `Rc<Inner>` alive until after `close_context` in `Drop`.
    unsafe {
        Rc::increment_strong_count(data.cast::<Inner>());
        let rc = Rc::from_raw(data.cast::<Inner>());
        f(&rc);
    }
}

unsafe extern "C" fn event_cb(
    _ctx: *mut PaContext,
    _ty: c_uint,
    _id: u32,
    data: *mut c_void,
) {
    unsafe { with_inner(data, |sound| sound.queue_update()) };
}

unsafe extern "C" fn state_changed_cb(ctx: *mut PaContext, data: *mut c_void) {
    unsafe {
        with_inner(data, |sound| match pa_context_get_state(ctx) {
            PA_CONTEXT_READY => {
                if let Some(id) = sound.timeout.borrow_mut().take() {
                    id.remove();
                }
                if let Some(id) = sound.reconnect.borrow_mut().take() {
                    id.remove();
                }
                sound.reconnect_backoff.set(0);
                sound.online.set(true);
                pa_context_set_subscribe_callback(ctx, Some(event_cb), sound.as_ptr());
                submitted(pa_context_subscribe(
                    ctx,
                    PA_SUBSCRIPTION_MASK_SERVER
                        | PA_SUBSCRIPTION_MASK_SINK
                        | PA_SUBSCRIPTION_MASK_SOURCE,
                    None,
                    ptr::null_mut(),
                ));
                sound.queue_update();
            }
            PA_CONTEXT_FAILED | PA_CONTEXT_TERMINATED => {
                sound.disconnected();
            }
            _ => {}
        });
    }
}

unsafe extern "C" fn server_info_cb(ctx: *mut PaContext, info: *const u8, data: *mut c_void) {
    unsafe {
        with_inner(data, |sound| {
            if !info.is_null() {
                let mut next = sound.next.borrow_mut();
                next.names[0] = read_cstr(info, OFF_SERVER_DEFAULT_SINK);
                next.names[1] = read_cstr(info, OFF_SERVER_DEFAULT_SOURCE);
                drop(next);
                if submitted(pa_context_get_sink_info_list(
                    ctx,
                    Some(sink_info_cb),
                    sound.as_ptr(),
                )) {
                    return;
                }
            }
            sound.read_finished(false);
        });
    }
}

unsafe extern "C" fn sink_info_cb(
    ctx: *mut PaContext,
    info: *const u8,
    end: c_int,
    data: *mut c_void,
) {
    unsafe {
        with_inner(data, |sound| {
            if end != 0 {
                if end < 0
                    || !submitted(pa_context_get_source_info_list(
                        ctx,
                        Some(source_info_cb),
                        sound.as_ptr(),
                    ))
                {
                    sound.read_finished(false);
                }
            } else if !info.is_null() {
                sound.add_device(
                    false,
                    read_u32(info, OFF_SINK_INDEX),
                    read_cstr(info, OFF_SINK_NAME),
                    read_cstr(info, OFF_SINK_DESC),
                    read_cvolume(info, OFF_SINK_VOLUME),
                    read_i32(info, OFF_SINK_MUTE),
                );
            }
        });
    }
}

unsafe extern "C" fn source_info_cb(
    _ctx: *mut PaContext,
    info: *const u8,
    end: c_int,
    data: *mut c_void,
) {
    unsafe {
        with_inner(data, |sound| {
            if end != 0 {
                sound.read_finished(end > 0);
            } else if !info.is_null()
                && read_u32(info, OFF_SOURCE_MONITOR_OF_SINK) == PA_INVALID_INDEX
            {
                sound.add_device(
                    true,
                    read_u32(info, OFF_SOURCE_INDEX),
                    read_cstr(info, OFF_SOURCE_NAME),
                    read_cstr(info, OFF_SOURCE_DESC),
                    read_cvolume(info, OFF_SOURCE_VOLUME),
                    read_i32(info, OFF_SOURCE_MUTE),
                );
            }
        });
    }
}

unsafe extern "C" fn saved_cb(_ctx: *mut PaContext, success: c_int, data: *mut c_void) {
    unsafe {
        with_inner(data, |sound| {
            if !sound.online.get() {
                return;
            }
            if success == 0 {
                (sound.changed)(SoundStatus::Failed);
            } else {
                sound.queue_update();
            }
        });
    }
}

unsafe extern "C" fn move_playback_cb(
    ctx: *mut PaContext,
    info: *const u8,
    end: c_int,
    data: *mut c_void,
) {
    unsafe {
        with_inner(data, |sound| {
            let mut r = sound.route[0].get();
            if end != 0 {
                r.busy = false;
                sound.route[0].set(r);
            } else if !info.is_null()
                && read_u32(info, OFF_SINK_INPUT_CLIENT) != PA_INVALID_INDEX
                && read_u32(info, OFF_SINK_INPUT_SINK) == r.from
            {
                submitted(pa_context_move_sink_input_by_index(
                    ctx,
                    read_u32(info, OFF_SINK_INPUT_INDEX),
                    r.to,
                    None,
                    ptr::null_mut(),
                ));
            }
        });
    }
}

unsafe extern "C" fn move_capture_cb(
    ctx: *mut PaContext,
    info: *const u8,
    end: c_int,
    data: *mut c_void,
) {
    unsafe {
        with_inner(data, |sound| {
            let mut r = sound.route[1].get();
            if end != 0 {
                r.busy = false;
                sound.route[1].set(r);
            } else if !info.is_null()
                && read_u32(info, OFF_SOURCE_OUTPUT_CLIENT) != PA_INVALID_INDEX
                && read_u32(info, OFF_SOURCE_OUTPUT_SOURCE) == r.from
            {
                submitted(pa_context_move_source_output_by_index(
                    ctx,
                    read_u32(info, OFF_SOURCE_OUTPUT_INDEX),
                    r.to,
                    None,
                    ptr::null_mut(),
                ));
            }
        });
    }
}

unsafe extern "C" fn selected_output_cb(ctx: *mut PaContext, success: c_int, data: *mut c_void) {
    unsafe {
        with_inner(data, |sound| {
            let mut r = sound.route[0].get();
            r.busy = success != 0
                && submitted(pa_context_get_sink_input_info_list(
                    ctx,
                    Some(move_playback_cb),
                    sound.as_ptr(),
                ));
            sound.route[0].set(r);
        });
        saved_cb(ctx, success, data);
    }
}

unsafe extern "C" fn selected_input_cb(ctx: *mut PaContext, success: c_int, data: *mut c_void) {
    unsafe {
        with_inner(data, |sound| {
            let mut r = sound.route[1].get();
            r.busy = success != 0
                && submitted(pa_context_get_source_output_info_list(
                    ctx,
                    Some(move_capture_cb),
                    sound.as_ptr(),
                ));
            sound.route[1].set(r);
        });
        saved_cb(ctx, success, data);
    }
}

impl Sound {
    pub fn new(on_change: impl Fn(SoundStatus) + 'static) -> Self {
        let loop_ptr = unsafe { pa_glib_mainloop_new(ptr::null_mut()) };
        assert!(!loop_ptr.is_null(), "pa_glib_mainloop_new failed");
        Self {
            inner: Rc::new(Inner {
                loop_ptr: Cell::new(loop_ptr),
                context: Cell::new(ptr::null_mut()),
                changed: Box::new(on_change),
                current: RefCell::new(Snapshot::default()),
                next: RefCell::new(Snapshot::default()),
                route: [Cell::new(Route::default()), Cell::new(Route::default())],
                idle: RefCell::new(None),
                timeout: RefCell::new(None),
                reconnect: RefCell::new(None),
                reconnect_backoff: Cell::new(0),
                online: Cell::new(false),
                reading: Cell::new(false),
                dirty: Cell::new(false),
                stale: Cell::new(false),
                closed: Cell::new(false),
            }),
        }
    }

    pub fn is_online(&self) -> bool {
        self.inner.online.get()
    }

    pub fn connect(&self) {
        self.inner.connect();
    }

    pub fn devices(&self, input: bool) -> Vec<Device> {
        self.inner.current.borrow().devices[usize::from(input)].clone()
    }

    pub fn default_full(&self, input: bool) -> Option<Device> {
        let pos = self.inner.default_device_index(input)?;
        self.inner.current.borrow().devices[usize::from(input)]
            .get(pos)
            .cloned()
    }

    pub fn default_device(&self, input: bool) -> Option<DeviceState> {
        let dev = self.default_full(input)?;
        Some(DeviceState {
            percent: dev.percent,
            muted: dev.muted,
        })
    }

    pub fn set_volume(&self, device: &Device, percent: i32) -> bool {
        if !self.inner.online.get() {
            return false;
        }
        let ctx = self.inner.context.get();
        if ctx.is_null() {
            return false;
        }
        let mut volume = device.channels;
        let scaled =
            (f64::from(PA_VOLUME_NORM) * f64::from(percent.clamp(0, 150)) / 100.0 + 0.5) as u32;
        unsafe { pa_cvolume_scale(&mut volume, scaled) };
        if self.inner.reading.get() {
            self.inner.stale.set(true);
        }
        submitted(unsafe {
            if device.input {
                pa_context_set_source_volume_by_index(
                    ctx,
                    device.index,
                    &volume,
                    Some(saved_cb),
                    self.inner.as_ptr(),
                )
            } else {
                pa_context_set_sink_volume_by_index(
                    ctx,
                    device.index,
                    &volume,
                    Some(saved_cb),
                    self.inner.as_ptr(),
                )
            }
        })
    }

    pub fn set_mute(&self, device: &Device, muted: bool) -> bool {
        if !self.inner.online.get() {
            return false;
        }
        let ctx = self.inner.context.get();
        if ctx.is_null() {
            return false;
        }
        if self.inner.reading.get() {
            self.inner.stale.set(true);
        }
        submitted(unsafe {
            if device.input {
                pa_context_set_source_mute_by_index(
                    ctx,
                    device.index,
                    c_int::from(muted),
                    Some(saved_cb),
                    self.inner.as_ptr(),
                )
            } else {
                pa_context_set_sink_mute_by_index(
                    ctx,
                    device.index,
                    c_int::from(muted),
                    Some(saved_cb),
                    self.inner.as_ptr(),
                )
            }
        })
    }

    pub fn select(&self, device: &Device) -> bool {
        if !self.inner.online.get() {
            return false;
        }
        let ctx = self.inner.context.get();
        if ctx.is_null() {
            return false;
        }
        let slot = usize::from(device.input);
        let mut r = self.inner.route[slot].get();
        if r.busy {
            return false;
        }
        let prev = self.default_full(device.input);
        r.from = prev.map_or(PA_INVALID_INDEX, |d| d.index);
        r.to = device.index;
        let Ok(c_name) = CString::new(device.name.as_str()) else {
            return false;
        };
        if self.inner.reading.get() {
            self.inner.stale.set(true);
        }
        r.busy = submitted(unsafe {
            if device.input {
                pa_context_set_default_source(
                    ctx,
                    c_name.as_ptr(),
                    Some(selected_input_cb),
                    self.inner.as_ptr(),
                )
            } else {
                pa_context_set_default_sink(
                    ctx,
                    c_name.as_ptr(),
                    Some(selected_output_cb),
                    self.inner.as_ptr(),
                )
            }
        });
        self.inner.route[slot].set(r);
        r.busy
    }

    pub fn set_default_volume(&self, input: bool, percent: i32) -> bool {
        let Some(dev) = self.default_full(input) else {
            return false;
        };
        self.set_volume(&dev, percent)
    }

    pub fn set_default_mute(&self, input: bool, muted: bool) -> bool {
        let Some(dev) = self.default_full(input) else {
            return false;
        };
        self.set_mute(&dev, muted)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.close_context();
        let loop_ptr = self.loop_ptr.replace(ptr::null_mut());
        if !loop_ptr.is_null() {
            glib::idle_add_local_once(move || {
                // SAFETY: context is already closed and the active GSource dispatch has returned.
                unsafe { pa_glib_mainloop_free(loop_ptr) };
            });
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.inner.closed.set(true);
        self.inner.close_context();
    }
}

pub fn icon(input: bool, muted: bool, percent: i32) -> &'static str {
    if input {
        return if muted {
            "microphone-sensitivity-muted-symbolic"
        } else {
            "microphone-sensitivity-high-symbolic"
        };
    }
    if muted || percent == 0 {
        return "audio-volume-muted-symbolic";
    }
    if percent < 34 {
        "audio-volume-low-symbolic"
    } else if percent < 67 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pa_cvolume_matches_c_abi() {
        assert_eq!(std::mem::size_of::<PaCvolume>(), 132);
        assert_eq!(std::mem::offset_of!(PaCvolume, channels), 0);
        assert_eq!(std::mem::offset_of!(PaCvolume, values), 4);
    }
}
