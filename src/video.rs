//! The built-in player. On the TV, the Media3 ExoPlayer engine decodes the stream with the TV's
//! hardware video decoder straight into a GL texture (android/java/.../VideoPlayer.java); this
//! file draws that texture full screen inside egui with a tiny shader, so frames are never
//! copied. Everything here is called on the app's one UI / GL thread.
//!
//! The preview window used by the build checks has no media engine: `open` reports
//! "Video plays on the TV".

use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Error,
    /// The app went to the background (Home button) and playback was stopped.
    Background,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Status {
    pub state: State,
    /// Engine error code and HTTP status (see `error_text`).
    pub what: i32,
    pub extra: i32,
    pub width: i32,
    pub height: i32,
    pub buffering: bool,
    pub pos_ms: i64,
    /// 0 or negative for live streams.
    pub dur_ms: i64,
    /// Reconnect attempt of a live stream that dropped (0 when it is not reconnecting).
    pub retries: i32,
    /// The GL renderer has acquired a picture from the current stream.
    pub has_frame: bool,
}

impl Status {
    /// Opening the decoder and draining its output both require the GL callback.
    pub fn needs_surface(self) -> bool {
        matches!(
            self.state,
            State::Loading | State::Playing | State::Paused | State::Ended | State::Background
        )
    }

    /// Friendly text for an engine error.
    pub fn error_text(&self) -> String {
        // `what` is the engine's error code (Media3 PlaybackException: 1xxx general, 2xxx network,
        // 3xxx stream format, 4xxx video decoder, 5xxx sound), `extra` the HTTP status if any.
        let why = match (self.what, self.extra) {
            (_, 401 | 403) => {
                "The provider refused this stream. Your login may have expired, or too many devices are watching at once."
            }
            (_, 404 | 410) => "This channel is no longer on the provider's server.",
            (_, 500..=599) => "The provider's server is busy or down. Try again in a moment.",
            (2001 | 2006, _) => {
                "The stream could not be reached. Check the TV's internet connection, or the channel may be offline."
            }
            (2002 | 1003, _) => "The stream took too long to answer.",
            (2004 | 2005 | 2008, _) => "The provider did not send this stream.",
            (3001..=3004, _) => "This stream's format could not be read.",
            (4001..=4005, _) => "The TV's video chip cannot decode this channel's picture format.",
            (5001 | 5002, _) => "The TV could not play this channel's sound.",
            (-2, _) => "The TV could not start the video renderer. Press OK to try again.",
            _ => "The channel did not start. It may be offline.",
        };
        if self.extra > 0 {
            format!("{why} (code {}, HTTP {})", self.what, self.extra)
        } else {
            format!("{why} (code {})", self.what)
        }
    }
}

