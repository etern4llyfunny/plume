//! Typed access to the clipboard history helpers in `plume-history.c`.

use gtk::glib::{self, translate::*};
use std::{ffi::c_char, ptr};

#[repr(C)]
struct RawClipItem {
    is_image: glib::ffi::gboolean,
    data: *mut c_char,
}

unsafe extern "C" {
    fn plume_history_enabled() -> glib::ffi::gboolean;
    fn plume_history_read() -> *mut glib::ffi::GPtrArray;
    fn plume_history_store(image: glib::ffi::gboolean) -> glib::ffi::gboolean;
    fn plume_history_remove(item: *const RawClipItem) -> glib::ffi::gboolean;
    fn plume_history_bytes(item: *const RawClipItem) -> *mut glib::ffi::GBytes;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClipItem {
    pub is_image: bool,
    pub data: String,
}

impl ClipItem {
    fn with_raw<T>(&self, f: impl FnOnce(*const RawClipItem) -> T) -> T {
        let data: Stash<'_, *const c_char, _> = self.data.to_glib_none();
        let raw = RawClipItem {
            is_image: self.is_image.into(),
            // SAFETY: plume_history_remove and plume_history_bytes only read data.
            data: data.0.cast_mut(),
        };
        f(&raw)
    }
}

pub fn enabled() -> bool {
    // SAFETY: reads privacy.ini and returns a GLib boolean.
    unsafe { from_glib(plume_history_enabled()) }
}

pub fn read() -> Vec<ClipItem> {
    // SAFETY: plume_history_read returns a newly allocated GPtrArray of ClipItem
    // owned by the caller with a free function that frees both strings and structs.
    unsafe {
        let array = plume_history_read();
        let len = (*array).len as usize;
        let pdata = (*array).pdata as *const *const RawClipItem;
        let mut items = Vec::with_capacity(len);
        for i in 0..len {
            let raw = &*(*pdata.add(i));
            if raw.data.is_null() {
                continue;
            }
            let data: String = from_glib_none(raw.data);
            items.push(ClipItem {
                is_image: from_glib(raw.is_image),
                data,
            });
        }
        glib::ffi::g_ptr_array_unref(array);
        items
    }
}

pub fn store(image: bool) -> bool {
    // SAFETY: reads stdin and persists history under a file lock.
    unsafe { from_glib(plume_history_store(image.into())) }
}

pub fn remove(item: Option<&ClipItem>) -> bool {
    // SAFETY: NULL clears all items; otherwise borrows the item for the call.
    unsafe {
        from_glib(match item {
            Some(item) => item.with_raw(|raw| plume_history_remove(raw)),
            None => plume_history_remove(ptr::null()),
        })
    }
}

pub fn bytes(item: &ClipItem) -> Option<glib::Bytes> {
    // SAFETY: returns a newly allocated GBytes or NULL if unavailable.
    unsafe { from_glib_full(item.with_raw(|raw| plume_history_bytes(raw))) }
}
