//! Per-item shell callback: veto permanent deletion and retain independent
//! evidence that the actual operation produced a file in the Recycle Bin.
use std::ffi::{c_void, OsString};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const TSF_DELETE_RECYCLE_IF_POSSIBLE: u32 = 0x80;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;
const E_ABORT: i32 = 0x8000_4004u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const E_FAIL: i32 = 0x8000_4005u32 as i32;

#[repr(C)]
#[derive(PartialEq, Eq)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const IID_IUNKNOWN: Guid = Guid {
    d1: 0, d2: 0, d3: 0,
    d4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
};
const IID_SINK: Guid = Guid {
    d1: 0x04b0_f1a7, d2: 0x9490, d3: 0x44bc,
    d4: [0x96, 0xe1, 0x42, 0x96, 0xa3, 0x12, 0x52, 0xe2],
};

#[derive(Default)]
struct State {
    pre_seen: bool,
    vetoed: bool,
    post_seen: bool,
    delete_result: i32,
    payload: Option<PathBuf>,
}

// The interface contains all 19 slots in SDK order. The non-delete callbacks
// have their full ABI signatures even though this sink is used only by DeleteItem.
#[repr(C)]
struct SinkVtable {
    query_interface: unsafe extern "system" fn(*mut SinkObject, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut SinkObject) -> u32,
    release: unsafe extern "system" fn(*mut SinkObject) -> u32,
    start: unsafe extern "system" fn(*mut SinkObject) -> i32,
    finish: unsafe extern "system" fn(*mut SinkObject, i32) -> i32,
    pre_rename: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, *const u16) -> i32,
    post_rename: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, *const u16, i32, *mut c_void) -> i32,
    pre_move: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, *mut c_void, *const u16) -> i32,
    post_move: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, *mut c_void, *const u16, i32, *mut c_void) -> i32,
    pre_copy: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, *mut c_void, *const u16) -> i32,
    post_copy: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, *mut c_void, *const u16, i32, *mut c_void) -> i32,
    pre_delete: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void) -> i32,
    post_delete: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, i32, *mut c_void) -> i32,
    pre_new: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, *const u16) -> i32,
    post_new: unsafe extern "system" fn(*mut SinkObject, u32, *mut c_void, *const u16, *const u16, u32, i32, *mut c_void) -> i32,
    update: unsafe extern "system" fn(*mut SinkObject, u32, u32) -> i32,
    reset: unsafe extern "system" fn(*mut SinkObject) -> i32,
    pause: unsafe extern "system" fn(*mut SinkObject) -> i32,
    resume: unsafe extern "system" fn(*mut SinkObject) -> i32,
}

#[repr(C)]
struct SinkObject {
    vtable: *const SinkVtable,
    refs: AtomicU32,
    state: Arc<Mutex<State>>,
}

/// Owns the initial COM reference. Keep alive through PerformOperations and
/// confirm(), then let the shell release its own references before dropping it.
pub(crate) struct RecycleSink {
    object: *mut SinkObject,
    state: Arc<Mutex<State>>,
}

impl RecycleSink {
    pub(crate) fn new() -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let object = Box::into_raw(Box::new(SinkObject {
            vtable: &VTABLE,
            refs: AtomicU32::new(1),
            state: state.clone(),
        }));
        Self { object, state }
    }

    pub(crate) fn as_raw(&self) -> *mut c_void {
        self.object.cast()
    }

    pub(crate) fn vetoed(&self) -> bool {
        self.state.lock().unwrap_or_else(|error| error.into_inner()).vetoed
    }

    /// Source disappearance is insufficient: require both callbacks and the
    /// actual newly-created Recycle Bin item supplied by PostDeleteItem.
    pub(crate) fn confirm(&self) -> io::Result<PathBuf> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !state.pre_seen || state.vetoed {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "shell did not confirm recyclable deletion; operation vetoed"));
        }
        if !state.post_seen {
            return Err(io::Error::other("shell omitted recycle result callback"));
        }
        if state.delete_result < 0 {
            return Err(hresult_error(state.delete_result));
        }
        let payload = state.payload.as_ref().ok_or_else(|| io::Error::other("shell did not produce a Recycle Bin item"))?;
        std::fs::symlink_metadata(payload)?;
        Ok(payload.clone())
    }
}

impl Drop for RecycleSink {
    fn drop(&mut self) {
        unsafe { release(self.object); }
    }
}

fn hresult_error(status: i32) -> io::Error {
    let raw = status as u32;
    if raw & 0xffff_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((raw & 0xffff) as i32)
    } else {
        io::Error::other(format!("shell deletion failed: HRESULT 0x{raw:08X}"))
    }
}

unsafe extern "system" fn query_interface(this: *mut SinkObject, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return E_POINTER; }
    *out = std::ptr::null_mut();
    if iid.is_null() { return E_POINTER; }
    if *iid == IID_IUNKNOWN || *iid == IID_SINK {
        *out = this.cast();
        add_ref(this);
        0
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(this: *mut SinkObject) -> u32 {
    (*this).refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: *mut SinkObject) -> u32 {
    let remaining = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if remaining == 0 { drop(Box::from_raw(this)); }
    remaining
}

unsafe extern "system" fn pre_delete(this: *mut SinkObject, flags: u32, _: *mut c_void) -> i32 {
    let mut state = (*this).state.lock().unwrap_or_else(|error| error.into_inner());
    state.pre_seen = true;
    // Returning a failure HRESULT cancels this delete and all later operations.
    if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE == 0 {
        state.vetoed = true;
        E_ABORT
    } else {
        0
    }
}

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(memory: *mut c_void);
}

