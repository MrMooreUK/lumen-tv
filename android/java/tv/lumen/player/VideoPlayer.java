package tv.lumen.player;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.graphics.SurfaceTexture;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Surface;
import android.view.WindowManager;

import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.VideoSize;
import androidx.media3.datasource.DefaultDataSource;
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.datasource.HttpDataSource;
import androidx.media3.exoplayer.DefaultLoadControl;
import androidx.media3.exoplayer.DefaultRenderersFactory;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.extractor.DefaultExtractorsFactory;
import androidx.media3.extractor.ts.DefaultTsPayloadReaderFactory;

/**
 * The built-in player, on the open-source Media3 ExoPlayer engine (the same engine family serious
 * IPTV apps use): live MPEG-TS over HTTP, HLS (TS and fMP4), MP4 / MKV films, adaptive quality,
 * and the TV's hardware video decoders. Frames go straight into a GL texture that the Rust app
 * draws full screen, so no frame is ever copied. Rust drives it over JNI (src/video.rs) from its
 * GL thread; every engine call is handed to the main thread, and {@link #status()} reads values
 * the main thread keeps up to date.
 */
public final class VideoPlayer implements Player.Listener, Application.ActivityLifecycleCallbacks {

    // States shared with src/video.rs.
    static final int IDLE = 0, LOADING = 1, PLAYING = 2, PAUSED = 3, ENDED = 4, ERROR = 5, STOPPED_IN_BACKGROUND = 6;

    // Buffering, from the original's player (ExoPlayer builder p137/C4081.C4083, load control
    // p137/C4133): keep 50 s ahead, 64 KB allocator pieces, and after a stall wait for 5 s so it
    // does not stutter on and off. Films and episodes wait for the original's 2.5 s before the first
    // picture; live channels start after 1 s so zapping is faster than the original.
    static final int MIN_BUFFER_MS = 50_000, MAX_BUFFER_MS = 50_000, RESTART_MS = 5_000;
    static final int FILM_START_MS = 2500, LIVE_START_MS = 1_000;
    // The original's HTTP source (upstream/C1121 builder): 8 s to connect, 8 s per read.
    static final int CONNECT_TIMEOUT_MS = 8_000, READ_TIMEOUT_MS = 8_000;

    private final Context context;
    private final Handler main = new Handler(Looper.getMainLooper());
    private volatile Activity activity;
    private final SurfaceTexture texture;
    private final Surface surface;
    private final float[] matrix = new float[16];
    private ExoPlayer exo;
    private String url, userAgent;
    private long startMs;
    private boolean triedHls;
    private volatile int state = IDLE;
    private volatile int what, extra, width, height;
    private volatile boolean buffering;
    private volatile long pos, dur;

    /**
     * @param context the app (used to open streams and to hear about the app going to the background)
     * @param screen  the on-screen Activity if known (used to keep the TV awake while watching)
     */
    public VideoPlayer(int textureName, Context context, Object screen) {
        this.context = context.getApplicationContext();
        this.activity = screen instanceof Activity ? (Activity) screen : null;
        texture = new SurfaceTexture(textureName);
        surface = new Surface(texture);
        android.opengl.Matrix.setIdentityM(matrix, 0);
        if (this.context instanceof Application) {
            ((Application) this.context).registerActivityLifecycleCallbacks(this);
        }
    }

    // ---- called by Rust (GL thread): hand over to the main thread ----

    /** Start a stream at `startMs` (0 from the beginning). Returns at once; the engine connects in the background. */
    public void open(final String url, final String userAgent, final long startMs) {
        state = LOADING;
        buffering = true;
        what = extra = width = height = 0;
        pos = dur = 0;
        main.post(new Runnable() {
            @Override
            public void run() {
                VideoPlayer.this.url = url;
                VideoPlayer.this.userAgent = userAgent;
                VideoPlayer.this.startMs = Math.max(0, startMs);
                triedHls = false;
                start(false);
            }
        });
    }

    public void stop() {
        state = IDLE;
        main.post(new Runnable() {
            @Override
            public void run() {
                releasePlayer();
                state = IDLE;
                keepScreenOn(false);
            }
        });
    }

    public void pause() {
        main.post(new Runnable() {
            @Override
            public void run() {
                if (exo != null) {
                    exo.setPlayWhenReady(false);
                    update();
                }
            }
        });
    }

    public void resume() {
        main.post(new Runnable() {
            @Override
            public void run() {
                if (exo != null) {
                    if (exo.getPlaybackState() == Player.STATE_ENDED) {
                        exo.seekTo(0);
                    }
                    exo.setPlayWhenReady(true);
                    update();
                }
            }
        });
    }

