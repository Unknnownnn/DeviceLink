#[cfg(target_os = "android")]
use std::sync::{Arc, OnceLock};

#[cfg(target_os = "android")]
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
#[cfg(target_os = "android")]
use jni::sys::{jboolean, jint, jstring, JNI_TRUE};
#[cfg(target_os = "android")]
use jni::{JNIEnv, JavaVM};

#[cfg(target_os = "android")]
use crate::manager::AndroidEngine;
#[cfg(target_os = "android")]
use crate::state::PlatformBridge;

#[cfg(target_os = "android")]
static ENGINE: OnceLock<Arc<AndroidEngine>> = OnceLock::new();

#[cfg(target_os = "android")]
struct JniBridge {
    vm: JavaVM,
    callback_cls: GlobalRef,
}

#[cfg(target_os = "android")]
impl JniBridge {
    fn call_void_str(&self, method: &str, sig: &str, args: &[&str]) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let cls: &JClass = self.callback_cls.as_obj().into();
        let mut jstrings = Vec::with_capacity(args.len());
        for s in args {
            match env.new_string(s) {
                Ok(js) => jstrings.push(js),
                Err(_) => return,
            }
        }
        let jvals: Vec<JValue> = jstrings
            .iter()
            .map(|js| JValue::Object(js.as_ref()))
            .collect();
        let _ = env.call_static_method(cls, method, sig, &jvals);
    }
}

#[cfg(target_os = "android")]
impl PlatformBridge for JniBridge {
    fn on_state_changed(&self, snapshot_json: String) {
        self.call_void_str("onStateChanged", "(Ljava/lang/String;)V", &[&snapshot_json]);
    }

    fn on_clipboard_received(&self, text: Option<String>, image_b64: Option<String>) {
        self.call_void_str(
            "onClipboardReceived",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[text.as_deref().unwrap_or(""), image_b64.as_deref().unwrap_or("")],
        );
    }

    fn on_file_received(&self, file_name: String, temp_path: String, is_gallery: bool) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let cls: &JClass = self.callback_cls.as_obj().into();
        let (Ok(jname), Ok(jpath)) = (env.new_string(&file_name), env.new_string(&temp_path)) else {
            return;
        };
        let _ = env.call_static_method(
            cls,
            "onFileReceived",
            "(Ljava/lang/String;Ljava/lang/String;Z)V",
            &[
                JValue::Object(jname.as_ref()),
                JValue::Object(jpath.as_ref()),
                JValue::Bool(if is_gallery { 1 } else { 0 }),
            ],
        );
    }

    fn on_android_action(&self, payload: serde_json::Value) {
        let json = payload.to_string();
        self.call_void_str("onAndroidAction", "(Ljava/lang/String;)V", &[&json]);
    }

    fn on_pc_request(&self, msg_type: &str, payload: serde_json::Value) {
        let json = payload.to_string();
        self.call_void_str(
            "onPcRequest",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[msg_type, &json],
        );
    }

    fn on_desktop_status(&self, id: &str, status: &str, message: &str) {
        self.call_void_str(
            "onDesktopStatus",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[id, status, message],
        );
    }

    fn on_desktop_displays(&self, json: &str) {
        self.call_void_str("onDesktopDisplays", "(Ljava/lang/String;)V", &[json]);
    }

    fn on_desktop_frame(&self, id: &str, sequence: i64, jpeg: Option<&[u8]>, display: i32) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let cls: &JClass = self.callback_cls.as_obj().into();
        let _: jni::errors::Result<()> = env.with_local_frame(4, |env| {
            let id = env.new_string(id)?;
            let bytes = match jpeg {
                Some(jpeg) => JObject::from(env.byte_array_from_slice(jpeg)?),
                None => JObject::null(),
            };
            env.call_static_method(
                cls,
                "onDesktopFrame",
                "(Ljava/lang/String;J[BI)V",
                &[
                    JValue::Object(id.as_ref()),
                    JValue::Long(sequence),
                    JValue::Object(&bytes),
                    JValue::Int(display),
                ],
            )?;
            Ok(())
        });
    }
}