unsafe fn filesystem_path(item: *mut c_void) -> Option<PathBuf> {
    if item.is_null() { return None; }
    type GetDisplayName = unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> i32;
    let vtable = *(item as *const *const *const c_void);
    let get_name: GetDisplayName = std::mem::transmute(*vtable.add(5));
    let mut name = std::ptr::null_mut();
    let status = get_name(item, SIGDN_FILESYSPATH, &mut name);
    if status < 0 || name.is_null() {
        if !name.is_null() { CoTaskMemFree(name.cast()); }
        return None;
    }
    let mut length = 0;
    while *name.add(length) != 0 { length += 1; }
    let path = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(name, length)));
    CoTaskMemFree(name.cast());
    Some(path)
}

unsafe extern "system" fn post_delete(this: *mut SinkObject, _: u32, _: *mut c_void, status: i32, newly_created: *mut c_void) -> i32 {
    let payload = if status >= 0 { filesystem_path(newly_created) } else { None };
    let mut state = (*this).state.lock().unwrap_or_else(|error| error.into_inner());
    state.post_seen = true;
    if state.delete_result >= 0 { state.delete_result = status; }
    // Microsoft documents NULL newly_created as permanent deletion. Fail closed
    // as well when its filesystem path cannot be independently inspected.
    state.payload = payload;
    if status < 0 { status } else if state.payload.is_none() { E_FAIL } else { 0 }
}

unsafe extern "system" fn ok0(_: *mut SinkObject) -> i32 { 0 }
unsafe extern "system" fn finish(_: *mut SinkObject, _: i32) -> i32 { 0 }
unsafe extern "system" fn pre_rename(_: *mut SinkObject, _: u32, _: *mut c_void, _: *const u16) -> i32 { 0 }
unsafe extern "system" fn post_rename(_: *mut SinkObject, _: u32, _: *mut c_void, _: *const u16, _: i32, _: *mut c_void) -> i32 { 0 }
unsafe extern "system" fn pre_move(_: *mut SinkObject, _: u32, _: *mut c_void, _: *mut c_void, _: *const u16) -> i32 { 0 }
unsafe extern "system" fn post_move(_: *mut SinkObject, _: u32, _: *mut c_void, _: *mut c_void, _: *const u16, _: i32, _: *mut c_void) -> i32 { 0 }
unsafe extern "system" fn post_new(_: *mut SinkObject, _: u32, _: *mut c_void, _: *const u16, _: *const u16, _: u32, _: i32, _: *mut c_void) -> i32 { 0 }
unsafe extern "system" fn update(_: *mut SinkObject, _: u32, _: u32) -> i32 { 0 }

static VTABLE: SinkVtable = SinkVtable {
    query_interface, add_ref, release,
    start: ok0, finish,
    pre_rename, post_rename,
    pre_move, post_move,
    pre_copy: pre_move, post_copy: post_move,
    pre_delete, post_delete,
    pre_new: pre_rename, post_new,
    update, reset: ok0, pause: ok0, resume: ok0,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (SinkObject, Arc<Mutex<State>>) {
        let state = Arc::new(Mutex::new(State::default()));
        let object = SinkObject {
            vtable: &VTABLE,
            refs: AtomicU32::new(1),
            state: state.clone(),
        };
        (object, state)
    }

    #[test]
    fn pre_delete_vetoes_missing_recycle_flag() {
        let (mut object, state) = fixture();
        let status = unsafe { pre_delete(&mut object, 0, std::ptr::null_mut()) };
        assert_eq!(status, E_ABORT);
        let state = state.lock().unwrap_or_else(|e| e.into_inner());
        assert!(state.pre_seen);
        assert!(state.vetoed);
    }

    #[test]
    fn pre_delete_accepts_only_explicit_recycle_flag() {
        let (mut object, state) = fixture();
        let status = unsafe {
            pre_delete(&mut object, TSF_DELETE_RECYCLE_IF_POSSIBLE, std::ptr::null_mut())
        };
        assert_eq!(status, 0);
        let state = state.lock().unwrap_or_else(|e| e.into_inner());
        assert!(state.pre_seen);
        assert!(!state.vetoed);
    }

    #[test]
    fn post_delete_with_null_created_item_fails_closed() {
        let (mut object, state) = fixture();
        let status = unsafe {
            post_delete(&mut object, 0, std::ptr::null_mut(), 0, std::ptr::null_mut())
        };
        assert_eq!(status, E_FAIL);
        let state = state.lock().unwrap_or_else(|e| e.into_inner());
        assert!(state.post_seen);
        assert_eq!(state.delete_result, 0);
        assert!(state.payload.is_none());
    }

    #[test]
    fn win32_hresult_is_unwrapped_for_existing_error_classifiers() {
        let error = hresult_error(0x8007_0020u32 as i32);
        assert_eq!(error.raw_os_error(), Some(32));
    }
}