    /** Jump forwards (positive) or back (negative), for films and recordings. */
    public void seekBy(final int ms) {
        main.post(new Runnable() {
            @Override
            public void run() {
                if (exo != null && exo.isCurrentMediaItemSeekable()) {
                    long d = exo.getDuration();
                    long to = Math.max(0, exo.getCurrentPosition() + ms);
                    if (d != C.TIME_UNSET && d > 0) {
                        to = Math.min(to, d - 1000);
                    }
                    exo.seekTo(to);
                    if (exo.getPlaybackState() == Player.STATE_ENDED) {
                        exo.setPlayWhenReady(true);
                    }
                    update();
                }
            }
        });
    }

    /** {state, error code, http status, video width, video height, buffering, position ms, duration ms}. */
    public int[] status() {
        return new int[] {state, what, extra, width, height, buffering ? 1 : 0, (int) Math.min(pos, Integer.MAX_VALUE), (int) Math.min(dur, Integer.MAX_VALUE)};
    }

    /** Latch the newest frame into the texture (call on the GL thread) and return its UV matrix. */
    public float[] frame() {
        try {
            texture.updateTexImage();
            texture.getTransformMatrix(matrix);
        } catch (RuntimeException ignored) {
        }
        return matrix;
    }

    /** The GL texture is going away (new GL context): free everything. */
    public void release() {
        main.post(new Runnable() {
            @Override
            public void run() {
                releasePlayer();
                if (context instanceof Application) {
                    ((Application) context).unregisterActivityLifecycleCallbacks(VideoPlayer.this);
                }
                surface.release();
                texture.release();
                keepScreenOn(false);
            }
        });
    }

    // ---- main thread ----

