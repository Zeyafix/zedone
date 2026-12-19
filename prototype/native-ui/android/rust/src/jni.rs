#![allow(unsafe_code)]

use std::{ffi::c_void, path::PathBuf, ptr, slice};

use zedone_native_ui::WorkloadKind;

use crate::AndroidRuntime;

type JniEnv = *mut *const *const c_void;
type JObject = *mut c_void;
type JClass = JObject;
type JString = JObject;
type JByteArray = JObject;
type JSize = i32;
type JInt = i32;
type JLong = i64;
type JFloat = f32;
type JBoolean = u8;
type JChar = u16;
type JByte = i8;

const IDX_GET_STRING_LENGTH: usize = 164;
const IDX_GET_STRING_CHARS: usize = 165;
const IDX_RELEASE_STRING_CHARS: usize = 166;
const IDX_GET_ARRAY_LENGTH: usize = 171;
const IDX_NEW_BYTE_ARRAY: usize = 176;
const IDX_GET_BYTE_ARRAY_ELEMENTS: usize = 184;
const IDX_RELEASE_BYTE_ARRAY_ELEMENTS: usize = 192;
const IDX_SET_BYTE_ARRAY_REGION: usize = 208;
const JNI_ABORT: JInt = 2;

unsafe fn fn_ptr<T>(env: JniEnv, index: usize) -> T {
    let table = unsafe { *env };
    let slot = unsafe { *table.add(index) };
    unsafe { std::mem::transmute_copy(&slot) }
}

unsafe fn read_jstring(env: JniEnv, value: JString) -> Option<String> {
    if env.is_null() || value.is_null() {
        return None;
    }
    let get_len: unsafe extern "C" fn(JniEnv, JString) -> JSize =
        unsafe { fn_ptr(env, IDX_GET_STRING_LENGTH) };
    let get_chars: unsafe extern "C" fn(JniEnv, JString, *mut JBoolean) -> *const JChar =
        unsafe { fn_ptr(env, IDX_GET_STRING_CHARS) };
    let release_chars: unsafe extern "C" fn(JniEnv, JString, *const JChar) =
        unsafe { fn_ptr(env, IDX_RELEASE_STRING_CHARS) };

    let len = unsafe { get_len(env, value) };
    if len <= 0 {
        return Some(String::new());
    }
    let ptr = unsafe { get_chars(env, value, ptr::null_mut()) };
    if ptr.is_null() {
        return None;
    }
    let units = unsafe { slice::from_raw_parts(ptr, len as usize) };
    let text = String::from_utf16_lossy(units);
    unsafe { release_chars(env, value, ptr) };
    Some(text)
}

unsafe fn read_jbyte_array(env: JniEnv, array: JByteArray) -> Option<Vec<u8>> {
    if env.is_null() || array.is_null() {
        return None;
    }
    let get_len: unsafe extern "C" fn(JniEnv, JObject) -> JSize =
        unsafe { fn_ptr(env, IDX_GET_ARRAY_LENGTH) };
    let get_elems: unsafe extern "C" fn(JniEnv, JByteArray, *mut JBoolean) -> *mut JByte =
        unsafe { fn_ptr(env, IDX_GET_BYTE_ARRAY_ELEMENTS) };
    let release_elems: unsafe extern "C" fn(JniEnv, JByteArray, *mut JByte, JInt) =
        unsafe { fn_ptr(env, IDX_RELEASE_BYTE_ARRAY_ELEMENTS) };

    let len = unsafe { get_len(env, array) };
    if len <= 0 {
        return Some(Vec::new());
    }
    let ptr = unsafe { get_elems(env, array, ptr::null_mut()) };
    if ptr.is_null() {
        return None;
    }
    let bytes = unsafe { slice::from_raw_parts(ptr as *const u8, len as usize) }.to_vec();
    unsafe { release_elems(env, array, ptr, JNI_ABORT) };
    Some(bytes)
}

