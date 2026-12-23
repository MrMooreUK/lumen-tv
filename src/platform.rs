//! Google TV / Android TV services: app folders, opening the video player app, leaving the app.
//! The preview window used by the build checks (`--screenshot`) falls back to ordinary folders
//! and cannot play video.

use std::path::PathBuf;
use std::sync::OnceLock;

static DIRS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
/// The on-screen Activity. The Android context handed to Rust is the Application, which cannot
/// open other screens without FLAG_ACTIVITY_NEW_TASK and has no `moveTaskToBack`; calling those
/// on it threw ("Java exception was thrown").
#[cfg(target_os = "android")]
static SCREEN: OnceLock<usize> = OnceLock::new();

/// The Activity if known, else the app context. `true` when it is the Activity.
#[cfg(target_os = "android")]
fn screen() -> (jni::objects::JObject<'static>, bool) {
    match SCREEN.get() {
        Some(p) if *p != 0 => (
            unsafe { jni::objects::JObject::from_raw(*p as jni::sys::jobject) },
            true,
        ),
        _ => (
            unsafe {
                jni::objects::JObject::from_raw(ndk_context::android_context().context().cast())
            },
            false,
        ),
    }
}

/// Intent.FLAG_ACTIVITY_NEW_TASK, needed when only the app context is available.
#[cfg(target_os = "android")]
const FLAG_ACTIVITY_NEW_TASK: i32 = 0x1000_0000;

/// Remember the app's private folder and its shared (external) app folder.
#[cfg(target_os = "android")]
pub fn init_android(app: &winit::platform::android::activity::AndroidApp) {
    let screen = app.activity_as_ptr() as usize;
    let _ = SCREEN.set(screen);
    crate::video::set_activity(screen);
    let internal = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
    let external = app.external_data_path().unwrap_or_else(|| internal.clone());
    let _ = DIRS.set((internal, external));
}

fn app_dirs() -> Option<&'static (PathBuf, PathBuf)> {
    DIRS.get()
}

fn preview_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Lumen TV")
}

/// Saved state (playlists, settings, favourites…).
pub fn data_dir() -> PathBuf {
    match app_dirs() {
        Some((i, _)) => i.clone(),
        None => preview_dir(),
    }
}

/// Downloaded artwork.
pub fn cache_dir() -> Option<PathBuf> {
    Some(match app_dirs() {
        Some((i, _)) => i.join("art-cache"),
        None => preview_dir().join("art-cache"),
    })
}

/// Default recordings folder.
pub fn recordings_dir() -> PathBuf {
    match app_dirs() {
        Some((_, e)) => e.join("Recordings"),
        None => preview_dir().join("Recordings"),
    }
}

/// Where "Backup data" writes and "Restore" reads.
pub fn backup_file() -> PathBuf {
    match app_dirs() {
        Some((_, e)) => e.join("Lumen TV backup.json"),
        None => preview_dir().join("Lumen TV backup.json"),
    }
}

