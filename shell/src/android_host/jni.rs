#![allow(unsafe_code, clippy::missing_safety_doc)]

use std::{
    ffi::{c_char, c_void},
    ptr, slice,
    sync::OnceLock,
};

use zedone_ui::QrPermission;

use super::AndroidNativeHost;

type JavaVm = *mut *const *const c_void;
type JniEnv = *mut *const *const c_void;
type JObject = *mut c_void;
type JClass = JObject;
type JString = JObject;
type JByteArray = JObject;
type JMethodId = *mut c_void;
type JSize = i32;
type JInt = i32;
type JLong = i64;
type JFloat = f32;
type JBoolean = u8;
type JChar = u16;
type JByte = i8;

#[repr(C)]
#[derive(Clone, Copy)]
union JValue {
    z: JBoolean,
    i: JInt,
    j: JLong,
    l: JObject,
}

const JNI_OK: JInt = 0;
const JNI_EDETACHED: JInt = -2;
const JNI_VERSION_1_6: JInt = 0x0001_0006;
const JNI_ABORT: JInt = 2;

const VM_ATTACH_CURRENT_THREAD: usize = 4;
const VM_DETACH_CURRENT_THREAD: usize = 5;
const VM_GET_ENV: usize = 6;

const IDX_FIND_CLASS: usize = 6;
const IDX_EXCEPTION_CLEAR: usize = 17;
const IDX_PUSH_LOCAL_FRAME: usize = 19;
const IDX_POP_LOCAL_FRAME: usize = 20;
const IDX_NEW_GLOBAL_REF: usize = 21;
const IDX_GET_STATIC_METHOD_ID: usize = 113;
const IDX_CALL_STATIC_OBJECT_METHOD_A: usize = 116;
const IDX_CALL_STATIC_BOOLEAN_METHOD_A: usize = 119;
const IDX_CALL_STATIC_INT_METHOD_A: usize = 131;
const IDX_CALL_STATIC_VOID_METHOD_A: usize = 143;
const IDX_NEW_STRING: usize = 163;
const IDX_GET_STRING_LENGTH: usize = 164;
const IDX_GET_STRING_CHARS: usize = 165;
const IDX_RELEASE_STRING_CHARS: usize = 166;
const IDX_GET_ARRAY_LENGTH: usize = 171;
const IDX_NEW_BYTE_ARRAY: usize = 176;
const IDX_GET_BYTE_ARRAY_ELEMENTS: usize = 184;
const IDX_RELEASE_BYTE_ARRAY_ELEMENTS: usize = 192;
const IDX_SET_BYTE_ARRAY_REGION: usize = 208;
const IDX_EXCEPTION_CHECK: usize = 228;

struct BridgeCallbacks {
    vm: usize,
    bridge_class: usize,
    secret_access: usize,
    backup_tree: usize,
    copy_clipboard: usize,
    open_external_url: usize,
    launch_saf: usize,
    qr_effect: usize,
    notify_frame: usize,
    install_update_apk: usize,
}

static CALLBACKS: OnceLock<BridgeCallbacks> = OnceLock::new();

unsafe fn vm_fn<T>(vm: JavaVm, index: usize) -> T {
    let table = unsafe { *vm };
    let slot = unsafe { *table.add(index) };
    unsafe { std::mem::transmute_copy(&slot) }
}

unsafe fn env_fn<T>(env: JniEnv, index: usize) -> T {
    let table = unsafe { *env };
    let slot = unsafe { *table.add(index) };
    unsafe { std::mem::transmute_copy(&slot) }
}

unsafe fn clear_exception(env: JniEnv) -> bool {
    let check: unsafe extern "C" fn(JniEnv) -> JBoolean =
        unsafe { env_fn(env, IDX_EXCEPTION_CHECK) };
    if unsafe { check(env) } != 0 {
        let clear: unsafe extern "C" fn(JniEnv) = unsafe { env_fn(env, IDX_EXCEPTION_CLEAR) };
        unsafe { clear(env) };
        true
    } else {
        false
    }
}