    private void start(boolean asHls) {
        releasePlayer();
        state = LOADING;
        buffering = true;
        HttpDataSource.Factory http = new DefaultHttpDataSource.Factory()
                .setUserAgent(userAgent != null && !userAgent.isEmpty() ? userAgent : "Lumen TV")
                .setConnectTimeoutMs(CONNECT_TIMEOUT_MS)
                .setReadTimeoutMs(READ_TIMEOUT_MS)
                .setAllowCrossProtocolRedirects(true);
        // Live MPEG-TS from IPTV panels often starts mid-picture and marks keyframes loosely.
        DefaultExtractorsFactory extractors = new DefaultExtractorsFactory()
                .setTsExtractorFlags(DefaultTsPayloadReaderFactory.FLAG_ALLOW_NON_IDR_KEYFRAMES
                        | DefaultTsPayloadReaderFactory.FLAG_DETECT_ACCESS_UNITS)
                .setConstantBitrateSeekingEnabled(true);
        DefaultMediaSourceFactory sources = new DefaultMediaSourceFactory(new DefaultDataSource.Factory(context, http), extractors);
        // The TV's own chips decode first; the FFmpeg sound decoders (as in the original's
        // libffmpegJNI.so: AC3, E-AC3, DTS, TrueHD, MLP, MP3, AAC) take over when a chip can't.
        DefaultRenderersFactory renderers = new DefaultRenderersFactory(context)
                .setEnableDecoderFallback(true)
                .setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON);
        DefaultLoadControl load = new DefaultLoadControl.Builder()
                .setAllocator(new androidx.media3.exoplayer.upstream.DefaultAllocator(true, 65_536))
                .setBufferDurationsMs(MIN_BUFFER_MS, MAX_BUFFER_MS, isFilm(url) ? FILM_START_MS : LIVE_START_MS, RESTART_MS)
                .build();
        ExoPlayer p = new ExoPlayer.Builder(context, renderers)
                .setMediaSourceFactory(sources)
                .setLoadControl(load)
                .setLooper(Looper.getMainLooper())
                .build();
        exo = p;
        p.setAudioAttributes(new AudioAttributes.Builder()
                .setUsage(C.USAGE_MEDIA)
                .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
                .build(), true);
        p.setVideoSurface(surface);
        p.addListener(this);
        MediaItem.Builder item = new MediaItem.Builder().setUri(url);
        if (asHls) {
            item.setMimeType(MimeTypes.APPLICATION_M3U8);
        }
        p.setMediaItem(item.build());
        p.setPlayWhenReady(true);
        // Seek before prepare so a resumed film starts there, instead of flashing the opening.
        if (startMs > 0) {
            p.seekTo(startMs);
        }
        p.prepare();
        keepScreenOn(true);
        main.removeCallbacks(tick);
        main.post(tick);
    }

    /** Films, episodes and recordings (Xtream /movie/ and /series/ addresses, or plain video files). */
    static boolean isFilm(String url) {
        String u = url.toLowerCase();
        int q = u.indexOf('?');
        String path = q >= 0 ? u.substring(0, q) : u;
        return path.contains("/movie/") || path.contains("/series/") || path.startsWith("file:") || path.startsWith("/")
                || path.endsWith(".mp4") || path.endsWith(".mkv") || path.endsWith(".avi") || path.endsWith(".mov");
    }

    private void releasePlayer() {
        main.removeCallbacks(tick);
        if (exo != null) {
            ExoPlayer p = exo;
            exo = null;
            p.removeListener(this);
            p.release();
        }
    }

    /** Position for the progress bar, refreshed 4 times a second while a stream is open. */
    private final Runnable tick = new Runnable() {
        @Override
        public void run() {
            if (exo != null) {
                update();
                main.postDelayed(this, 250);
            }
        }
    };

    private void update() {
        ExoPlayer p = exo;
        if (p == null) {
            return;
        }
        pos = Math.max(0, p.getCurrentPosition());
        long d = p.getDuration();
        // Live streams report no length (or a moving window): treat them as live.
        dur = d == C.TIME_UNSET || p.isCurrentMediaItemLive() ? 0 : d;
        int ps = p.getPlaybackState();
        if (state == ERROR) {
            return;
        }
        if (ps == Player.STATE_ENDED) {
            state = ENDED;
        } else if (ps == Player.STATE_READY || (ps == Player.STATE_BUFFERING && state != LOADING)) {
            state = p.getPlayWhenReady() ? PLAYING : PAUSED;
        }
        buffering = ps == Player.STATE_BUFFERING;
    }

    private void keepScreenOn(final boolean on) {
        // While watching, the TV must not dim or start its screensaver.
        final Activity a = activity;
        if (a == null) {
            return;
        }
        a.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                if (on) {
                    a.getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                } else {
                    a.getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                }
            }
        });
    }

    // ---- engine events (main thread) ----

    @Override
    public void onPlaybackStateChanged(int ps) {
        update();
    }

    @Override
    public void onPlayWhenReadyChanged(boolean playWhenReady, int reason) {
        update();
    }

    @Override
    public void onVideoSizeChanged(VideoSize v) {
        if (v.width > 0 && v.height > 0) {
            width = Math.round(v.width * (v.pixelWidthHeightRatio > 0 ? v.pixelWidthHeightRatio : 1f));
            height = v.height;
        }
    }

    @Override
    public void onRenderedFirstFrame() {
        buffering = false;
        update();
    }

    @Override
    public void onPlayerError(PlaybackException e) {
        ExoPlayer p = exo;
        if (p == null) {
            return;
        }
        // A live stream fell behind its window: jump back to the live edge.
        if (e.errorCode == PlaybackException.ERROR_CODE_BEHIND_LIVE_WINDOW) {
            p.seekToDefaultPosition();
            p.prepare();
            return;
        }
        // Some panels serve HLS from addresses that do not end in .m3u8: try reading it as HLS once.
        if (!triedHls && (e.errorCode == PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED
                || e.errorCode == PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED)
                && !url.toLowerCase().contains(".m3u8")) {
            triedHls = true;
            start(true);
            return;
        }
        int code = 0;
        Throwable c = e.getCause();
        if (c instanceof HttpDataSource.InvalidResponseCodeException) {
            code = ((HttpDataSource.InvalidResponseCodeException) c).responseCode;
        }
        what = e.errorCode;
        extra = code;
        buffering = false;
        state = ERROR;
        keepScreenOn(false);
    }

    // ---- app sent to the background (Home button): stop, so sound does not carry on ----

    @Override
    public void onActivityPaused(Activity a) {
        // The app has a single screen, so any pause means it left the foreground.
        if (exo != null) {
            releasePlayer();
            state = STOPPED_IN_BACKGROUND;
            keepScreenOn(false);
        }
    }

    @Override
    public void onActivityCreated(Activity a, Bundle b) {
    }

    @Override
    public void onActivityStarted(Activity a) {
    }

    @Override
    public void onActivityResumed(Activity a) {
        activity = a;
    }

    @Override
    public void onActivityStopped(Activity a) {
    }

    @Override
    public void onActivitySaveInstanceState(Activity a, Bundle b) {
    }

    @Override
    public void onActivityDestroyed(Activity a) {
    }
}