unsafe fn make_jbyte_array(env: JniEnv, data: Option<Vec<u8>>) -> JByteArray {
    let Some(bytes) = data else {
        return ptr::null_mut();
    };
    if env.is_null() {
        return ptr::null_mut();
    }
    let Ok(len) = JSize::try_from(bytes.len()) else {
        return ptr::null_mut();
    };
    let new_arr: unsafe extern "C" fn(JniEnv, JSize) -> JByteArray =
        unsafe { fn_ptr(env, IDX_NEW_BYTE_ARRAY) };
    let set_region: unsafe extern "C" fn(JniEnv, JByteArray, JSize, JSize, *const JByte) =
        unsafe { fn_ptr(env, IDX_SET_BYTE_ARRAY_REGION) };

    let arr = unsafe { new_arr(env, len) };
    if arr.is_null() {
        return ptr::null_mut();
    }
    if !bytes.is_empty() {
        unsafe { set_region(env, arr, 0, len, bytes.as_ptr() as *const JByte) };
    }
    arr
}

unsafe fn with_runtime<R>(handle: JLong, f: impl FnOnce(&mut AndroidRuntime) -> R) -> Option<R> {
    if handle == 0 {
        return None;
    }
    let rt = unsafe { &mut *(handle as usize as *mut AndroidRuntime) };
    Some(f(rt))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeOpen(
    env: JniEnv,
    _class: JClass,
    data_dir: JString,
    workload: JInt,
    archive: JByteArray,
) -> JLong {
    let Some(dir) = (unsafe { read_jstring(env, data_dir) }) else {
        return 0;
    };
    let kind = if workload == 0 {
        WorkloadKind::Small
    } else {
        WorkloadKind::K1
    };
    let archive_bytes = unsafe { read_jbyte_array(env, archive) };
    match AndroidRuntime::open(&PathBuf::from(dir), kind, archive_bytes.as_deref()) {
        Ok(rt) => Box::into_raw(Box::new(rt)) as usize as JLong,
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeClose(
    _env: JniEnv,
    _class: JClass,
    handle: JLong,
) {
    if handle != 0 {
        let rt = unsafe { Box::from_raw(handle as usize as *mut AndroidRuntime) };
        rt.close();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeSetViewport(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
    width_dp: JFloat,
    height_dp: JFloat,
) -> JByteArray {
    let bytes =
        unsafe { with_runtime(handle, |rt| rt.set_viewport(width_dp, height_dp)) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeRenderIfDirty(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.render_if_dirty()) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeRenderForce(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.render_force()) };
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeScroll(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
    dx_dp: JFloat,
    dy_dp: JFloat,
    x_dp: JFloat,
    y_dp: JFloat,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.scroll(dx_dp, dy_dp, x_dp, y_dp)) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeTap(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
    x_dp: JFloat,
    y_dp: JFloat,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.tap(x_dp, y_dp)) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeInvokeNode(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
    node_id: JInt,
) -> JByteArray {
    let bytes = if node_id > 0 {
        unsafe { with_runtime(handle, |rt| rt.invoke_node(node_id as u32)) }.flatten()
    } else {
        None
    };
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeFocusMove(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
    forward: JBoolean,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.focus_move(forward != 0)) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeActivateFocused(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.activate_focused()) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeSetTheme(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
    dark: JBoolean,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.set_theme(dark != 0)) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeEditorTextChanged(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
    field: JInt,
    text: JString,
) -> JByteArray {
    let Some(value) = (unsafe { read_jstring(env, text) }) else {
        return ptr::null_mut();
    };
    let bytes =
        unsafe { with_runtime(handle, |rt| rt.editor_text_changed(field, value)) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeEditorUndo(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.editor_undo()) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeEditorRedo(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.editor_redo()) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeEditorSave(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.editor_save()) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeEditorCancel(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.editor_cancel()) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeOnBackground(
    _env: JniEnv,
    _class: JClass,
    handle: JLong,
) {
    let _ = unsafe { with_runtime(handle, |rt| rt.on_background()) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_prototype_NativeBridge_nativeOnResume(
    env: JniEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    let bytes = unsafe { with_runtime(handle, |rt| rt.on_resume()) }.flatten();
    unsafe { make_jbyte_array(env, bytes) }
}