unsafe fn read_jstring(env: JniEnv, value: JString) -> Option<String> {
    if env.is_null() || value.is_null() {
        return None;
    }
    let get_len: unsafe extern "C" fn(JniEnv, JString) -> JSize =
        unsafe { env_fn(env, IDX_GET_STRING_LENGTH) };
    let get_chars: unsafe extern "C" fn(JniEnv, JString, *mut JBoolean) -> *const JChar =
        unsafe { env_fn(env, IDX_GET_STRING_CHARS) };
    let release_chars: unsafe extern "C" fn(JniEnv, JString, *const JChar) =
        unsafe { env_fn(env, IDX_RELEASE_STRING_CHARS) };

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

unsafe fn make_jstring(env: JniEnv, value: &str) -> JString {
    if env.is_null() {
        return ptr::null_mut();
    }
    let units: Vec<u16> = value.encode_utf16().collect();
    let Ok(len) = JSize::try_from(units.len()) else {
        return ptr::null_mut();
    };
    let new_str: unsafe extern "C" fn(JniEnv, *const JChar, JSize) -> JString =
        unsafe { env_fn(env, IDX_NEW_STRING) };
    let ptr = if units.is_empty() {
        [].as_ptr()
    } else {
        units.as_ptr()
    };
    unsafe { new_str(env, ptr, len) }
}

unsafe fn read_jbyte_array(env: JniEnv, array: JByteArray) -> Option<Vec<u8>> {
    if env.is_null() || array.is_null() {
        return None;
    }
    let get_len: unsafe extern "C" fn(JniEnv, JObject) -> JSize =
        unsafe { env_fn(env, IDX_GET_ARRAY_LENGTH) };
    let get_elems: unsafe extern "C" fn(JniEnv, JByteArray, *mut JBoolean) -> *mut JByte =
        unsafe { env_fn(env, IDX_GET_BYTE_ARRAY_ELEMENTS) };
    let release_elems: unsafe extern "C" fn(JniEnv, JByteArray, *mut JByte, JInt) =
        unsafe { env_fn(env, IDX_RELEASE_BYTE_ARRAY_ELEMENTS) };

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

unsafe fn make_jbyte_array(env: JniEnv, data: Option<&[u8]>) -> JByteArray {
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
        unsafe { env_fn(env, IDX_NEW_BYTE_ARRAY) };
    let set_region: unsafe extern "C" fn(JniEnv, JByteArray, JSize, JSize, *const JByte) =
        unsafe { env_fn(env, IDX_SET_BYTE_ARRAY_REGION) };

    let arr = unsafe { new_arr(env, len) };
    if arr.is_null() {
        return ptr::null_mut();
    }
    if !bytes.is_empty() {
        unsafe { set_region(env, arr, 0, len, bytes.as_ptr() as *const JByte) };
    }
    arr
}

fn with_attached_env<R>(work: impl FnOnce(JniEnv, &BridgeCallbacks) -> R) -> Option<R> {
    let cb = CALLBACKS.get()?;
    let vm = cb.vm as JavaVm;
    if vm.is_null() {
        return None;
    }
    let get_env: unsafe extern "C" fn(JavaVm, *mut *mut c_void, JInt) -> JInt =
        unsafe { vm_fn(vm, VM_GET_ENV) };
    let attach: unsafe extern "C" fn(JavaVm, *mut JniEnv, *mut c_void) -> JInt =
        unsafe { vm_fn(vm, VM_ATTACH_CURRENT_THREAD) };
    let detach: unsafe extern "C" fn(JavaVm) -> JInt =
        unsafe { vm_fn(vm, VM_DETACH_CURRENT_THREAD) };

    let mut raw_env: *mut c_void = ptr::null_mut();
    let status = unsafe { get_env(vm, &mut raw_env, JNI_VERSION_1_6) };
    let (env, should_detach) = if status == JNI_OK && !raw_env.is_null() {
        (raw_env as JniEnv, false)
    } else if status == JNI_EDETACHED {
        let mut attached: JniEnv = ptr::null_mut();
        if unsafe { attach(vm, &mut attached, ptr::null_mut()) } != JNI_OK || attached.is_null() {
            return None;
        }
        (attached, true)
    } else {
        return None;
    };

    let push_frame: unsafe extern "C" fn(JniEnv, JInt) -> JInt =
        unsafe { env_fn(env, IDX_PUSH_LOCAL_FRAME) };
    let pop_frame: unsafe extern "C" fn(JniEnv, JObject) -> JObject =
        unsafe { env_fn(env, IDX_POP_LOCAL_FRAME) };
    let pushed = unsafe { push_frame(env, 16) } == JNI_OK;
    let out = work(env, cb);
    if pushed {
        unsafe {
            pop_frame(env, ptr::null_mut());
        }
    }
    if should_detach {
        unsafe {
            detach(vm);
        }
    }
    Some(out)
}

pub(super) fn host_secret_access(
    op: &str,
    namespace: &str,
    slot: &str,
    data: Option<&[u8]>,
) -> Option<Vec<u8>> {
    with_attached_env(|env, cb| {
        let j_op = unsafe { make_jstring(env, op) };
        let j_ns = unsafe { make_jstring(env, namespace) };
        let j_slot = unsafe { make_jstring(env, slot) };
        let j_data = unsafe { make_jbyte_array(env, data) };
        let args = [
            JValue { l: j_op },
            JValue { l: j_ns },
            JValue { l: j_slot },
            JValue { l: j_data },
        ];
        let call: unsafe extern "C" fn(JniEnv, JClass, JMethodId, *const JValue) -> JObject =
            unsafe { env_fn(env, IDX_CALL_STATIC_OBJECT_METHOD_A) };
        let result = unsafe {
            call(
                env,
                cb.bridge_class as JClass,
                cb.secret_access as JMethodId,
                args.as_ptr(),
            )
        };
        if unsafe { clear_exception(env) } || result.is_null() {
            return None;
        }
        unsafe { read_jbyte_array(env, result) }
    })
    .flatten()
}

pub(super) fn host_backup_tree(request_json: &str) -> Option<String> {
    with_attached_env(|env, cb| {
        let j_req = unsafe { make_jstring(env, request_json) };
        let args = [JValue { l: j_req }];
        let call: unsafe extern "C" fn(JniEnv, JClass, JMethodId, *const JValue) -> JObject =
            unsafe { env_fn(env, IDX_CALL_STATIC_OBJECT_METHOD_A) };
        let result = unsafe {
            call(
                env,
                cb.bridge_class as JClass,
                cb.backup_tree as JMethodId,
                args.as_ptr(),
            )
        };
        if unsafe { clear_exception(env) } || result.is_null() {
            return None;
        }
        unsafe { read_jstring(env, result) }
    })
    .flatten()
}

pub(super) fn host_copy_to_clipboard(text: &str) -> bool {
    with_attached_env(|env, cb| {
        let j_text = unsafe { make_jstring(env, text) };
        let args = [JValue { l: j_text }];
        let call: unsafe extern "C" fn(JniEnv, JClass, JMethodId, *const JValue) -> JBoolean =
            unsafe { env_fn(env, IDX_CALL_STATIC_BOOLEAN_METHOD_A) };
        let ok = unsafe {
            call(
                env,
                cb.bridge_class as JClass,
                cb.copy_clipboard as JMethodId,
                args.as_ptr(),
            )
        };
        if unsafe { clear_exception(env) } {
            false
        } else {
            ok != 0
        }
    })
    .unwrap_or(false)
}

pub(super) fn host_open_external_url(url: &str) -> bool {
    with_attached_env(|env, cb| {
        let j_url = unsafe { make_jstring(env, url) };
        let args = [JValue { l: j_url }];
        let call: unsafe extern "C" fn(JniEnv, JClass, JMethodId, *const JValue) -> JBoolean =
            unsafe { env_fn(env, IDX_CALL_STATIC_BOOLEAN_METHOD_A) };
        let ok = unsafe {
            call(
                env,
                cb.bridge_class as JClass,
                cb.open_external_url as JMethodId,
                args.as_ptr(),
            )
        };
        if unsafe { clear_exception(env) } {
            false
        } else {
            ok != 0
        }
    })
    .unwrap_or(false)
}

pub(super) fn host_launch_saf(kind: i32, suggested_name: &str) -> bool {
    with_attached_env(|env, cb| {
        let j_name = unsafe { make_jstring(env, suggested_name) };
        let args = [JValue { i: kind }, JValue { l: j_name }];
        let call: unsafe extern "C" fn(JniEnv, JClass, JMethodId, *const JValue) -> JBoolean =
            unsafe { env_fn(env, IDX_CALL_STATIC_BOOLEAN_METHOD_A) };
        let ok = unsafe {
            call(
                env,
                cb.bridge_class as JClass,
                cb.launch_saf as JMethodId,
                args.as_ptr(),
            )
        };
        if unsafe { clear_exception(env) } {
            false
        } else {
            ok != 0
        }
    })
    .unwrap_or(false)
}

pub(super) fn host_qr_effect(effect: i32, generation: u64) {
    let _ = with_attached_env(|env, cb| {
        let args = [
            JValue { i: effect },
            JValue {
                j: generation as JLong,
            },
        ];
        let call: unsafe extern "C" fn(JniEnv, JClass, JMethodId, *const JValue) =
            unsafe { env_fn(env, IDX_CALL_STATIC_VOID_METHOD_A) };
        unsafe {
            call(
                env,
                cb.bridge_class as JClass,
                cb.qr_effect as JMethodId,
                args.as_ptr(),
            );
            clear_exception(env);
        }
    });
}

pub(super) fn host_notify_frame() {
    let _ = with_attached_env(|env, cb| {
        let call: unsafe extern "C" fn(JniEnv, JClass, JMethodId, *const JValue) =
            unsafe { env_fn(env, IDX_CALL_STATIC_VOID_METHOD_A) };
        unsafe {
            call(
                env,
                cb.bridge_class as JClass,
                cb.notify_frame as JMethodId,
                ptr::null(),
            );
            clear_exception(env);
        }
    });
}

pub(super) fn host_install_update_apk(
    apk_path: &str,
    expected_cert_sha256: &str,
    expected_channel: &str,
) -> i32 {
    with_attached_env(|env, cb| {
        let j_path = unsafe { make_jstring(env, apk_path) };
        let j_cert = unsafe { make_jstring(env, expected_cert_sha256) };
        let j_channel = unsafe { make_jstring(env, expected_channel) };
        let args = [
            JValue { l: j_path },
            JValue { l: j_cert },
            JValue { l: j_channel },
        ];
        let call: unsafe extern "C" fn(JniEnv, JClass, JMethodId, *const JValue) -> JInt =
            unsafe { env_fn(env, IDX_CALL_STATIC_INT_METHOD_A) };
        let status = unsafe {
            call(
                env,
                cb.bridge_class as JClass,
                cb.install_update_apk as JMethodId,
                args.as_ptr(),
            )
        };
        if unsafe { clear_exception(env) } {
            5
        } else {
            status
        }
    })
    .unwrap_or(5)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn JNI_OnLoad(vm: JavaVm, _reserved: *mut c_void) -> JInt {
    let get_env: unsafe extern "C" fn(JavaVm, *mut *mut c_void, JInt) -> JInt =
        unsafe { vm_fn(vm, VM_GET_ENV) };
    let mut raw_env: *mut c_void = ptr::null_mut();
    if unsafe { get_env(vm, &mut raw_env, JNI_VERSION_1_6) } != JNI_OK || raw_env.is_null() {
        return -1;
    }
    let env = raw_env as JniEnv;
    let find_class: unsafe extern "C" fn(JniEnv, *const c_char) -> JClass =
        unsafe { env_fn(env, IDX_FIND_CLASS) };
    let new_global: unsafe extern "C" fn(JniEnv, JObject) -> JObject =
        unsafe { env_fn(env, IDX_NEW_GLOBAL_REF) };
    let get_static: unsafe extern "C" fn(
        JniEnv,
        JClass,
        *const c_char,
        *const c_char,
    ) -> JMethodId = unsafe { env_fn(env, IDX_GET_STATIC_METHOD_ID) };

    let local_cls = unsafe { find_class(env, c"app/zedone/local/NativeBridge".as_ptr()) };
    if local_cls.is_null() || unsafe { clear_exception(env) } {
        return -1;
    }
    let global_cls = unsafe { new_global(env, local_cls) };
    if global_cls.is_null() {
        return -1;
    }

    let lookup = |name: &std::ffi::CStr, sig: &std::ffi::CStr| -> Option<usize> {
        let id = unsafe { get_static(env, global_cls, name.as_ptr(), sig.as_ptr()) };
        if id.is_null() || unsafe { clear_exception(env) } {
            None
        } else {
            Some(id as usize)
        }
    };

    let (
        Some(secret_access),
        Some(backup_tree),
        Some(copy_clipboard),
        Some(open_external_url),
        Some(launch_saf),
        Some(qr_effect),
        Some(notify_frame),
        Some(install_update_apk),
    ) = (
        lookup(
            c"hostSecretAccess",
            c"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[B)[B",
        ),
        lookup(c"hostBackupTree", c"(Ljava/lang/String;)Ljava/lang/String;"),
        lookup(c"hostCopyToClipboard", c"(Ljava/lang/String;)Z"),
        lookup(c"hostOpenExternalUrl", c"(Ljava/lang/String;)Z"),
        lookup(c"hostLaunchSaf", c"(ILjava/lang/String;)Z"),
        lookup(c"hostQrEffect", c"(IJ)V"),
        lookup(c"hostNotifyFrame", c"()V"),
        lookup(
            c"hostInstallUpdateApk",
            c"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
        ),
    )
    else {
        return -1;
    };

    let _ = CALLBACKS.set(BridgeCallbacks {
        vm: vm as usize,
        bridge_class: global_cls as usize,
        secret_access,
        backup_tree,
        copy_clipboard,
        open_external_url,
        launch_saf,
        qr_effect,
        notify_frame,
        install_update_apk,
    });
    JNI_VERSION_1_6
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeOpenOrAttach(
    env: JniEnv,
    _class: JClass,
    files_dir: JString,
    app_title: JString,
    system_dark: JBoolean,
) -> JByteArray {
    let Some(files) = (unsafe { read_jstring(env, files_dir) }) else {
        return ptr::null_mut();
    };
    let title = unsafe { read_jstring(env, app_title) }.unwrap_or_else(|| "ZeDone".to_owned());
    let bytes = AndroidNativeHost::open_or_attach(files, title, system_dark != 0);
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeSetViewport(
    env: JniEnv,
    _class: JClass,
    width_dp: JFloat,
    height_dp: JFloat,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.set_viewport(width_dp, height_dp));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeRenderIfDirty(
    env: JniEnv,
    _class: JClass,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.render_if_dirty());
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeRenderForce(
    env: JniEnv,
    _class: JClass,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| Some(host.render_force()));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeScroll(
    env: JniEnv,
    _class: JClass,
    dx_dp: JFloat,
    dy_dp: JFloat,
    x_dp: JFloat,
    y_dp: JFloat,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.scroll(dx_dp, dy_dp, x_dp, y_dp));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeTap(
    env: JniEnv,
    _class: JClass,
    x_dp: JFloat,
    y_dp: JFloat,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.tap(x_dp, y_dp));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeInvokeNode(
    env: JniEnv,
    _class: JClass,
    node_id: JInt,
) -> JByteArray {
    let bytes = if node_id > 0 {
        AndroidNativeHost::with_live(|host| host.invoke_node(node_id as u32))
    } else {
        None
    };
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeFocusMove(
    env: JniEnv,
    _class: JClass,
    forward: JBoolean,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.focus_move(forward != 0));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeActivateFocused(
    env: JniEnv,
    _class: JClass,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.activate_focused());
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeBackPressed(
    env: JniEnv,
    _class: JClass,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.back_pressed());
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeSetTheme(
    env: JniEnv,
    _class: JClass,
    dark: JBoolean,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.set_theme(dark != 0));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeSetSystemTheme(
    env: JniEnv,
    _class: JClass,
    dark: JBoolean,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.set_system_theme(dark != 0));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeSetFontScale(
    env: JniEnv,
    _class: JClass,
    scale: JFloat,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.set_font_scale(scale));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeEditorTextChanged(
    env: JniEnv,
    _class: JClass,
    field: JInt,
    text: JString,
) -> JByteArray {
    let Some(value) = (unsafe { read_jstring(env, text) }) else {
        return ptr::null_mut();
    };
    let bytes = AndroidNativeHost::with_live(|host| host.editor_text_changed(field, value));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeEditorAction(
    env: JniEnv,
    _class: JClass,
    action: JInt,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.editor_action(action));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeOnBackground(
    _env: JniEnv,
    _class: JClass,
) {
    let _ = AndroidNativeHost::with_live(|host| {
        host.on_background();
        Some(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeOnResume(
    env: JniEnv,
    _class: JClass,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.on_resume());
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeSafFolderResult(
    env: JniEnv,
    _class: JClass,
    status: JInt,
    root: JString,
) -> JByteArray {
    let root_value = unsafe { read_jstring(env, root) };
    let bytes = AndroidNativeHost::with_live(|host| host.saf_folder_result(status, root_value));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeImportChunk(
    env: JniEnv,
    _class: JClass,
    offset: JInt,
    data: JByteArray,
) -> JBoolean {
    let Some(chunk) = (unsafe { read_jbyte_array(env, data) }) else {
        return 0;
    };
    AndroidNativeHost::with_live(|host| host.import_chunk(offset as usize, chunk))
        .unwrap_or(false)
        .into()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeSafImportResult(
    env: JniEnv,
    _class: JClass,
    status: JInt,
    total: JInt,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.saf_import_result(status, total as usize));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeExportChunk(
    env: JniEnv,
    _class: JClass,
    offset: JInt,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.export_chunk(offset as usize));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeSafExportResult(
    env: JniEnv,
    _class: JClass,
    status: JInt,
    label: JString,
) -> JByteArray {
    let text = unsafe { read_jstring(env, label) };
    let bytes = AndroidNativeHost::with_live(|host| host.saf_export_result(status, text));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeQrPermissionChecked(
    env: JniEnv,
    _class: JClass,
    generation: JLong,
    state: JInt,
) -> JByteArray {
    let perm = match state {
        0 => QrPermission::Granted,
        1 => QrPermission::Denied,
        _ => QrPermission::Prompt,
    };
    let bytes =
        AndroidNativeHost::with_live(|host| host.qr_permission_checked(generation as u64, perm));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeQrPermissionResult(
    env: JniEnv,
    _class: JClass,
    generation: JLong,
    granted: JBoolean,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| {
        host.qr_permission_result(generation as u64, granted != 0)
    });
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeQrFrame(
    env: JniEnv,
    _class: JClass,
    generation: JLong,
    luma: JByteArray,
    width: JInt,
    height: JInt,
    row_stride: JInt,
) -> JByteArray {
    let Some(bytes_in) = (unsafe { read_jbyte_array(env, luma) }) else {
        return ptr::null_mut();
    };
    let bytes = AndroidNativeHost::with_live(|host| {
        host.qr_frame(
            generation as u64,
            &bytes_in,
            width.max(0) as usize,
            height.max(0) as usize,
            row_stride.max(0) as usize,
        )
    });
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeQrCameraError(
    env: JniEnv,
    _class: JClass,
    generation: JLong,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.qr_camera_error(generation as u64));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeQrCameraStopped(
    env: JniEnv,
    _class: JClass,
    generation: JLong,
    ok: JBoolean,
) -> JByteArray {
    let bytes =
        AndroidNativeHost::with_live(|host| host.qr_camera_stopped(generation as u64, ok != 0));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeUpdateInstallPermissionResult(
    env: JniEnv,
    _class: JClass,
    granted: JBoolean,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.update_install_permission(granted != 0));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeUpdateInstallResult(
    env: JniEnv,
    _class: JClass,
    status: JInt,
) -> JByteArray {
    let bytes = AndroidNativeHost::with_live(|host| host.update_install_result(status));
    unsafe { make_jbyte_array(env, bytes.as_deref()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeDebugSnapshot(
    env: JniEnv,
    _class: JClass,
) -> JString {
    let json = AndroidNativeHost::debug_snapshot();
    unsafe { make_jstring(env, &json) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeDebugExecuteCommand(
    env: JniEnv,
    _class: JClass,
    operation: JString,
    body_json: JString,
) -> JString {
    #[cfg(debug_assertions)]
    {
        let Some(op) = (unsafe { read_jstring(env, operation) }) else {
            return unsafe { make_jstring(env, "") };
        };
        let body = unsafe { read_jstring(env, body_json) }.unwrap_or_else(|| "{}".to_owned());
        let reply = AndroidNativeHost::debug_execute_command(&op, &body);
        unsafe { make_jstring(env, &reply) }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = (operation, body_json);
        unsafe { make_jstring(env, "") }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_app_zedone_local_NativeBridge_nativeDebugResetHost(
    _env: JniEnv,
    _class: JClass,
) {
    #[cfg(debug_assertions)]
    AndroidNativeHost::reset_for_test();
}