/// Hand a stream to the TV's video player app (same as the original's "Use external player"):
/// an ACTION_VIEW intent with the stream address and its type. `packages` are tried in order
/// (opening a player directly skips Android's "Open with" chooser); if none is installed, or the
/// list is empty and `any` is set, the TV picks or asks.
#[cfg(target_os = "android")]
pub fn open_video(
    url: &str,
    title: &str,
    ua: Option<&str>,
    mime: &str,
    packages: &[&str],
    any: bool,
) -> Result<String, String> {
    use jni::objects::{JObject, JValue};
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let (activity, is_screen) = screen();
    let mut try_open = |pkg: Option<&str>, mime: &str| -> bool {
        let r = (|| -> jni::errors::Result<()> {
            let jurl = env.new_string(url)?;
            let uri = env
                .call_static_method(
                    "android/net/Uri",
                    "parse",
                    "(Ljava/lang/String;)Landroid/net/Uri;",
                    &[JValue::Object(&jurl)],
                )?
                .l()?;
            let action = env.new_string("android.intent.action.VIEW")?;
            let intent = env.new_object(
                "android/content/Intent",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&action)],
            )?;
            let jmime = env.new_string(mime)?;
            env.call_method(
                &intent,
                "setDataAndType",
                "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&uri), JValue::Object(&jmime)],
            )?;
            if let Some(p) = pkg {
                let jp = env.new_string(p)?;
                env.call_method(
                    &intent,
                    "setPackage",
                    "(Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&jp)],
                )?;
            }
            let k = env.new_string("title")?;
            let v = env.new_string(title)?;
            env.call_method(
                &intent,
                "putExtra",
                "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&k), JValue::Object(&v)],
            )?;
            if let Some(ua) = ua {
                // MX Player / Just Player read request headers as a flat String[] {name, value}.
                let arr = env.new_object_array(2, "java/lang/String", JObject::null())?;
                let n = env.new_string("User-Agent")?;
                let u = env.new_string(ua)?;
                env.set_object_array_element(&arr, 0, n)?;
                env.set_object_array_element(&arr, 1, u)?;
                let k = env.new_string("headers")?;
                env.call_method(
                    &intent,
                    "putExtra",
                    "(Ljava/lang/String;[Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&k), JValue::Object(&arr)],
                )?;
            }
            if !is_screen {
                env.call_method(
                    &intent,
                    "addFlags",
                    "(I)Landroid/content/Intent;",
                    &[JValue::Int(FLAG_ACTIVITY_NEW_TASK)],
                )?;
            }
            env.call_method(
                &activity,
                "startActivity",
                "(Landroid/content/Intent;)V",
                &[JValue::Object(&intent)],
            )?;
            Ok(())
        })();
        let failed = env.exception_check().unwrap_or(false);
        if failed {
            let _ = env.exception_clear();
        }
        r.is_ok() && !failed
    };
    for p in packages {
        if try_open(Some(p), mime) {
            return Ok(player_name(p).to_string());
        }
    }
    // `any`: no particular app was chosen, so let the TV pick or ask.
    if any && (try_open(None, mime) || try_open(None, "video/*")) {
        return Ok("the TV's player".to_string());
    }
    Err("That player app is not installed on this TV.".into())
}

#[cfg(target_os = "android")]
fn player_name(pkg: &str) -> &'static str {
    match pkg {
        "com.brouken.player" => "Just Player",
        "org.videolan.vlc" => "VLC",
        p if p.starts_with("com.mxtech") => "MX Player",
        _ => "the TV's player",
    }
}

#[cfg(not(target_os = "android"))]
pub fn open_video(
    _url: &str,
    _title: &str,
    _ua: Option<&str>,
    _mime: &str,
    _packages: &[&str],
    _any: bool,
) -> Result<String, String> {
    Err("Video plays on the TV.".into())
}

/// True on the TV, where an update can be installed. The preview window can only check.
pub fn installs_here() -> bool {
    cfg!(target_os = "android")
}

/// Open the system screen if this app is not yet allowed to install updates.
pub fn ensure_install_allowed() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return with_activity(|env, activity| {
            let sdk = sdk_int(env)?;
            if sdk < 26 {
                return Ok(());
            }
            let pm = env
                .call_method(
                    activity,
                    "getPackageManager",
                    "()Landroid/content/pm/PackageManager;",
                    &[],
                )
                .map_err(|e| e.to_string())?
                .l()
                .map_err(|e| e.to_string())?;
            let allowed = env
                .call_method(&pm, "canRequestPackageInstalls", "()Z", &[])
                .map_err(|e| e.to_string())?
                .z()
                .map_err(|e| e.to_string())?;
            clear_exception(env);
            if allowed {
                return Ok(());
            }
            let pkg = package_name(env, activity)?;
            let action = env
                .new_string("android.settings.MANAGE_UNKNOWN_APP_SOURCES")
                .map_err(|e| e.to_string())?;
            let intent = env
                .new_object(
                    "android/content/Intent",
                    "(Ljava/lang/String;)V",
                    &[jni::objects::JValue::Object(&action)],
                )
                .map_err(|e| e.to_string())?;
            let spec = env
                .new_string(format!("package:{pkg}"))
                .map_err(|e| e.to_string())?;
            let uri = env
                .call_static_method(
                    "android/net/Uri",
                    "parse",
                    "(Ljava/lang/String;)Landroid/net/Uri;",
                    &[jni::objects::JValue::Object(&spec)],
                )
                .map_err(|e| e.to_string())?
                .l()
                .map_err(|e| e.to_string())?;
            env.call_method(
                &intent,
                "setData",
                "(Landroid/net/Uri;)Landroid/content/Intent;",
                &[jni::objects::JValue::Object(&uri)],
            )
            .map_err(|e| e.to_string())?;
            // The context Rust is given is the Application. startActivity on it throws
            // AndroidRuntimeException unless the intent is a new task. The Activity path
            // accepts the same flag, and it keeps Settings off this app's own task.
            env.call_method(
                &intent,
                "addFlags",
                "(I)Landroid/content/Intent;",
                &[jni::objects::JValue::Int(FLAG_ACTIVITY_NEW_TASK)],
            )
            .map_err(|e| e.to_string())?;
            let opened = env
                .call_method(
                    activity,
                    "startActivity",
                    "(Landroid/content/Intent;)V",
                    &[jni::objects::JValue::Object(&intent)],
                )
                .is_ok();
            if !opened || exception_pending(env) {
                return Err(
                    "Allow Lumen TV to install unknown apps in the TV's settings, then try again."
                        .into(),
                );
            }
            Err(
                "Allow Lumen TV to install unknown apps, then press Download and install again."
                    .into(),
            )
        });
    }
    #[cfg(not(target_os = "android"))]
    Ok(())
}