/// Whether this failure has not been logged yet. `logged` remembers the last message so a
/// new failure (after a retry) is logged once, not on every status poll.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn should_log_failure(logged: &mut Option<String>, error: &str) -> bool {
    if logged.as_deref() == Some(error) {
        false
    } else {
        *logged = Some(error.to_string());
        true
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::{State, Status};
    use eframe::egui;
    use eframe::glow::{self, HasContext};
    use jni::objects::{GlobalRef, JClass, JFloatArray, JIntArray, JObject, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::sync::{Arc, Mutex, OnceLock};

    const TEXTURE_EXTERNAL_OES: u32 = 0x8D65;

    const SLOTS: usize = 4;

    struct Slot {
        player: Option<GlobalRef>,
        /// Stream to open once the GL texture exists (url, user agent, start position ms).
        pending: Option<(String, Option<String>, i64)>,
        /// Last stream opened, to start again after the app comes back from the background.
        last: Option<(String, Option<String>, i64)>,
        failed: Option<String>,
        /// Last failure already written to the log, so status polls do not repeat it.
        logged_fail: Option<String>,
        /// 0 = mute, 1 = full. Kept until the player object exists.
        volume: f32,
        /// This pane's sound sync in milliseconds. Kept until the player object exists.
        offset_ms: i32,
    }

    impl Default for Slot {
        fn default() -> Self {
            Slot {
                player: None,
                pending: None,
                last: None,
                failed: None,
                logged_fail: None,
                volume: 1.0,
                offset_ms: 0,
            }
        }
    }

    struct Gl {
        program: glow::Program,
        vao: glow::VertexArray,
        tex: [glow::Texture; SLOTS],
        u_tex: Option<glow::UniformLocation>,
        u_s: Option<glow::UniformLocation>,
    }

    #[derive(Default)]
    struct Shared {
        slots: [Slot; SLOTS],
        gl: Option<Gl>,
        /// Identity of the GL context the textures belong to.
        gl_key: usize,
    }

    fn shared() -> &'static Mutex<Shared> {
        static S: OnceLock<Mutex<Shared>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(Shared::default()))
    }

    /// The app's on-screen Activity (needed to keep the screen awake while watching). The
    /// android context handed to Rust is the Application, which has no window.
    static ACTIVITY: OnceLock<usize> = OnceLock::new();

    pub fn set_activity(ptr: usize) {
        let _ = ACTIVITY.set(ptr);
    }

    fn vm() -> Option<&'static JavaVM> {
        static VM: OnceLock<Option<JavaVM>> = OnceLock::new();
        VM.get_or_init(|| {
            unsafe { JavaVM::from_raw(ndk_context::android_context().vm().cast()) }.ok()
        })
        .as_ref()
    }

    fn with_env<T>(f: impl FnOnce(&mut JNIEnv) -> jni::errors::Result<T>) -> Option<T> {
        let mut env = vm()?.attach_current_thread_permanently().ok()?;
        // A local frame frees every Java reference made inside, every frame.
        let r = env.with_local_frame(32, |env| f(env));
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        r.ok()
    }

    fn call_void(player: &GlobalRef, name: &str) {
        with_env(|env| env.call_method(player, name, "()V", &[]).map(|_| ()));
    }

    fn slot_mut(s: &mut Shared, slot: usize) -> &mut Slot {
        &mut s.slots[slot.min(SLOTS - 1)]
    }

    pub fn open(url: &str, ua: Option<&str>, start_ms: i64) {
        open_slot(0, url, ua, start_ms);
    }

    pub fn open_slot(slot: usize, url: &str, ua: Option<&str>, start_ms: i64) {
        let mut s = shared().lock().unwrap();
        let req = (url.to_string(), ua.map(str::to_string), start_ms.max(0));
        let slot = slot_mut(&mut s, slot);
        slot.last = Some(req.clone());
        slot.pending = Some(req);
        slot.failed = None;
        slot.logged_fail = None;
    }

    pub fn stop() {
        let mut s = shared().lock().unwrap();
        for slot in &mut s.slots {
            slot.pending = None;
            slot.last = None;
            if let Some(p) = &slot.player {
                call_void(p, "stop");
            }
        }
    }

    pub fn stop_slot(slot: usize) {
        let mut s = shared().lock().unwrap();
        let slot = slot_mut(&mut s, slot);
        slot.pending = None;
        slot.last = None;
        if let Some(p) = &slot.player {
            call_void(p, "stop");
        }
    }

    pub fn restart() {
        let mut s = shared().lock().unwrap();
        for slot in &mut s.slots {
            slot.pending = slot.last.clone();
            slot.failed = None;
        }
    }

    /// Start the same stream again at `ms` (Home button, after the position was saved).
    pub fn restart_at(ms: i64) {
        let mut s = shared().lock().unwrap();
        if let Some(last) = s.slots[0].last.as_mut() {
            last.2 = ms.max(0);
        }
        for slot in &mut s.slots {
            slot.pending = slot.last.clone();
            slot.failed = None;
        }
    }

    fn each_player(f: impl Fn(&GlobalRef)) {
        let s = shared().lock().unwrap();
        for slot in &s.slots {
            if let Some(p) = &slot.player {
                f(p);
            }
        }
    }

    pub fn pause() {
        each_player(|p| call_void(p, "pause"));
    }

    pub fn resume() {
        each_player(|p| call_void(p, "resume"));
    }

    pub fn seek_by(ms: i32) {
        if let Some(p) = &shared().lock().unwrap().slots[0].player {
            with_env(|env| {
                env.call_method(p, "seekBy", "(I)V", &[JValue::Int(ms)])
                    .map(|_| ())
            });
        }
    }

    pub fn set_volume(slot: usize, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        let p = {
            let mut s = shared().lock().unwrap();
            let i = slot.min(SLOTS - 1);
            s.slots[i].volume = volume;
            s.slots[i].player.clone()
        };
        if let Some(p) = p {
            with_env(|env| {
                env.call_method(p, "setVolume", "(F)V", &[JValue::Float(volume)])
                    .map(|_| ())
            });
        }
    }

    /// This pane's sound sync. Positive plays the sound later. Takes effect without reopening the stream.
    pub fn set_offset(slot: usize, offset_ms: i32) {
        let p = {
            let mut s = shared().lock().unwrap();
            let i = slot.min(SLOTS - 1);
            s.slots[i].offset_ms = offset_ms;
            s.slots[i].player.clone()
        };
        if let Some(p) = p {
            with_env(|env| {
                env.call_method(p, "setOffsetMs", "(I)V", &[JValue::Int(offset_ms)])
                    .map(|_| ())
            });
        }
    }

    pub fn configure(decoder: i32, passthrough: bool, offset_ms: i32, match_rate: bool) {
        with_env(|env| {
            let cls = player_class(env)?;
            env.call_static_method(
                cls,
                "configure",
                "(IZIZ)V",
                &[
                    JValue::Int(decoder),
                    JValue::Bool(passthrough as u8),
                    JValue::Int(offset_ms),
                    JValue::Bool(match_rate as u8),
                ],
            )
            .map(|_| ())
        });
    }

    pub fn select_audio(slot: usize, index: i32) {
        let p = shared()
            .lock()
            .unwrap()
            .slots
            .get(slot)
            .and_then(|s| s.player.clone());
        if let Some(p) = p {
            with_env(|env| {
                env.call_method(p, "selectAudio", "(I)V", &[JValue::Int(index)])
                    .map(|_| ())
            });
        }
    }

    pub fn audio_tracks(slot: usize) -> Vec<(bool, String)> {
        track_list(slot, "audioTracks")
    }

    /// Subtitle tracks of the stream in `slot`: (showing, name).
    pub fn text_tracks(slot: usize) -> Vec<(bool, String)> {
        track_list(slot, "textTracks")
    }

    /// Subtitle track `index` from [`text_tracks`], or -1 for none. Stays on for later channels.
    pub fn select_text(slot: usize, index: i32) {
        let p = shared()
            .lock()
            .unwrap()
            .slots
            .get(slot)
            .and_then(|s| s.player.clone());
        if let Some(p) = p {
            with_env(|env| {
                env.call_method(p, "selectText", "(I)V", &[JValue::Int(index)])
                    .map(|_| ())
            });
        }
    }

    /// Subtitle text to show now (empty for none).
    pub fn subtitles(slot: usize) -> String {
        let p = shared()
            .lock()
            .unwrap()
            .slots
            .get(slot)
            .and_then(|s| s.player.clone());
        let Some(p) = p else { return String::new() };
        with_env(|env| {
            let s = env
                .call_method(&p, "subtitles", "()Ljava/lang/String;", &[])?
                .l()?;
            Ok(env
                .get_string(&jni::objects::JString::from(s))?
                .to_string_lossy()
                .into_owned())
        })
        .unwrap_or_default()
    }

    fn track_list(slot: usize, method: &str) -> Vec<(bool, String)> {
        let p = shared()
            .lock()
            .unwrap()
            .slots
            .get(slot)
            .and_then(|s| s.player.clone());
        let Some(p) = p else { return vec![] };
        let text = with_env(|env| {
            let s = env
                .call_method(&p, method, "()Ljava/lang/String;", &[])?
                .l()?;
            Ok(env
                .get_string(&jni::objects::JString::from(s))?
                .to_string_lossy()
                .into_owned())
        });
        text.unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (flag, name) = l.split_once('\t').unwrap_or(("0", l));
                (flag == "1", name.to_string())
            })
            .collect()
    }

    /// Stream-info lines from the engine ("key\tvalue"), refreshed once a second.
    pub fn stream_info(slot: usize) -> Vec<(String, String)> {
        let p = shared()
            .lock()
            .unwrap()
            .slots
            .get(slot)
            .and_then(|s| s.player.clone());
        let Some(p) = p else { return vec![] };
        let text = with_env(|env| {
            let s = env
                .call_method(&p, "streamInfo", "()Ljava/lang/String;", &[])?
                .l()?;
            Ok(env
                .get_string(&jni::objects::JString::from(s))?
                .to_string_lossy()
                .into_owned())
        });
        text.unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    pub fn enter_pip() -> bool {
        let p = shared().lock().unwrap().slots[0].player.clone();
        let Some(p) = p else { return false };
        with_env(|env| env.call_method(p, "enterPip", "()Z", &[])?.z()).unwrap_or(false)
    }

    pub fn in_pip() -> bool {
        let p = shared().lock().unwrap().slots[0].player.clone();
        let Some(p) = p else { return false };
        with_env(|env| env.call_method(p, "inPip", "()Z", &[])?.z()).unwrap_or(false)
    }

    fn read_status(player: &GlobalRef) -> Status {
        let v = with_env(|env| {
            let arr = JIntArray::from(env.call_method(player, "status", "()[I", &[])?.l()?);
            let mut v = [0i32; 10];
            env.get_int_array_region(&arr, 0, &mut v)?;
            Ok(v)
        });
        let Some(v) = v else {
            return Status {
                state: State::Error,
                what: -2,
                ..Default::default()
            };
        };
        Status {
            state: match v[0] {
                1 => State::Loading,
                2 => State::Playing,
                3 => State::Paused,
                4 => State::Ended,
                5 => State::Error,
                6 => State::Background,
                _ => State::Idle,
            },
            what: v[1],
            extra: v[2],
            width: v[3],
            height: v[4],
            buffering: v[5] != 0,
            pos_ms: v[6] as i64,
            dur_ms: v[7] as i64,
            retries: v[8],
            has_frame: v[9] != 0,
        }
    }

    pub fn status() -> Status {
        status_slot(0)
    }

    pub fn status_slot(slot: usize) -> Status {
        let mut s = shared().lock().unwrap();
        let Some(slot) = s.slots.get_mut(slot) else {
            return Status::default();
        };
        if let Some(e) = slot.failed.clone() {
            if super::should_log_failure(&mut slot.logged_fail, &e) {
                log::error!("video: {}", crate::redact::redact_urls(&e));
            }
            return Status {
                state: State::Error,
                what: -2,
                ..Default::default()
            };
        }
        slot.logged_fail = None;
        if slot.pending.is_some() {
            return Status {
                state: State::Loading,
                buffering: true,
                ..Default::default()
            };
        }
        let Some(p) = &slot.player else {
            return Status::default();
        };
        read_status(p)
    }

    unsafe fn build_gl(gl: &glow::Context) -> Result<Gl, String> {
        unsafe {
            // highp: mediump cannot address every texel of a 1080p or 4K frame, so the picture softens.
            let vs_src = "#version 300 es
uniform mat4 u_tex;
out highp vec2 v_uv;
void main() {
    vec2 p = vec2(float(gl_VertexID & 1), float((gl_VertexID >> 1) & 1));
    v_uv = (u_tex * vec4(p, 0.0, 1.0)).xy;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}";
            let fs_src = "#version 300 es
#extension GL_OES_EGL_image_external_essl3 : require
precision highp float;
uniform samplerExternalOES u_s;
in highp vec2 v_uv;
out vec4 o;
void main() { o = vec4(texture(u_s, v_uv).rgb, 1.0); }";
            let program = gl.create_program()?;
            let mut shaders = vec![];
            for (kind, src) in [
                (glow::VERTEX_SHADER, vs_src),
                (glow::FRAGMENT_SHADER, fs_src),
            ] {
                let sh = gl.create_shader(kind)?;
                gl.shader_source(sh, src);
                gl.compile_shader(sh);
                if !gl.get_shader_compile_status(sh) {
                    return Err(format!("shader: {}", gl.get_shader_info_log(sh)));
                }
                gl.attach_shader(program, sh);
                shaders.push(sh);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(format!("link: {}", gl.get_program_info_log(program)));
            }
            for sh in shaders {
                gl.detach_shader(program, sh);
                gl.delete_shader(sh);
            }
            let vao = gl.create_vertex_array()?;
            let mut made = [None, None, None, None];
            for slot in &mut made {
                let id = gl.create_texture()?;
                gl.bind_texture(TEXTURE_EXTERNAL_OES, Some(id));
                gl.tex_parameter_i32(
                    TEXTURE_EXTERNAL_OES,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    TEXTURE_EXTERNAL_OES,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    TEXTURE_EXTERNAL_OES,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_parameter_i32(
                    TEXTURE_EXTERNAL_OES,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
                *slot = Some(id);
            }
            let tex = [
                made[0].unwrap(),
                made[1].unwrap(),
                made[2].unwrap(),
                made[3].unwrap(),
            ];
            gl.bind_texture(TEXTURE_EXTERNAL_OES, None);
            let u_tex = gl.get_uniform_location(program, "u_tex");
            let u_s = gl.get_uniform_location(program, "u_s");
            Ok(Gl {
                program,
                vao,
                tex,
                u_tex,
                u_s,
            })
        }
    }

    fn player_class<'a>(env: &mut JNIEnv<'a>) -> jni::errors::Result<JClass<'a>> {
        let activity =
            unsafe { JObject::from_raw(ndk_context::android_context().context().cast()) };
        // App classes must come from the app's class loader (this thread is not a Java thread).
        let loader = env
            .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
            .l()?;
        let name = env.new_string("tv.lumen.player.VideoPlayer")?;
        let cls = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&name)],
            )?
            .l()?;
        Ok(JClass::from(cls))
    }

    fn new_player(env: &mut JNIEnv, tex: u32) -> jni::errors::Result<GlobalRef> {
        let activity =
            unsafe { JObject::from_raw(ndk_context::android_context().context().cast()) };
        let cls = player_class(env)?;
        let screen = match ACTIVITY.get() {
            Some(p) if *p != 0 => unsafe { JObject::from_raw(*p as jni::sys::jobject) },
            _ => JObject::null(),
        };
        let obj = env.new_object(
            &cls,
            "(ILandroid/content/Context;Ljava/lang/Object;)V",
            &[
                JValue::Int(tex as i32),
                JValue::Object(&activity),
                JValue::Object(&screen),
            ],
        )?;
        env.new_global_ref(obj)
    }

    /// Runs inside egui's painter with the GL context current. `slot` is one pane of multi-view.
    fn paint(gl: &Arc<glow::Context>, slot: usize, draw: bool) {
        let slot = slot.min(SLOTS - 1);
        let mut s = shared().lock().unwrap();
        let key = Arc::as_ptr(gl) as usize;
        if s.gl_key != key {
            // First frame, or the TV gave the app a new GL context: start over.
            for pane in &mut s.slots {
                if let Some(p) = pane.player.take() {
                    call_void(&p, "release");
                }
                if pane.pending.is_none() {
                    pane.pending = pane.last.clone();
                }
            }
            s.gl = None;
            s.gl_key = key;
        }
        if s.gl.is_none() {
            match unsafe { build_gl(gl) } {
                Ok(g) => s.gl = Some(g),
                Err(e) => {
                    s.slots[slot].failed = Some(e);
                    return;
                }
            }
        }
        let tex = s.gl.as_ref().unwrap().tex[slot];
        let mut push_vol = false;
        if s.slots[slot].player.is_none() {
            if s.slots[slot].pending.is_none() && s.slots[slot].last.is_none() {
                return;
            }
            match with_env(|env| new_player(env, tex.0.get())) {
                Some(p) => {
                    s.slots[slot].player = Some(p);
                    push_vol = true;
                }
                None => {
                    s.slots[slot].failed = Some("could not create the player".into());
                    return;
                }
            }
        }
        let player = s.slots[slot].player.clone().unwrap();
        if s.slots[slot].pending.is_some() {
            push_vol = true;
        }
        if let Some((url, ua, start_ms)) = s.slots[slot].pending.take() {
            let opened = with_env(|env| {
                let u = env.new_string(&url)?;
                let a = env.new_string(ua.as_deref().unwrap_or(""))?;
                env.call_method(
                    &player,
                    "open",
                    "(Ljava/lang/String;Ljava/lang/String;J)V",
                    &[
                        JValue::Object(&u),
                        JValue::Object(&a),
                        JValue::Long(start_ms),
                    ],
                )
                .map(|_| ())
            });
            if opened.is_none() {
                s.slots[slot].failed = Some("could not open the video renderer".into());
                return;
            }
        }
        if push_vol {
            let volume = s.slots[slot].volume;
            let offset_ms = s.slots[slot].offset_ms;
            with_env(|env| {
                env.call_method(&player, "setVolume", "(F)V", &[JValue::Float(volume)])?;
                env.call_method(&player, "setOffsetMs", "(I)V", &[JValue::Int(offset_ms)])?;
                Ok(())
            });
        }
        // updateTexImage binds the external texture, even when there's no picture to draw yet.
        unsafe { gl.active_texture(glow::TEXTURE0) };
        let frame = with_env(|env| {
            let result = env.call_method(&player, "frame", "()[F", &[])?.l()?;
            if !draw || result.is_null() {
                return Ok(None);
            }
            let arr = JFloatArray::from(result);
            let mut m = [0f32; 16];
            env.get_float_array_region(&arr, 0, &mut m)?;
            Ok(Some(m))
        });
        unsafe { gl.bind_texture(TEXTURE_EXTERNAL_OES, None) };
        let Some(frame) = frame else {
            s.slots[slot].failed = Some("could not acquire a video frame".into());
            return;
        };
        let Some(m) = frame else { return };
        let g = s.gl.as_ref().unwrap();
        unsafe {
            gl.disable(glow::BLEND);
            gl.use_program(Some(g.program));
            gl.bind_vertex_array(Some(g.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(TEXTURE_EXTERNAL_OES, Some(g.tex[slot]));
            gl.uniform_1_i32(g.u_s.as_ref(), 0);
            gl.uniform_matrix_4_f32_slice(g.u_tex.as_ref(), false, &m);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_texture(TEXTURE_EXTERNAL_OES, None);
            gl.bind_vertex_array(None);
        }
    }

    pub fn callback(rect: egui::Rect) -> egui::PaintCallback {
        callback_slot(0, rect)
    }

    pub fn callback_slot(slot: usize, rect: egui::Rect) -> egui::PaintCallback {
        surface_callback(slot, rect, true)
    }

    pub fn drain_callback(rect: egui::Rect) -> egui::PaintCallback {
        surface_callback(0, rect, false)
    }

    fn surface_callback(slot: usize, rect: egui::Rect, draw: bool) -> egui::PaintCallback {
        egui::PaintCallback {
            rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |_info, painter| {
                paint(painter.gl(), slot, draw)
            })),
        }
    }

    pub const AVAILABLE: bool = true;
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::{State, Status};
    use eframe::egui;

    pub fn open(_url: &str, _ua: Option<&str>, _start_ms: i64) {}
    pub fn open_slot(_slot: usize, _url: &str, _ua: Option<&str>, _start_ms: i64) {}
    pub fn stop() {}
    pub fn stop_slot(_slot: usize) {}
    pub fn restart() {}
    pub fn restart_at(_ms: i64) {}
    pub fn pause() {}
    pub fn resume() {}
    pub fn seek_by(_ms: i32) {}
    pub fn set_volume(_slot: usize, _volume: f32) {}
    pub fn set_offset(_slot: usize, _offset_ms: i32) {}
    pub fn configure(_decoder: i32, _passthrough: bool, _offset_ms: i32, _match_rate: bool) {}
    pub fn select_audio(_slot: usize, _index: i32) {}
    pub fn audio_tracks(_slot: usize) -> Vec<(bool, String)> {
        Vec::new()
    }
    pub fn text_tracks(_slot: usize) -> Vec<(bool, String)> {
        Vec::new()
    }
    pub fn select_text(_slot: usize, _index: i32) {}
    pub fn subtitles(_slot: usize) -> String {
        std::env::var("LUMEN_SUBS")
            .unwrap_or_default()
            .replace("\\n", "\n")
    }
    pub fn stream_info(_slot: usize) -> Vec<(String, String)> {
        Vec::new()
    }
    pub fn enter_pip() -> bool {
        false
    }
    pub fn in_pip() -> bool {
        false
    }
    pub fn status() -> Status {
        Status {
            state: State::Error,
            what: 0,
            extra: 0,
            ..Default::default()
        }
    }
    pub fn status_slot(_slot: usize) -> Status {
        Status {
            state: State::Idle,
            ..Default::default()
        }
    }
    pub fn callback(rect: egui::Rect) -> egui::PaintCallback {
        callback_slot(0, rect)
    }
    pub fn callback_slot(_slot: usize, rect: egui::Rect) -> egui::PaintCallback {
        egui::PaintCallback {
            rect,
            callback: std::sync::Arc::new(eframe::egui_glow::CallbackFn::new(|_, _| {})),
        }
    }

    pub fn drain_callback(rect: egui::Rect) -> egui::PaintCallback {
        callback(rect)
    }
    pub const AVAILABLE: bool = false;
}

