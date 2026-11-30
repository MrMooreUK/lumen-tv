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
}

impl Status {
    /// Friendly text for an engine error.
    pub fn error_text(&self) -> String {
        // `what` is the engine's error code (Media3 PlaybackException: 1xxx general, 2xxx network,
        // 3xxx stream format, 4xxx video decoder, 5xxx sound), `extra` the HTTP status if any.
        let why = match (self.what, self.extra) {
            (_, 401 | 403) => "The provider refused this stream. Your login may have expired, or too many devices are watching at once.",
            (_, 404 | 410) => "This channel is no longer on the provider's server.",
            (_, 500..=599) => "The provider's server is busy or down. Try again in a moment.",
            (2001 | 2006, _) => "The stream could not be reached. Check the TV's internet connection, or the channel may be offline.",
            (2002 | 1003, _) => "The stream took too long to answer.",
            (2004 | 2005 | 2008, _) => "The provider did not send this stream.",
            (3001..=3004, _) => "This stream's format could not be read.",
            (4001..=4005, _) => "The TV's video chip cannot decode this channel's picture format.",
            (5001 | 5002, _) => "The TV could not play this channel's sound.",
            _ => "The channel did not start. It may be offline.",
        };
        if self.extra > 0 { format!("{why} (code {}, HTTP {})", self.what, self.extra) } else { format!("{why} (code {})", self.what) }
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

    struct Gl {
        program: glow::Program,
        vao: glow::VertexArray,
        tex: glow::Texture,
        u_tex: Option<glow::UniformLocation>,
        u_s: Option<glow::UniformLocation>,
    }

    #[derive(Default)]
    struct Shared {
        player: Option<GlobalRef>,
        /// Stream to open once the GL texture exists (url, user agent, start position ms).
        pending: Option<(String, Option<String>, i64)>,
        /// Last stream opened, to start again after the app comes back from the background.
        last: Option<(String, Option<String>, i64)>,
        gl: Option<Gl>,
        /// Identity of the GL context the texture belongs to.
        gl_key: usize,
        failed: Option<String>,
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
        VM.get_or_init(|| unsafe { JavaVM::from_raw(ndk_context::android_context().vm().cast()) }.ok()).as_ref()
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

    pub fn open(url: &str, ua: Option<&str>, start_ms: i64) {
        let mut s = shared().lock().unwrap();
        let req = (url.to_string(), ua.map(str::to_string), start_ms.max(0));
        s.last = Some(req.clone());
        s.pending = Some(req);
        s.failed = None;
    }

    pub fn stop() {
        let mut s = shared().lock().unwrap();
        s.pending = None;
        s.last = None;
        if let Some(p) = &s.player {
            call_void(p, "stop");
        }
    }

    pub fn restart() {
        let mut s = shared().lock().unwrap();
        s.pending = s.last.clone();
    }

    /// Start the same stream again at `ms` (Home button, after the position was saved).
    pub fn restart_at(ms: i64) {
        let mut s = shared().lock().unwrap();
        if let Some(last) = s.last.as_mut() {
            last.2 = ms.max(0);
        }
        s.pending = s.last.clone();
    }

    pub fn pause() {
        if let Some(p) = &shared().lock().unwrap().player {
            call_void(p, "pause");
        }
    }

    pub fn resume() {
        if let Some(p) = &shared().lock().unwrap().player {
            call_void(p, "resume");
        }
    }

    pub fn seek_by(ms: i32) {
        if let Some(p) = &shared().lock().unwrap().player {
            with_env(|env| env.call_method(p, "seekBy", "(I)V", &[JValue::Int(ms)]).map(|_| ()));
        }
    }

    pub fn status() -> Status {
        let s = shared().lock().unwrap();
        if let Some(e) = &s.failed {
            log::error!("video: {e}");
            return Status { state: State::Error, what: -2, ..Default::default() };
        }
        if s.pending.is_some() {
            return Status { state: State::Loading, buffering: true, ..Default::default() };
        }
        let Some(p) = &s.player else { return Status::default() };
        let v = with_env(|env| {
            let arr = JIntArray::from(env.call_method(p, "status", "()[I", &[])?.l()?);
            let mut v = [0i32; 8];
            env.get_int_array_region(&arr, 0, &mut v)?;
            Ok(v)
        })
        .unwrap_or_default();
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
        }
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
            for (kind, src) in [(glow::VERTEX_SHADER, vs_src), (glow::FRAGMENT_SHADER, fs_src)] {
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
            let tex = gl.create_texture()?;
            gl.bind_texture(TEXTURE_EXTERNAL_OES, Some(tex));
            gl.tex_parameter_i32(TEXTURE_EXTERNAL_OES, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(TEXTURE_EXTERNAL_OES, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(TEXTURE_EXTERNAL_OES, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(TEXTURE_EXTERNAL_OES, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.bind_texture(TEXTURE_EXTERNAL_OES, None);
            let u_tex = gl.get_uniform_location(program, "u_tex");
            let u_s = gl.get_uniform_location(program, "u_s");
            Ok(Gl { program, vao, tex, u_tex, u_s })
        }
    }

    fn new_player(env: &mut JNIEnv, tex: u32) -> jni::errors::Result<GlobalRef> {
        let activity = unsafe { JObject::from_raw(ndk_context::android_context().context().cast()) };
        // App classes must come from the app's class loader (this thread is not a Java thread).
        let loader = env.call_method(&activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let name = env.new_string("tv.lumen.player.VideoPlayer")?;
        let cls = env.call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?;
        let cls = JClass::from(cls);
        let screen = match ACTIVITY.get() {
            Some(p) if *p != 0 => unsafe { JObject::from_raw(*p as jni::sys::jobject) },
            _ => JObject::null(),
        };
        let obj = env.new_object(
            &cls,
            "(ILandroid/content/Context;Ljava/lang/Object;)V",
            &[JValue::Int(tex as i32), JValue::Object(&activity), JValue::Object(&screen)],
        )?;
        env.new_global_ref(obj)
    }

    /// Runs inside egui's painter with the GL context current.
    fn paint(gl: &Arc<glow::Context>) {
        let mut s = shared().lock().unwrap();
        let key = Arc::as_ptr(gl) as usize;
        if s.gl_key != key {
            // First frame, or the TV gave the app a new GL context: start over.
            if let Some(p) = s.player.take() {
                call_void(&p, "release");
            }
            s.gl = None;
            s.gl_key = key;
            if s.pending.is_none() {
                s.pending = s.last.clone();
            }
        }
        if s.gl.is_none() {
            match unsafe { build_gl(gl) } {
                Ok(g) => s.gl = Some(g),
                Err(e) => {
                    s.failed = Some(e);
                    return;
                }
            }
        }
        let tex = s.gl.as_ref().unwrap().tex;
        if s.player.is_none() {
            match with_env(|env| new_player(env, tex.0.get())) {
                Some(p) => s.player = Some(p),
                None => {
                    s.failed = Some("could not create the player".into());
                    return;
                }
            }
        }
        let player = s.player.clone().unwrap();
        if let Some((url, ua, start_ms)) = s.pending.take() {
            with_env(|env| {
                let u = env.new_string(&url)?;
                let a = env.new_string(ua.as_deref().unwrap_or(""))?;
                env.call_method(
                    &player,
                    "open",
                    "(Ljava/lang/String;Ljava/lang/String;J)V",
                    &[JValue::Object(&u), JValue::Object(&a), JValue::Long(start_ms)],
                )
                .map(|_| ())
            });
        }
        let m = with_env(|env| {
            let arr = JFloatArray::from(env.call_method(&player, "frame", "()[F", &[])?.l()?);
            let mut m = [0f32; 16];
            env.get_float_array_region(&arr, 0, &mut m)?;
            Ok(m)
        });
        let Some(m) = m else { return };
        let g = s.gl.as_ref().unwrap();
        unsafe {
            gl.disable(glow::BLEND);
            gl.use_program(Some(g.program));
            gl.bind_vertex_array(Some(g.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(TEXTURE_EXTERNAL_OES, Some(g.tex));
            gl.uniform_1_i32(g.u_s.as_ref(), 0);
            gl.uniform_matrix_4_f32_slice(g.u_tex.as_ref(), false, &m);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_texture(TEXTURE_EXTERNAL_OES, None);
            gl.bind_vertex_array(None);
        }
    }

    pub fn callback(rect: egui::Rect) -> egui::PaintCallback {
        egui::PaintCallback {
            rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(|_info, painter| paint(painter.gl()))),
        }
    }

    pub const AVAILABLE: bool = true;
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::{State, Status};
    use eframe::egui;

    pub fn open(_url: &str, _ua: Option<&str>, _start_ms: i64) {}
    pub fn stop() {}
    pub fn restart() {}
    pub fn restart_at(_ms: i64) {}
    pub fn pause() {}
    pub fn resume() {}
    pub fn seek_by(_ms: i32) {}
    pub fn status() -> Status {
        Status { state: State::Error, what: 0, extra: 0, ..Default::default() }
    }
    pub fn callback(rect: egui::Rect) -> egui::PaintCallback {
        egui::PaintCallback { rect, callback: std::sync::Arc::new(()) }
    }
    pub const AVAILABLE: bool = false;
}

pub use imp::{callback, open, pause, restart, restart_at, resume, seek_by, status, stop, AVAILABLE};
#[cfg(target_os = "android")]
pub use imp::set_activity;

/// Largest rectangle with the video's shape that fits `area` (black bars elsewhere).
pub fn fit(area: egui::Rect, w: i32, h: i32) -> egui::Rect {
    if w <= 0 || h <= 0 {
        return area;
    }
    let a = w as f32 / h as f32;
    let size = if area.width() / area.height() > a { egui::vec2(area.height() * a, area.height()) } else { egui::vec2(area.width(), area.width() / a) };
    egui::Rect::from_center_size(area.center(), size)
}