/// Hand a downloaded APK to Android's installer. The TV then asks the user to confirm.
/// First Android reads the APK's package, versionCode and signer and `updater::verify_apk`
/// checks them against this app and `advertised_code`; any mismatch deletes the file.
pub fn install_apk(path: &std::path::Path, advertised_code: u32) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let _ = std::fs::remove_file(data_dir().join("install-status.txt"));
        let _ = std::fs::remove_file(data_dir().join("install-status.txt.tmp"));
        let checked = with_activity(|env, activity| {
            let info = archive_info(env, activity, path)?;
            crate::updater::verify_apk(&info, crate::updater::version_code(), advertised_code)
        });
        if let Err(e) = checked {
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
        let len = std::fs::metadata(path)
            .map_err(|e| format!("Could not read the update: {e}"))?
            .len() as i64;
        let file =
            std::fs::File::open(path).map_err(|e| format!("Could not read the update: {e}"))?;
        return with_activity(|env, activity| install_session(env, activity, file, len));
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (path, advertised_code);
        Err("Installing happens on the TV.".into())
    }
}

/// Package, versionCode and signing certificates of an APK file, from
/// PackageManager.getPackageArchiveInfo. API 28+ reads SigningInfo.getApkContentsSigners
/// (GET_SIGNING_CERTIFICATES); older TVs read PackageInfo.signatures (GET_SIGNATURES).
#[cfg(target_os = "android")]
fn archive_info(
    env: &mut jni::JNIEnv,
    activity: &jni::objects::JObject,
    path: &std::path::Path,
) -> Result<crate::updater::ApkInfo, String> {
    use jni::objects::{JByteArray, JObject, JObjectArray, JString, JValue};
    const GET_SIGNATURES: i32 = 0x0000_0040;
    const GET_SIGNING_CERTIFICATES: i32 = 0x0800_0000;
    let refused = || "The update is not a valid Lumen TV app.".to_string();
    let sdk = sdk_int(env)?;
    let pm = env
        .call_method(
            activity,
            "getPackageManager",
            "()Landroid/content/pm/PackageManager;",
            &[],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let jpath = env
        .new_string(path.to_str().ok_or_else(refused)?)
        .map_err(|e| e.to_string())?;
    let flags = if sdk >= 28 {
        GET_SIGNING_CERTIFICATES
    } else {
        GET_SIGNATURES
    };
    let info = env
        .call_method(
            &pm,
            "getPackageArchiveInfo",
            "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;",
            &[JValue::Object(&jpath), JValue::Int(flags)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    if exception_pending(env) || info.is_null() {
        return Err(refused());
    }
    let package = env
        .get_field(&info, "packageName", "Ljava/lang/String;")
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    if package.is_null() {
        return Err(refused());
    }
    let package: String = env
        .get_string(&JString::from(package))
        .map_err(|e| e.to_string())?
        .into();
    let version_code = if sdk >= 28 {
        env.call_method(&info, "getLongVersionCode", "()J", &[])
            .map_err(|e| e.to_string())?
            .j()
            .map_err(|e| e.to_string())?
    } else {
        i64::from(
            env.get_field(&info, "versionCode", "I")
                .map_err(|e| e.to_string())?
                .i()
                .map_err(|e| e.to_string())?,
        )
    };
    let sigs: JObject = if sdk >= 28 {
        let signing = env
            .get_field(&info, "signingInfo", "Landroid/content/pm/SigningInfo;")
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        if signing.is_null() {
            return Err(refused());
        }
        env.call_method(
            &signing,
            "getApkContentsSigners",
            "()[Landroid/content/pm/Signature;",
            &[],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?
    } else {
        env.get_field(&info, "signatures", "[Landroid/content/pm/Signature;")
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?
    };
    if exception_pending(env) || sigs.is_null() {
        return Err(refused());
    }
    let sigs = JObjectArray::from(sigs);
    let n = env.get_array_length(&sigs).map_err(|e| e.to_string())?;
    let mut signers = Vec::new();
    // verify_apk wants exactly one signer; reading a handful is enough to tell.
    for i in 0..n.min(4) {
        let sig = env
            .get_object_array_element(&sigs, i)
            .map_err(|e| e.to_string())?;
        if sig.is_null() {
            return Err(refused());
        }
        let der = env
            .call_method(&sig, "toByteArray", "()[B", &[])
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        signers.push(
            env.convert_byte_array(JByteArray::from(der))
                .map_err(|e| e.to_string())?,
        );
    }
    if n > 4 {
        signers.push(Vec::new());
    }
    Ok(crate::updater::ApkInfo {
        package,
        version_code,
        signers,
    })
}

/// `Some` once the installer reports a final result. `None` while it is still waiting.
pub fn poll_install() -> Option<Result<(), String>> {
    #[cfg(target_os = "android")]
    {
        let path = data_dir().join("install-status.txt");
        let text = std::fs::read_to_string(&path).ok()?;
        let mut lines = text.lines();
        let code = lines.next().unwrap_or("");
        if code == "pending" || code.is_empty() {
            return None;
        }
        let _ = std::fs::remove_file(&path);
        if code == "0" {
            return Some(Ok(()));
        }
        let detail = lines.next().unwrap_or("").trim();
        let msg = if !detail.is_empty() {
            detail.to_string()
        } else {
            match code {
                "3" => "Install cancelled.".into(),
                "2" => {
                    "The TV blocked the install. Allow installs from this app and try again.".into()
                }
                "5" => "This file is not signed with the same key as the installed app.".into(),
                "6" => "The TV does not have enough space.".into(),
                _ => format!("Install failed ({code})."),
            }
        };
        Some(Err(msg))
    }
    #[cfg(not(target_os = "android"))]
    None
}

#[cfg(target_os = "android")]
fn clear_exception(env: &mut jni::JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

#[cfg(target_os = "android")]
fn exception_pending(env: &mut jni::JNIEnv) -> bool {
    let pending = env.exception_check().unwrap_or(false);
    if pending {
        let _ = env.exception_clear();
    }
    pending
}

#[cfg(target_os = "android")]
fn with_activity<T>(
    f: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) -> Result<T, String>,
) -> Result<T, String> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let (activity, _) = screen();
    let result = f(&mut env, &activity);
    // Say what Android refused instead of a bare "Java exception was thrown".
    let thrown = java_exception_text(&mut env);
    match (result, thrown) {
        (Err(_), Some(text)) => {
            log::error!("android: {}", crate::redact::redact_urls(&text));
            Err(crate::redact::refused_step(&text))
        }
        (r, _) => r,
    }
}

/// Clears a pending Java exception and returns its text (class and message).
#[cfg(target_os = "android")]
fn java_exception_text(env: &mut jni::JNIEnv) -> Option<String> {
    if !env.exception_check().unwrap_or(false) {
        return None;
    }
    let ex = env.exception_occurred().ok();
    let _ = env.exception_clear();
    let ex = ex?;
    let text = env
        .call_method(&ex, "toString", "()Ljava/lang/String;", &[])
        .and_then(|v| v.l())
        .ok()
        .and_then(|s| {
            env.get_string(&jni::objects::JString::from(s))
                .ok()
                .map(|s| s.to_string_lossy().into_owned())
        });
    let _ = env.exception_clear();
    Some(text.unwrap_or_else(|| "unknown Android error".into()))
}

#[cfg(target_os = "android")]
fn sdk_int(env: &mut jni::JNIEnv) -> Result<i32, String> {
    env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")
        .and_then(|v| v.i())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
fn package_name(env: &mut jni::JNIEnv, activity: &jni::objects::JObject) -> Result<String, String> {
    use jni::objects::JString;
    let name = env
        .call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let name = JString::from(name);
    let s = env.get_string(&name).map_err(|e| e.to_string())?;
    Ok(s.to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
fn install_session(
    env: &mut jni::JNIEnv,
    activity: &jni::objects::JObject,
    mut file: std::fs::File,
    len: i64,
) -> Result<(), String> {
    use jni::objects::JValue;
    use std::io::Read;
    let sdk = sdk_int(env)?;
    let pkg = package_name(env, activity)?;
    let params = env
        .new_object(
            "android/content/pm/PackageInstaller$SessionParams",
            "(I)V",
            &[JValue::Int(1)],
        )
        .map_err(|e| e.to_string())?;
    // The session only accepts an APK for this app (API 21+); anything else fails the commit.
    let pkg_j = env.new_string(&pkg).map_err(|e| e.to_string())?;
    env.call_method(
        &params,
        "setAppPackageName",
        "(Ljava/lang/String;)V",
        &[JValue::Object(&pkg_j)],
    )
    .map_err(|e| e.to_string())?;
    if sdk >= 26 {
        env.call_method(&params, "setSize", "(J)V", &[JValue::Long(len)])
            .map_err(|e| e.to_string())?;
    }
    if sdk >= 31 {
        // Always show the system confirmation. USER_ACTION_REQUIRED = 1.
        env.call_method(&params, "setRequireUserAction", "(I)V", &[JValue::Int(1)])
            .map_err(|e| e.to_string())?;
    }
    let pm = env
        .call_method(
            activity,
            "getPackageManager",
            "()Landroid/content/pm/PackageManager;",
            &[],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let installer = env
        .call_method(
            &pm,
            "getPackageInstaller",
            "()Landroid/content/pm/PackageInstaller;",
            &[],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let session_id = env
        .call_method(
            &installer,
            "createSession",
            "(Landroid/content/pm/PackageInstaller$SessionParams;)I",
            &[JValue::Object(&params)],
        )
        .map_err(|e| e.to_string())?
        .i()
        .map_err(|e| e.to_string())?;
    if exception_pending(env) {
        return Err("The TV refused to start the install.".into());
    }
    let session = env
        .call_method(
            &installer,
            "openSession",
            "(I)Landroid/content/pm/PackageInstaller$Session;",
            &[JValue::Int(session_id)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let name = env.new_string("base.apk").map_err(|e| e.to_string())?;
    let out = env
        .call_method(
            &session,
            "openWrite",
            "(Ljava/lang/String;JJ)Ljava/io/OutputStream;",
            &[JValue::Object(&name), JValue::Long(0), JValue::Long(len)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Could not read the update: {e}"))?;
        if n == 0 {
            break;
        }
        let bytes = env
            .byte_array_from_slice(&buf[..n])
            .map_err(|e| e.to_string())?;
        env.call_method(&out, "write", "([B)V", &[JValue::Object(&bytes)])
            .map_err(|e| e.to_string())?;
        env.delete_local_ref(bytes).map_err(|e| e.to_string())?;
        if exception_pending(env) {
            let _ = env.call_method(&session, "abandon", "()V", &[]);
            return Err("Could not send the update to the installer.".into());
        }
    }
    env.call_method(&out, "flush", "()V", &[])
        .map_err(|e| e.to_string())?;
    env.call_method(
        &session,
        "fsync",
        "(Ljava/io/OutputStream;)V",
        &[JValue::Object(&out)],
    )
    .map_err(|e| e.to_string())?;
    env.call_method(&out, "close", "()V", &[])
        .map_err(|e| e.to_string())?;

    let action = env
        .new_string("tv.lumen.player.INSTALL_RESULT")
        .map_err(|e| e.to_string())?;
    let callback = env
        .new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&action)],
        )
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("tv.lumen.player.InstallResult")
        .map_err(|e| e.to_string())?;
    let pkg_j = env.new_string(&pkg).map_err(|e| e.to_string())?;
    env.call_method(
        &callback,
        "setClassName",
        "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
        &[JValue::Object(&pkg_j), JValue::Object(&class_name)],
    )
    .map_err(|e| e.to_string())?;
    // FLAG_UPDATE_CURRENT | FLAG_MUTABLE so the system can fill in the result.
    let flags = if sdk >= 31 {
        0x0800_0000 | 0x0200_0000
    } else {
        0x0800_0000
    };
    let pending = env
        .call_static_method(
            "android/app/PendingIntent",
            "getBroadcast",
            "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
            &[
                JValue::Object(activity),
                JValue::Int(session_id),
                JValue::Object(&callback),
                JValue::Int(flags),
            ],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let sender = env
        .call_method(
            &pending,
            "getIntentSender",
            "()Landroid/content/IntentSender;",
            &[],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    env.call_method(
        &session,
        "commit",
        "(Landroid/content/IntentSender;)V",
        &[JValue::Object(&sender)],
    )
    .map_err(|e| e.to_string())?;
    if exception_pending(env) {
        let _ = env.call_method(&session, "abandon", "()V", &[]);
        return Err("The TV refused the update.".into());
    }
    env.call_method(&session, "close", "()V", &[]).ok();
    Ok(())
}

/// Runs `f` on the app's own class (`MainActivity`) with the on-screen Activity. None when the
/// Activity is not known yet or Java threw.
#[cfg(target_os = "android")]
fn main_activity<T>(
    f: impl FnOnce(
        &mut jni::JNIEnv,
        &jni::objects::JObject,
        &jni::objects::JClass,
    ) -> jni::errors::Result<T>,
) -> Option<T> {
    let (activity, is_screen) = screen();
    if !is_screen {
        return None;
    }
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let r = env.with_local_frame(16, |env| {
        // The Activity's own class, so no class-loader lookup is needed from this thread.
        let cls = env.get_object_class(&activity)?;
        f(env, &activity, &cls)
    });
    if exception_pending(&mut env) {
        return None;
    }
    r.ok()
}

/// Does this TV have a speech screen for voice search? Asked once, then remembered.
pub fn voice_available() -> bool {
    #[cfg(target_os = "android")]
    {
        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        if let Some(a) = AVAILABLE.get() {
            return *a;
        }
        // Not known until the Activity is: ask again next time rather than remember a false no.
        let Some(a) = main_activity(|env, activity, cls| {
            env.call_static_method(
                cls,
                "voiceSearchAvailable",
                "(Landroid/app/Activity;)Z",
                &[jni::objects::JValue::Object(activity)],
            )?
            .z()
        }) else {
            return false;
        };
        *AVAILABLE.get_or_init(|| a)
    }
    #[cfg(not(target_os = "android"))]
    false
}

/// Open the TV's speech screen. False if it could not be opened (or one is already open).
pub fn start_voice() -> bool {
    #[cfg(target_os = "android")]
    {
        main_activity(|env, activity, cls| {
            env.call_static_method(
                cls,
                "startVoiceSearch",
                "(Landroid/app/Activity;)Z",
                &[jni::objects::JValue::Object(activity)],
            )?
            .z()
        })
        .unwrap_or(false)
    }
    #[cfg(not(target_os = "android"))]
    false
}

/// The speech screen's answer, once. None while it is still open. Some("") means cancelled or
/// nothing heard. Clean it with `search::sanitise_voice_query` before use.
pub fn poll_voice_result() -> Option<String> {
    #[cfg(target_os = "android")]
    {
        main_activity(|env, _, cls| {
            let s = env
                .call_static_method(cls, "takeVoiceResult", "()Ljava/lang/String;", &[])?
                .l()?;
            if s.is_null() {
                return Ok(None);
            }
            let text = env
                .get_string(&jni::objects::JString::from(s))?
                .to_string_lossy()
                .into_owned();
            Ok(Some(text))
        })
        .flatten()
    }
    #[cfg(not(target_os = "android"))]
    None
}

/// Leave the app the way the Home button does (it keeps running, so it comes back instantly).
pub fn leave_app() {
    #[cfg(target_os = "android")]
    {
        use jni::objects::JValue;
        let ctx = ndk_context::android_context();
        if let Ok(vm) = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) } {
            if let Ok(mut env) = vm.attach_current_thread() {
                let (activity, _) = screen();
                let _ = env.call_method(&activity, "moveTaskToBack", "(Z)Z", &[JValue::Bool(1)]);
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_clear();
                }
            }
        }
    }
}