#[cfg(target_os = "android")]
pub use imp::set_activity;
pub use imp::{
    AVAILABLE, audio_tracks, callback, callback_slot, configure, drain_callback, enter_pip, in_pip,
    open, open_slot, pause, restart, restart_at, resume, seek_by, select_audio, select_text,
    set_offset, set_volume, status, status_slot, stop, stop_slot, stream_info, subtitles,
    text_tracks,
};

/// Largest rectangle with the video's shape that fits `area` (black bars elsewhere).
/// Settings → Picture size, as chosen in the player's options.
pub const PICTURE_SIZES: [&str; 5] = ["Fit", "Fill (crop)", "Stretch", "16:9", "4:3"];

/// Where the picture goes in `area` for picture size `mode` (index into [`PICTURE_SIZES`]).
/// Fill can be larger than `area`; the parts outside are cut off.
pub fn fit_mode(area: egui::Rect, w: i32, h: i32, mode: usize) -> egui::Rect {
    match mode {
        1 if w > 0 && h > 0 => {
            let s = (area.width() / w as f32).max(area.height() / h as f32);
            egui::Rect::from_center_size(area.center(), egui::vec2(w as f32 * s, h as f32 * s))
        }
        2 => area,
        3 => fit(area, 16, 9),
        4 => fit(area, 4, 3),
        _ => fit(area, w, h),
    }
}

pub fn fit(area: egui::Rect, w: i32, h: i32) -> egui::Rect {
    if w <= 0 || h <= 0 {
        return area;
    }
    let a = w as f32 / h as f32;
    let size = if area.width() / area.height() > a {
        egui::vec2(area.height() * a, area.height())
    } else {
        egui::vec2(area.width(), area.width() / a)
    };
    egui::Rect::from_center_size(area.center(), size)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_failure_is_logged_once_until_it_changes() {
        let mut logged = None;
        assert!(super::should_log_failure(
            &mut logged,
            "could not create the player"
        ));
        assert!(!super::should_log_failure(
            &mut logged,
            "could not create the player"
        ));
        assert!(super::should_log_failure(&mut logged, "a different error"));
        assert!(!super::should_log_failure(&mut logged, "a different error"));
        // A retry that clears the last message logs the same error again.
        logged = None;
        assert!(super::should_log_failure(
            &mut logged,
            "could not create the player"
        ));
    }
}