#[cfg(target_os = "android")]
fn get_str(env: &mut JNIEnv, s: JString) -> String {
    env.get_string(&s)
        .map(|js| js.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeInit(
    mut env: JNIEnv,
    class: JClass,
    files_dir: JString,
    device_name: JString,
) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("DeviceLinkRust"),
    );
    if ENGINE.get().is_some() {
        if let Some(eng) = ENGINE.get() {
            eng.emit_state();
        }
        return;
    }
    let dir = get_str(&mut env, files_dir);
    let name = get_str(&mut env, device_name);
    let Ok(vm) = env.get_java_vm() else { return };
    let Ok(cls_ref) = env.new_global_ref(JObject::from(class)) else { return };
    let bridge = Arc::new(JniBridge {
        vm,
        callback_cls: cls_ref,
    });
    if let Ok(engine) = AndroidEngine::new(dir, name, bridge) {
        let _ = ENGINE.set(engine);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeGetSnapshot(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let json = ENGINE
        .get()
        .map(|e| e.snapshot_json())
        .unwrap_or_else(|| "{}".to_string());
    env.new_string(json)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeConnect(
    mut env: JNIEnv,
    _class: JClass,
    host: JString,
    port: jint,
    fingerprint: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let h = get_str(&mut env, host);
        let fp = get_str(&mut env, fingerprint);
        eng.connect(h, port.max(0) as u16, fp);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeDisconnect(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(eng) = ENGINE.get() {
        eng.disconnect();
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeRefreshDiscovery(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(eng) = ENGINE.get() {
        eng.refresh_cloud_reachability();
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeRememberPairing(
    mut env: JNIEnv,
    _class: JClass,
    qr_json: JString,
) -> jstring {
    let qr = get_str(&mut env, qr_json);
    let out = match ENGINE.get() {
        Some(eng) => match eng.remember_pairing(&qr) {
            Ok(pc) => serde_json::json!({"ok": true, "pc": pc}).to_string(),
            Err(err) => serde_json::json!({"ok": false, "error": err}).to_string(),
        },
        None => serde_json::json!({"ok": false, "error": "Engine not initialized"}).to_string(),
    };
    env.new_string(out)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeSendMessage(
    mut env: JNIEnv,
    _class: JClass,
    msg_type: JString,
    payload_json: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let mt = get_str(&mut env, msg_type);
        let pj = get_str(&mut env, payload_json);
        let val = serde_json::from_str(&pj).unwrap_or_else(|_| serde_json::json!({}));
        eng.send_message(&mt, val);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeSendFile(
    mut env: JNIEnv,
    _class: JClass,
    file_path: JString,
    file_name: JString,
    is_gallery: jboolean,
) {
    if let Some(eng) = ENGINE.get() {
        let path = get_str(&mut env, file_path);
        let name = get_str(&mut env, file_name);
        eng.send_file(path, name, is_gallery == JNI_TRUE);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeSendNlp(
    mut env: JNIEnv,
    _class: JClass,
    prompt: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let p = get_str(&mut env, prompt);
        eng.send_nlp_command(&p);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeClearNlpResult(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(eng) = ENGINE.get() {
        eng.clear_nlp_result();
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeRespondConsent(
    mut env: JNIEnv,
    _class: JClass,
    consent_id: JString,
    approved: jboolean,
) {
    if let Some(eng) = ENGINE.get() {
        let id = get_str(&mut env, consent_id);
        eng.respond_consent(&id, approved == JNI_TRUE);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeLaunchApp(
    mut env: JNIEnv,
    _class: JClass,
    app_id: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let id = get_str(&mut env, app_id);
        eng.launch_pc_app(&id);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativePowerCommand(
    mut env: JNIEnv,
    _class: JClass,
    action: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let act = get_str(&mut env, action);
        eng.send_power_command(&act);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeSubscribeLogs(
    _env: JNIEnv,
    _class: JClass,
    enable: jboolean,
) {
    if let Some(eng) = ENGINE.get() {
        eng.set_logs_subscribed(enable == JNI_TRUE);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativePushClipboard(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let t = get_str(&mut env, text);
        eng.push_clipboard_text(&t);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeUpdateSettings(
    mut env: JNIEnv,
    _class: JClass,
    settings_json: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let sj = get_str(&mut env, settings_json);
        eng.update_settings_json(&sj);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeDeletePeer(
    mut env: JNIEnv,
    _class: JClass,
    fingerprint: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let fp = get_str(&mut env, fingerprint);
        eng.delete_trusted_pc(&fp);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeUpdateDesktopDeck(
    mut env: JNIEnv,
    _class: JClass,
    apps_json: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let aj = get_str(&mut env, apps_json);
        eng.update_desktop_deck_json(&aj);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeOnNsdFound(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    host: JString,
    port: jint,
    fingerprint: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let n = get_str(&mut env, name);
        let h = get_str(&mut env, host);
        let fp = get_str(&mut env, fingerprint);
        eng.on_mdns_discovered(n, h, port.max(0) as u16, fp);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_nexuslink_app_rust_RustBridge_nativeOnNsdLost(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
) {
    if let Some(eng) = ENGINE.get() {
        let n = get_str(&mut env, name);
        eng.on_mdns_lost(&n);
    }
}
