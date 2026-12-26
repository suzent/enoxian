//! What the core needs from Android before anything else runs.

use std::{ffi::CString, io::Write};

use jni::{
    objects::{JClass, JObject},
    JNIEnv,
};

#[link(name = "log")]
extern "C" {
    fn __android_log_write(
        priority: std::ffi::c_int,
        tag: *const std::ffi::c_char,
        text: *const std::ffi::c_char,
    ) -> std::ffi::c_int;
}

const ANDROID_LOG_INFO: std::ffi::c_int = 4;

/// One line of logcat per event.
struct Logcat;

impl Write for Logcat {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let line = String::from_utf8_lossy(bytes).replace('\0', "");
        if let Ok(text) = CString::new(line.trim_end()) {
            // SAFETY: both strings are NUL-terminated and outlive the call.
            unsafe {
                __android_log_write(ANDROID_LOG_INFO, c"enoxian".as_ptr(), text.as_ptr());
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// `Native.install(context)` in the app. Gives Iroh the application's Context:
/// the phone's DNS servers can only be read through it, and without them every
/// lookup would go to public ones.
#[no_mangle]
pub extern "system" fn Java_com_enoxian_app_Native_install(
    env: JNIEnv,
    _class: JClass,
    context: JObject,
) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = tracing_subscriber::fmt()
            .with_env_filter("warn,enoxian_core=info,enoxian_mobile=info")
            .with_ansi(false)
            .without_time()
            .with_writer(|| Logcat)
            .try_init();
        let (Ok(vm), Ok(context)) = (env.get_java_vm(), env.new_global_ref(context)) else {
            tracing::warn!("no application context; using public DNS servers");
            return;
        };
        // SAFETY: the VM lives as long as the process, and the reference to the
        // application Context is never released.
        unsafe {
            iroh::dns::install_android_jni_context(
                vm.get_java_vm_pointer().cast(),
                context.as_obj().as_raw().cast(),
            );
        }
        std::mem::forget(context);
    });
}
