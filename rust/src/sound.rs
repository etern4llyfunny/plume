//! Safe wrapper around `PlumeSound` in `plume-sound.c`.

use gtk::glib::{self, translate::*};
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::NonNull,
};

#[repr(C)]
struct RawSound {
    _private: [u8; 0],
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

type RawCallback = unsafe extern "C" fn(*mut RawSound, i32, *mut c_void);

unsafe extern "C" {
    fn plume_sound_new(changed: RawCallback, data: *mut c_void) -> *mut RawSound;
    fn plume_sound_connect(sound: *mut RawSound);
    fn plume_sound_free(sound: *mut RawSound);
    fn plume_sound_default_state(
        sound: *mut RawSound,
        input: glib::ffi::gboolean,
        percent: *mut i32,
        muted: *mut glib::ffi::gboolean,
    ) -> glib::ffi::gboolean;
    fn plume_sound_set_default_volume(
        sound: *mut RawSound,
        input: glib::ffi::gboolean,
        percent: i32,
    ) -> glib::ffi::gboolean;
    fn plume_sound_set_default_mute(
        sound: *mut RawSound,
        input: glib::ffi::gboolean,
        muted: glib::ffi::gboolean,
    ) -> glib::ffi::gboolean;
    fn plume_sound_icon(
        input: glib::ffi::gboolean,
        muted: glib::ffi::gboolean,
        percent: i32,
    ) -> *const c_char;
}

type BoxedCallback = Box<dyn Fn(SoundStatus)>;

pub struct Sound {
    raw: NonNull<RawSound>,
    callback: *mut BoxedCallback,
}

impl Sound {
    pub fn new(on_change: impl Fn(SoundStatus) + 'static) -> Self {
        unsafe extern "C" fn trampoline(_sound: *mut RawSound, status: i32, data: *mut c_void) {
            let status = match status {
                0 => SoundStatus::Ready,
                1 => SoundStatus::Offline,
                _ => SoundStatus::Failed,
            };
            // SAFETY: callback pointer remains valid until Drop calls plume_sound_free.
            let callback = unsafe { &*data.cast::<BoxedCallback>() };
            callback(status);
        }
        let callback = Box::into_raw(Box::new(Box::new(on_change) as BoxedCallback));
        // SAFETY: runs on the GTK/GLib main thread and registers a static trampoline.
        let raw = unsafe { plume_sound_new(trampoline, callback.cast()) };
        let raw = NonNull::new(raw).expect("plume_sound_new must return a valid handle");
        Self { raw, callback }
    }

    pub fn connect(&self) {
        // SAFETY: self.raw is live until Drop.
        unsafe { plume_sound_connect(self.raw.as_ptr()) };
    }

    pub fn default_device(&self, input: bool) -> Option<DeviceState> {
        let mut percent = 0;
        let mut muted = 0;
        // SAFETY: self.raw is live and both out-pointers are valid stack slots.
        let ok: bool = unsafe {
            from_glib(plume_sound_default_state(
                self.raw.as_ptr(),
                input.into(),
                &mut percent,
                &mut muted,
            ))
        };
        ok.then_some(DeviceState {
            percent,
            muted: unsafe { from_glib(muted) },
        })
    }

    pub fn set_default_volume(&self, input: bool, percent: i32) -> bool {
        // SAFETY: self.raw is live until Drop.
        unsafe { from_glib(plume_sound_set_default_volume(self.raw.as_ptr(), input.into(), percent)) }
    }

    pub fn set_default_mute(&self, input: bool, muted: bool) -> bool {
        // SAFETY: self.raw is live until Drop.
        unsafe {
            from_glib(plume_sound_set_default_mute(
                self.raw.as_ptr(),
                input.into(),
                muted.into(),
            ))
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: free the PulseAudio context before dropping the callback closure.
        unsafe {
            plume_sound_free(self.raw.as_ptr());
            drop(Box::from_raw(self.callback));
        }
    }
}

pub fn icon(input: bool, muted: bool, percent: i32) -> &'static str {
    // SAFETY: plume_sound_icon returns static ASCII icon names.
    unsafe { CStr::from_ptr(plume_sound_icon(input.into(), muted.into(), percent)) }
        .to_str()
        .unwrap_or("audio-volume-muted-symbolic")
}
