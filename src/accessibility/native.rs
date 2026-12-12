//! Synchronous libatspi bindings for one short-lived scan.
//!
//! The desktop, children, component interface and state sets all transfer a
//! full GObject reference (Atspi-2.0.gir). GetExtents returns a boxed struct
//! instead. A missing/vanished object is a normal result during a live scan.

use std::{
    ffi::c_void,
    ptr::{NonNull, null_mut},
};

use anyhow::{Context, Result, ensure};

type Ptr = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Extents {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[link(name = "atspi")]
unsafe extern "C" {
    fn atspi_init() -> i32;
    fn atspi_set_timeout(ms: i32, startup_ms: i32);
    fn atspi_get_desktop(index: i32) -> Ptr;
    fn atspi_accessible_get_process_id(obj: Ptr, error: *mut Ptr) -> u32;
    fn atspi_accessible_get_child_count(obj: Ptr, error: *mut Ptr) -> i32;
    fn atspi_accessible_get_child_at_index(obj: Ptr, index: i32, error: *mut Ptr) -> Ptr;
    fn atspi_accessible_get_name(obj: Ptr, error: *mut Ptr) -> *mut std::ffi::c_char;
    fn atspi_accessible_get_role(obj: Ptr, error: *mut Ptr) -> u32;
    fn atspi_accessible_get_state_set(obj: Ptr) -> Ptr;
    fn atspi_state_set_contains(states: Ptr, state: u32) -> i32;
    fn atspi_accessible_get_text_iface(obj: Ptr) -> Ptr;
    fn atspi_text_get_caret_offset(text: Ptr, error: *mut Ptr) -> i32;
    fn atspi_text_get_text(
        text: Ptr,
        start: i32,
        end: i32,
        error: *mut Ptr,
    ) -> *mut std::ffi::c_char;
    fn atspi_accessible_get_component_iface(obj: Ptr) -> Ptr;
    fn atspi_component_get_extents(obj: Ptr, coords: u32, error: *mut Ptr) -> *mut Extents;
}

#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_object_unref(obj: Ptr);
}

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_free(ptr: Ptr);
}

struct Object(NonNull<c_void>);

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: this non-cloneable handle owns one transferred reference.
        unsafe { g_object_unref(self.0.as_ptr()) }
    }
}

pub(super) struct Node(Object);
pub(super) struct States(Object);

impl States {
    pub fn has(&self, state: u32) -> bool {
        // SAFETY: States is only constructed from a live AtspiStateSet.
        unsafe { atspi_state_set_contains(self.0.0.as_ptr(), state) != 0 }
    }
}

impl Node {
    pub fn desktop() -> Result<Self> {
        // SAFETY: Keydex invokes libatspi on a single thread in the scanner.
        unsafe {
            atspi_set_timeout(100, 100);
            ensure!(
                matches!(atspi_init(), 0 | 1),
                "AT-SPI initialization failed"
            );
            Self::from_accessible(atspi_get_desktop(0)).context("AT-SPI desktop unavailable")
        }
    }

    fn from_accessible(ptr: Ptr) -> Option<Self> {
        NonNull::new(ptr).map(|p| Self(Object(p)))
    }

    fn ptr(&self) -> Ptr {
        self.0.0.as_ptr()
    }

    pub fn name(&self) -> String {
        // SAFETY: libatspi returns a transfer-full, NUL-terminated string or NULL.
        unsafe {
            let ptr = atspi_accessible_get_name(self.ptr(), null_mut());
            if ptr.is_null() {
                return String::new();
            }
            let s = std::ffi::CStr::from_ptr(ptr)
                .to_string_lossy()
                .chars()
                .take(512)
                .collect();
            g_free(ptr.cast());
            s
        }
    }

    pub fn pid(&self) -> u32 {
        // SAFETY: Node owns an AtspiAccessible. GError** is optional here
        // and below, so a disappearing app need not abort the whole scan.
        unsafe { atspi_accessible_get_process_id(self.ptr(), null_mut()) }
    }

    pub fn children(&self, limit: i32) -> impl Iterator<Item = Node> + '_ {
        // SAFETY: the iterator borrows the parent for all child lookups.
        let count = unsafe { atspi_accessible_get_child_count(self.ptr(), null_mut()) };
        (0..count.min(limit)).filter_map(|i| unsafe {
            Self::from_accessible(atspi_accessible_get_child_at_index(
                self.ptr(),
                i,
                null_mut(),
            ))
        })
    }

    pub fn role(&self) -> u32 {
        // SAFETY: self owns an AtspiAccessible.
        unsafe { atspi_accessible_get_role(self.ptr(), null_mut()) }
    }

    pub fn states(&self) -> Option<States> {
        // SAFETY: get_state_set returns a new reference or NULL.
        let states = unsafe { atspi_accessible_get_state_set(self.ptr()) };
        NonNull::new(states).map(|p| States(Object(p)))
    }

    pub fn matches_caret(&self, expected: &str, before: usize) -> bool {
        let Ok(length) = i32::try_from(expected.chars().count()) else {
            return false;
        };
        if length == 0 || length > 4096 || before > length as usize {
            return false;
        }
        // SAFETY: the text interface owns a reference until the last call.
        // The returned UTF-8 string is transfer-full and freed after comparison.
        unsafe {
            let Some(text) = NonNull::new(atspi_accessible_get_text_iface(self.ptr())) else {
                return false;
            };
            let text = Object(text);
            let caret = atspi_text_get_caret_offset(text.0.as_ptr(), null_mut());
            if caret < before as i32 {
                return false;
            }
            let start = caret - before as i32;
            let Some(end) = start.checked_add(length) else {
                return false;
            };
            let ptr = atspi_text_get_text(text.0.as_ptr(), start, end, null_mut());
            if ptr.is_null() {
                return false;
            }
            let matches = std::ffi::CStr::from_ptr(ptr).to_bytes() == expected.as_bytes();
            g_free(ptr.cast());
            matches
        }
    }

    pub fn extents(&self) -> Option<Extents> {
        const WINDOW: u32 = 1; // ATSPI_COORD_TYPE_WINDOW
        // SAFETY: the component reference outlives the call. Copy the
        // returned C struct before freeing its allocation exactly once.
        unsafe {
            let component = Object(NonNull::new(atspi_accessible_get_component_iface(
                self.ptr(),
            ))?);
            let ptr = atspi_component_get_extents(component.0.as_ptr(), WINDOW, null_mut());
            let value = ptr.as_ref().copied()?;
            g_free(ptr.cast());
            Some(value)
        }
    }
}
