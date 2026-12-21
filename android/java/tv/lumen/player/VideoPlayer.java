package tv.lumen.player;

import android.app.Activity;
import android.app.Application;
import android.app.PictureInPictureParams;
import android.content.Context;
import android.content.pm.PackageManager;
import android.graphics.SurfaceTexture;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Rational;
import android.view.Surface;
import android.view.WindowManager;

import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.Format;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.PlaybackParameters;
import androidx.media3.common.Player;
import androidx.media3.common.TrackSelectionOverride;
import androidx.media3.common.Tracks;
import androidx.media3.common.VideoSize;
import androidx.media3.common.text.Cue;
import androidx.media3.common.text.CueGroup;
import androidx.media3.datasource.DataSource;
import androidx.media3.datasource.DataSpec;
import androidx.media3.datasource.TransferListener;
import androidx.media3.exoplayer.DecoderCounters;
import androidx.media3.exoplayer.analytics.AnalyticsListener;
import androidx.media3.common.ColorInfo;
import androidx.media3.datasource.DefaultDataSource;
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.datasource.HttpDataSource;
import androidx.media3.exoplayer.DefaultLoadControl;
import androidx.media3.exoplayer.DefaultRenderersFactory;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.Renderer;
import androidx.media3.exoplayer.SeekParameters;
import androidx.media3.exoplayer.audio.AudioOffloadSupport;
import androidx.media3.exoplayer.audio.AudioSink;
import androidx.media3.exoplayer.mediacodec.MediaCodecAdapter;
import androidx.media3.exoplayer.video.MediaCodecVideoRenderer;
import androidx.media3.exoplayer.video.VideoRendererEventListener;
import androidx.media3.exoplayer.mediacodec.MediaCodecInfo;
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector;
import androidx.media3.exoplayer.mediacodec.MediaCodecUtil;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.exoplayer.trackselection.AdaptiveTrackSelection;
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector;
import androidx.media3.exoplayer.upstream.DefaultBandwidthMeter;
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy;
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy;
import androidx.media3.extractor.DefaultExtractorsFactory;
import androidx.media3.extractor.ts.DefaultTsPayloadReaderFactory;
import androidx.media3.extractor.ts.TsExtractor;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * The built-in player, on the open-source Media3 ExoPlayer engine (the same engine family serious
 * IPTV apps use). It plays live MPEG-TS over HTTP, HLS (TS and fMP4), DASH, SmoothStreaming, RTSP,
 * UDP and RTP multicast, and MP4 / MKV / WebM films, on the TV's hardware video decoders. Sound the
 * chip cannot do (AC3, E-AC3, DTS, TrueHD, MP3, AAC) falls back to FFmpeg. A stream with several
 * qualities opens on the best picture the screen and the decoder can show, and steps down only when
 * the link cannot keep that picture up. Frames go straight into a GL texture that the Rust app
 * draws full screen, so no frame is ever copied.
 *
 * <p>Rust drives it over JNI (src/video.rs) from its GL thread; every engine call is handed to the
 * main thread, and {@link #status()} reads values the main thread keeps up to date.
 */
public final class VideoPlayer implements Player.Listener, Application.ActivityLifecycleCallbacks {

    // States shared with src/video.rs.
    static final int IDLE = 0, LOADING = 1, PLAYING = 2, PAUSED = 3, ENDED = 4, ERROR = 5, STOPPED_IN_BACKGROUND = 6;

    // A live channel starts once a couple of seconds are in hand (fast zapping, enough to hide one
    // network hiccup) and then keeps 15–30 s ahead. Films keep the original's deeper buffer.
    // Time wins over a byte cap, so a high-bitrate channel is not cut off with only a sliver stored.
    static final int LIVE_MIN_MS = 15_000, LIVE_MAX_MS = 30_000, LIVE_START_MS = 2_000, LIVE_RESTART_MS = 4_000;
    static final int FILM_MIN_MS = 30_000, FILM_MAX_MS = 50_000, FILM_START_MS = 2_500, FILM_RESTART_MS = 5_000;
    static final int TARGET_BYTES = 32 * 1024 * 1024;
    static final int CONNECT_TIMEOUT_MS = 10_000, READ_TIMEOUT_MS = 20_000;
    // While a raw live stream is thin, play a touch slower so the cushion refills without a stall.
    // While it is deep, play a touch faster so the delay does not grow. HLS and DASH do this themselves.
    static final float PACE_SLOW = 0.96f, PACE_FAST = 1.03f;
    static final long PACE_EVERY_MS = 2_000, PACE_AFTER_MS = 3_000;
    /** How long a stream with a picture format may go without showing a picture. */
    static final long NO_PICTURE_MS = 6_000;
    // A live channel whose picture has not moved for this long is reconnected. A trickle of
    // data (keep-alive or null packets) keeps the socket's read timeout from ever firing.
    static final long STALL_RECONNECT_MS = 12_000;
    // Opening guess for a television on ethernet: high enough that the first picture is the top
    // rendition the screen can show. The meter then replaces it with the measured speed of the link.
    static final long INITIAL_BITRATE = 25_000_000L;
    static final int QUALITY_UP_MS = 4_000, QUALITY_DOWN_MS = 25_000, QUALITY_KEEP_MS = 15_000;
    static final float BANDWIDTH_FRACTION = 0.9f;
    // A live channel that drops (the panel closed the connection, the network blinked, the server
    // answered 5xx or "too many connections") is opened again after these pauses before the error
    // card is shown. Films and catch-up are not retried: they have an end, and a position to keep.
    static final long[] RETRY_MS = {1_000, 2_000, 4_000, 8_000, 8_000, 8_000};
    // Default for a stream with no saved sync. Positive offset releases the picture earlier, so the sound is later.
    static volatile int audioDecoder;
    static volatile boolean audioPassthrough = true;
    static volatile long audioOffsetUs;
    // Set before entering picture-in-picture so every pane ignores the pause that Android sends.
    static volatile boolean keepForPip;

    // Settings → Player → Match frame rate.
    static volatile boolean matchFrameRate;
    // The screen whose display mode is changed for frame-rate matching.
    static volatile Activity modeActivity;
    private static final Handler ui = new Handler(Looper.getMainLooper());
    // After the last stream stops, give the TV back its usual mode. Delayed so a channel change
    // (stop, then the next stream) doesn't switch the screen away and back.
    private static final long MODE_RESET_DELAY_MS = 4_000;
    private static final Runnable resetMode = new Runnable() {
        @Override
        public void run() {
            setDisplayMode(0);
        }
    };

    /** Sound delay in milliseconds. Positive plays the sound later than the picture. Applies live. */
    public static void configure(int decoder, boolean passthrough, int offsetMs, boolean matchRate) {
        audioDecoder = decoder;
        audioPassthrough = passthrough;
        audioOffsetUs = offsetMs * 1000L;
        boolean was = matchFrameRate;
        matchFrameRate = matchRate;
        if (was && !matchRate) {
            ui.removeCallbacks(resetMode);
            ui.post(resetMode);
        }
    }

    private final Context context;
    private final Handler main = new Handler(Looper.getMainLooper());
    // One meter for the process. Channel changes keep the measured speed instead of guessing again.
    private static volatile DefaultBandwidthMeter bandwidth;
    private volatile Activity activity;
    private final SurfaceTexture texture;
    private final Surface surface;
    private final float[] matrix = new float[16];
    // The GL thread owns the texture timestamp and matrix. The player thread signals when
    // the current decoder has output its first frame, including after a reconnect.
    private long frameTimestampNs;
    private volatile boolean firstFrameRendered;
    private volatile boolean frameLatched;
    private ExoPlayer exo;
    private DefaultTrackSelector selector;
    private volatile String audioJoined = "";
    // Subtitle tracks (same format as audioJoined) and the subtitle text on screen now.
    private volatile String textJoined = "";
    private volatile String subtitleNow = "";
    // Subtitles stay on (in this language, null = any) for every channel once picked, until
    // turned off. Shared by all panes and kept for the whole run of the app.
    static volatile boolean textOn;
    static volatile String textLanguage;
    private volatile boolean pip;
    /** Applied again in start(), so a mute that arrives before the engine exists still holds. */
    private volatile float volume = 1f;
    /** This pane's sound sync, in microseconds. Positive releases the picture earlier so the sound is later. */
    private volatile long offsetUs;
    /** Current playback speed, for diagnostics. */
    volatile float speedNow = 1f;
    /** Reopened with access-unit detection because no picture came without it (main thread). */
    private boolean detectAccessUnits;
    private boolean lastAsHls;
    /** Set once Rust has chosen this pane's offset, so start() does not replace it with the default. */
    private volatile boolean offsetSet;
    private String url, userAgent;
    private long startMs, openedAt, lastPaceMs;
    /** When the picture last moved (a new frame reached the screen), and the frame count then. */
    private long lastProgressMs, lastFramesSeen, lastPosSeen;
    private boolean triedHls;
    private volatile int state = IDLE;
    private volatile int what, extra, width, height;
    private volatile boolean buffering;
    private volatile long pos, dur;
    // ---- stream info (Hold OK → Stream info) ----
    /** Bytes received and distinct frames acquired by the GL renderer. */
    private final java.util.concurrent.atomic.AtomicLong netBytes = new java.util.concurrent.atomic.AtomicLong();
    private final java.util.concurrent.atomic.AtomicLong framesShown = new java.util.concurrent.atomic.AtomicLong();
    private long infoAt, infoBytes, infoFrames;
    private DecoderCounters infoDecoder;
    private int infoDecoderOutput, infoDecoderDrops;
    private volatile long bitrateBps, fpsMilli;
    private volatile String videoDecoder = "", audioDecoderName = "";
    private volatile String infoJoined = "";
    private final TransferListener meter = new TransferListener() {
        @Override
        public void onTransferInitializing(DataSource source, DataSpec spec, boolean isNetwork) {
        }

        @Override
        public void onTransferStart(DataSource source, DataSpec spec, boolean isNetwork) {
        }

        @Override
        public void onBytesTransferred(DataSource source, DataSpec spec, boolean isNetwork, int bytes) {
            if (isNetwork) {
                netBytes.addAndGet(bytes);
            }
        }

        @Override
        public void onTransferEnd(DataSource source, DataSpec spec, boolean isNetwork) {
        }
    };
    private final AnalyticsListener decoders = new AnalyticsListener() {
        @Override
        public void onVideoDecoderInitialized(EventTime t, String name, long initializedTimestampMs, long initializationDurationMs) {
            videoDecoder = name;
        }

        @Override
        public void onAudioDecoderInitialized(EventTime t, String name, long initializedTimestampMs, long initializationDurationMs) {
            audioDecoderName = name;
        }
    };

    /** Reconnect attempts since the last picture; shown as "Reconnecting" while above 0. */
    private volatile int retries;
    private final Runnable reconnect = new Runnable() {
        @Override
        public void run() {
            if (url != null && state == LOADING && retries > 0) {
                start(triedHls);
            }
        }
    };

    /**
     * @param context the app (used to open streams and to hear about the app going to the background)
     * @param screen  the on-screen Activity if known (used to keep the TV awake while watching)
     */
    public VideoPlayer(int textureName, Context context, Object screen) {
        this.context = context.getApplicationContext();
        this.activity = screen instanceof Activity ? (Activity) screen : null;
        if (this.activity != null) {
            modeActivity = this.activity;
        }
        texture = new SurfaceTexture(textureName);
        frameTimestampNs = texture.getTimestamp();
        surface = new Surface(texture);
        android.opengl.Matrix.setIdentityM(matrix, 0);
        if (this.context instanceof Application) {
            ((Application) this.context).registerActivityLifecycleCallbacks(this);
        }
    }

    // ---- called by Rust (GL thread): hand over to the main thread ----

    /** Start a stream at `startMs` (0 from the beginning). Returns at once; the engine connects in the background. */
    public void open(final String url, final String userAgent, final long startMs) {
        firstFrameRendered = false;
        frameLatched = false;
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
                detectAccessUnits = false;
                retries = 0;
                main.removeCallbacks(reconnect);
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
                ui.removeCallbacks(resetMode);
                ui.postDelayed(resetMode, MODE_RESET_DELAY_MS);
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

    /** Sound sync for this pane, in milliseconds. Positive plays the sound later. Read on the next frame. */
    public void setOffsetMs(int offsetMs) {
        offsetUs = offsetMs * 1000L;
        offsetSet = true;
    }

    /** 0 = mute, 1 = full. Other panes of multi-view stay quiet. */
    public void setVolume(final float volume) {
        final float v = Math.max(0f, Math.min(1f, volume));
        this.volume = v;
        main.post(new Runnable() {
            @Override
            public void run() {
                if (exo != null) {
                    exo.setVolume(v);
                }
            }
        });
    }

    /** Sound tracks of the current stream, or an empty string before any are known. */
    public String audioTracks() {
        return audioJoined;
    }

    /** Subtitle tracks, one per line. A leading "1\t" marks the one that is showing. */
    public String textTracks() {
        return textJoined;
    }

    /** Subtitle text to show now, lines separated by \n. Empty when there is none. */
    public String subtitles() {
        return subtitleNow;
    }

    /** Pick a subtitle track (index in {@link #textTracks()}), or -1 for no subtitles. */
    public void selectText(final int flat) {
        main.post(new Runnable() {
            @Override
            public void run() {
                if (exo == null || selector == null) {
                    return;
                }
                if (flat < 0) {
                    textOn = false;
                    subtitleNow = "";
                    selector.setParameters(selector.buildUponParameters()
                            .clearOverridesOfType(C.TRACK_TYPE_TEXT)
                            .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
                            .build());
                    return;
                }
                int n = 0;
                Tracks tracks = exo.getCurrentTracks();
                for (int g = 0; g < tracks.getGroups().size(); g++) {
                    Tracks.Group group = tracks.getGroups().get(g);
                    if (group.getType() != C.TRACK_TYPE_TEXT) {
                        continue;
                    }
                    for (int i = 0; i < group.length; i++) {
                        if (!group.isTrackSupported(i)) {
                            continue;
                        }
                        if (n == flat) {
                            textOn = true;
                            textLanguage = group.getTrackFormat(i).language;
                            selector.setParameters(selector.buildUponParameters()
                                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                                    .setPreferredTextLanguage(textLanguage)
                                    .setOverrideForType(new TrackSelectionOverride(group.getMediaTrackGroup(), i))
                                    .build());
                            return;
                        }
                        n++;
                    }
                }
            }
        });
    }

    @Override
    public void onTracksChanged(Tracks tracks) {
        refreshAudio();
        textJoined = trackList(C.TRACK_TYPE_TEXT);
    }

    @Override
    public void onCues(CueGroup cueGroup) {
        StringBuilder b = new StringBuilder();
        for (Cue c : cueGroup.cues) {
            if (c.text == null) {
                continue; // picture subtitles (DVB, PGS) aren't drawn yet
            }
            String s = c.text.toString().trim();
            if (s.isEmpty()) {
                continue;
            }
            if (b.length() > 0) {
                b.append('\n');
            }
            b.append(s);
        }
        subtitleNow = b.toString();
    }

    /**
     * What is playing, for the stream-info panel: one "key\tvalue" per line, refreshed once a
     * second. Keys: size, fps, codec, hdr, audio, kbps, buffer_ms, dropped, shown, vdec, adec.
     */
    public String streamInfo() {
        return infoJoined;
    }

    /**
     * Pick a sound track. `flat` is the index in {@link #audioTracks()} (supported tracks only),
     * or -1 to let the player choose.
     */
    public void selectAudio(final int flat) {
        main.post(new Runnable() {
            @Override
            public void run() {
                if (exo == null || selector == null) {
                    return;
                }
                if (flat < 0) {
                    selector.setParameters(selector.buildUponParameters().clearOverridesOfType(C.TRACK_TYPE_AUDIO).build());
                    return;
                }
                int n = 0;
                Tracks tracks = exo.getCurrentTracks();
                for (int g = 0; g < tracks.getGroups().size(); g++) {
                    Tracks.Group group = tracks.getGroups().get(g);
                    if (group.getType() != C.TRACK_TYPE_AUDIO) {
                        continue;
                    }
                    for (int i = 0; i < group.length; i++) {
                        if (!group.isTrackSupported(i)) {
                            continue;
                        }
                        if (n == flat) {
                            selector.setParameters(selector.buildUponParameters()
                                    .setOverrideForType(new TrackSelectionOverride(group.getMediaTrackGroup(), i))
                                    .build());
                            return;
                        }
                        n++;
                    }
                }
            }
        });
    }

    /** Shrink the app to a corner. False when this television has no picture-in-picture. */
    public boolean enterPip() {
        // Rust calls this on the UI thread. Waiting for main from there blocks the very
        // thread the posted call needs, stalling the picture for a second and always failing.
        if (Looper.myLooper() == Looper.getMainLooper()) {
            return enterPipOnMain();
        }
        final boolean[] ok = new boolean[] {false};
        final CountDownLatch latch = new CountDownLatch(1);
        main.post(new Runnable() {
            @Override
            public void run() {
                ok[0] = enterPipOnMain();
                latch.countDown();
            }
        });
        try {
            latch.await(1, TimeUnit.SECONDS);
        } catch (InterruptedException ignored) {
        }
        return ok[0];
    }

    public boolean inPip() {
        return pip;
    }

    private boolean enterPipOnMain() {
        Activity a = activity;
        if (a == null || Build.VERSION.SDK_INT < 26) {
            return false;
        }
        if (!a.getPackageManager().hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) {
            return false;
        }
        try {
            keepForPip = true;
            PictureInPictureParams params = new PictureInPictureParams.Builder().setAspectRatio(new Rational(16, 9)).build();
            boolean entered = a.enterPictureInPictureMode(params);
            if (!entered) {
                keepForPip = false;
            }
            pip = entered;
            return entered;
        } catch (IllegalStateException e) {
            keepForPip = false;
            return false;
        }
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
        return new int[] {state, what, extra, width, height, buffering ? 1 : 0, (int) Math.min(pos, Integer.MAX_VALUE), (int) Math.min(dur, Integer.MAX_VALUE), retries, firstFrameRendered && frameLatched ? 1 : 0};
    }

    /**
     * Latch the newest frame into the texture (call on the GL thread) and return its UV matrix.
     * SurfaceTexture picks the most recent image itself. Poll on every render so a delayed
     * listener callback cannot leave the decoder waiting on the texture's buffer queue.
     */
    public float[] frame() {
        texture.updateTexImage();
        long timestampNs = texture.getTimestamp();
        if (timestampNs != frameTimestampNs) {
            frameTimestampNs = timestampNs;
            texture.getTransformMatrix(matrix);
            frameLatched = true;
            framesShown.incrementAndGet();
        }
        return firstFrameRendered && frameLatched ? matrix : null;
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
                ui.removeCallbacks(resetMode);
                ui.postDelayed(resetMode, MODE_RESET_DELAY_MS);
            }
        });
    }

    // ---- main thread ----

    private void start(boolean asHls) {
        releasePlayer();
        lastAsHls = asHls;
        speedNow = 1f;
        state = LOADING;
        buffering = true;
        openedAt = SystemClock.elapsedRealtime();
        lastProgressMs = openedAt;
        lastFramesSeen = framesShown.get();
        lastPosSeen = 0;
        lastPaceMs = 0;
        lastPtsUs = Long.MIN_VALUE;
        ptsGapCount = 0;
        rateMeasured = false;
        boolean film = isFilm(url);
        HttpDataSource.Factory http = new DefaultHttpDataSource.Factory()
                .setUserAgent(userAgent != null && !userAgent.isEmpty() ? userAgent : "Lumen TV")
                .setConnectTimeoutMs(CONNECT_TIMEOUT_MS)
                .setReadTimeoutMs(READ_TIMEOUT_MS)
                .setAllowCrossProtocolRedirects(true)
                .setKeepPostFor302Redirects(true)
                .setTransferListener(meter);
        // Live MPEG-TS from IPTV panels often starts mid-picture and marks keyframes loosely.
        // One programme per channel, and a longer search for the clock, so timestamps do not jump.
        DefaultExtractorsFactory extractors = new DefaultExtractorsFactory()
                // Pictures are split where the stream's access unit delimiters say (DVB requires
                // them). Guessing the split from slice headers (FLAG_DETECT_ACCESS_UNITS) cut each
                // multi-slice picture from Sky channels in two; the TV's decoder then fell to ~46
                // pictures a second on 50 fps channels and four in five were dropped as late.
                // A stream without delimiters shows no picture, and is reopened with guessing on.
                .setTsExtractorFlags(DefaultTsPayloadReaderFactory.FLAG_ALLOW_NON_IDR_KEYFRAMES
                        | (detectAccessUnits ? DefaultTsPayloadReaderFactory.FLAG_DETECT_ACCESS_UNITS : 0)
                        | DefaultTsPayloadReaderFactory.FLAG_ENABLE_HDMV_DTS_AUDIO_STREAMS)
                .setTsExtractorMode(film ? TsExtractor.MODE_MULTI_PMT : TsExtractor.MODE_SINGLE_PMT)
                .setTsExtractorTimestampSearchBytes(TsExtractor.TS_PACKET_SIZE * 2500)
                .setConstantBitrateSeekingEnabled(film);
        DataSource.Factory sources = new DataSource.Factory() {
            @Override
            public DataSource createDataSource() {
                DataSource httpSource = new DefaultDataSource.Factory(context, http).createDataSource();
                return new SchemeSource(context, httpSource);
            }
        };
        DefaultMediaSourceFactory media = new DefaultMediaSourceFactory(sources, extractors)
                .setLiveTargetOffsetMs(12_000)
                .setLiveMinOffsetMs(3_000)
                .setLiveMaxOffsetMs(30_000)
                .setLiveMinSpeed(0.97f)
                .setLiveMaxSpeed(1.04f)
                .setLoadErrorHandlingPolicy(new Retry());
        // The TV's own chips decode the picture. Software video decoders are skipped: on a 32-bit
        // television they play, but they stutter. FFmpeg still covers sound the chip cannot do,
        // unless Settings asks for the device only or for FFmpeg first.
        int ext = audioDecoder == 1
                ? DefaultRenderersFactory.EXTENSION_RENDERER_MODE_OFF
                : audioDecoder == 2
                ? DefaultRenderersFactory.EXTENSION_RENDERER_MODE_PREFER
                : DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON;
        // A value Rust already wrote (before this posted start runs) must win over the shared default.
        if (!offsetSet) {
            offsetUs = audioOffsetUs;
        }
        DefaultRenderersFactory renderers = new Factory(context)
                .setEnableDecoderFallback(true)
                .setExtensionRendererMode(ext)
                .setMediaCodecSelector(new HardwareVideo())
                .forceEnableMediaCodecAsynchronousQueueing()
                .setEnableAudioTrackPlaybackParams(true);
        DefaultLoadControl load = new DefaultLoadControl.Builder()
                .setAllocator(new androidx.media3.exoplayer.upstream.DefaultAllocator(true, 65_536))
                .setBufferDurationsMs(
                        film ? FILM_MIN_MS : LIVE_MIN_MS,
                        film ? FILM_MAX_MS : LIVE_MAX_MS,
                        film ? FILM_START_MS : LIVE_START_MS,
                        film ? FILM_RESTART_MS : LIVE_RESTART_MS)
                .setPrioritizeTimeOverSizeThresholds(true)
                .setTargetBufferBytes(TARGET_BYTES)
                .setBackBuffer(film ? 20_000 : 0, true)
                .build();
        ExoPlayer p = new ExoPlayer.Builder(context, renderers)
                .setMediaSourceFactory(media)
                .setLoadControl(load)
                .setTrackSelector(tracks())
                .setBandwidthMeter(bandwidth(context))
                .setLooper(Looper.getMainLooper())
                .setWakeMode(C.WAKE_MODE_NETWORK)
                .setVideoChangeFrameRateStrategy(C.VIDEO_CHANGE_FRAME_RATE_STRATEGY_ONLY_IF_SEAMLESS)
                .build();
        exo = p;
        p.setAudioAttributes(new AudioAttributes.Builder()
                .setUsage(C.USAGE_MEDIA)
                .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
                .build(), true);
        if (!film) {
            p.setSeekParameters(SeekParameters.CLOSEST_SYNC);
        }
        p.setVideoSurface(surface);
        p.addListener(this);
        p.addAnalyticsListener(decoders);
        videoDecoder = audioDecoderName = "";
        infoJoined = "";
        infoAt = 0;
        infoDecoder = null;
        bitrateBps = fpsMilli = 0;
        MediaItem.Builder item = new MediaItem.Builder().setUri(url);
        String mime = asHls ? MimeTypes.APPLICATION_M3U8 : mimeFor(url);
        if (mime != null) {
            item.setMimeType(mime);
        }
        p.setMediaItem(item.build());
        p.setPlayWhenReady(true);
        p.setVolume(volume);
        // Seek before prepare so a resumed film starts there, instead of flashing the opening.
        if (startMs > 0) {
            p.seekTo(startMs);
        }
        p.prepare();
        keepScreenOn(true);
        main.removeCallbacks(tick);
        main.post(tick);
    }

    /** Measured link speed. Kept across channel changes, and not reset when the network type flaps. */
    private static DefaultBandwidthMeter bandwidth(Context context) {
        DefaultBandwidthMeter meter = bandwidth;
        if (meter == null) {
            synchronized (VideoPlayer.class) {
                meter = bandwidth;
                if (meter == null) {
                    meter = new DefaultBandwidthMeter.Builder(context.getApplicationContext())
                            .setInitialBitrateEstimate(INITIAL_BITRATE)
                            .setResetOnNetworkTypeChange(false)
                            .build();
                    bandwidth = meter;
                }
            }
        }
        return meter;
    }

    /**
     * Highest picture and sound the television can actually play. The size cap is the screen, not a
     * fixed SD limit. A weak link can still step down: locking the top rung would bring the stalls back.
     */
    private DefaultTrackSelector tracks() {
        AdaptiveTrackSelection.Factory adaptive = new AdaptiveTrackSelection.Factory(
                QUALITY_UP_MS, QUALITY_DOWN_MS, QUALITY_KEEP_MS, BANDWIDTH_FRACTION);
        DefaultTrackSelector selector = new DefaultTrackSelector(context, adaptive);
        this.selector = selector;
        selector.setParameters(selector.buildUponParameters()
                .clearVideoSizeConstraints()
                .setMaxVideoBitrate(Integer.MAX_VALUE)
                .setMaxVideoFrameRate(Integer.MAX_VALUE)
                .setViewportSizeToPhysicalDisplaySize(context, true)
                .setAllowVideoMixedMimeTypeAdaptiveness(true)
                .setAllowVideoNonSeamlessAdaptiveness(true)
                .setAllowVideoMixedDecoderSupportAdaptiveness(true)
                .setForceHighestSupportedBitrate(false)
                .setForceLowestBitrate(false)
                .setMaxAudioBitrate(Integer.MAX_VALUE)
                .setConstrainAudioChannelCountToDeviceCapabilities(false)
                .setAllowAudioMixedMimeTypeAdaptiveness(true)
                .setAllowAudioMixedSampleRateAdaptiveness(true)
                .setAllowAudioMixedChannelCountAdaptiveness(true)
                .setAllowAudioMixedDecoderSupportAdaptiveness(true)
                .build());
        // Subtitles follow the last choice: off, or on in the language picked.
        selector.setParameters(selector.buildUponParameters()
                .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, !textOn)
                .setPreferredTextLanguage(textOn ? textLanguage : null)
                .setSelectUndeterminedTextLanguage(true)
                .build());
        return selector;
    }

    /** Films, episodes and recordings (Xtream /movie/ and /series/ addresses, or plain video files). */
    static boolean isFilm(String url) {
        String u = url.toLowerCase();
        int q = u.indexOf('?');
        String path = q >= 0 ? u.substring(0, q) : u;
        return path.contains("/movie/") || path.contains("/series/") || path.startsWith("file:") || path.startsWith("/")
                || path.endsWith(".mp4") || path.endsWith(".mkv") || path.endsWith(".avi") || path.endsWith(".mov");
    }

    /** Container when the address says so. Null lets the engine sniff (Xtream live URLs have no suffix). */
    static String mimeFor(String url) {
        String u = url.toLowerCase();
        String scheme = "";
        int sep = u.indexOf("://");
        if (sep > 0) {
            scheme = u.substring(0, sep);
        }
        if ("rtsp".equals(scheme) || "rtsps".equals(scheme)) {
            return MimeTypes.APPLICATION_RTSP;
        }
        if ("udp".equals(scheme) || "rtp".equals(scheme)) {
            return MimeTypes.VIDEO_MP2T;
        }
        int q = u.indexOf('?');
        String path = q >= 0 ? u.substring(0, q) : u;
        int h = path.indexOf('#');
        if (h >= 0) {
            path = path.substring(0, h);
        }
        if (path.endsWith(".m3u8") || path.contains("/hls/")) {
            return MimeTypes.APPLICATION_M3U8;
        }
        if (path.endsWith(".mpd")) {
            return MimeTypes.APPLICATION_MPD;
        }
        if (path.endsWith(".ism") || path.endsWith(".isml") || path.contains(".ism/manifest")) {
            return MimeTypes.APPLICATION_SS;
        }
        if (path.endsWith(".ts") || path.endsWith(".m2ts") || path.endsWith(".mts")) {
            return MimeTypes.VIDEO_MP2T;
        }
        if (path.endsWith(".mp4") || path.endsWith(".m4v") || path.endsWith(".mov")) {
            return MimeTypes.VIDEO_MP4;
        }
        if (path.endsWith(".mkv")) {
            return MimeTypes.VIDEO_MATROSKA;
        }
        if (path.endsWith(".webm")) {
            return MimeTypes.VIDEO_WEBM;
        }
        if (path.endsWith(".avi")) {
            return MimeTypes.VIDEO_AVI;
        }
        if (path.endsWith(".flv")) {
            return MimeTypes.VIDEO_FLV;
        }
        if (path.endsWith(".mp3")) {
            return MimeTypes.AUDIO_MPEG;
        }
        if (path.endsWith(".aac")) {
            return MimeTypes.AUDIO_AAC;
        }
        if (path.endsWith(".m4a")) {
            return MimeTypes.AUDIO_MP4;
        }
        if (path.endsWith(".ogg") || path.endsWith(".opus")) {
            return MimeTypes.AUDIO_OGG;
        }
        if (path.endsWith(".flac")) {
            return MimeTypes.AUDIO_FLAC;
        }
        if (path.endsWith(".ac3")) {
            return MimeTypes.AUDIO_AC3;
        }
        if (path.endsWith(".ec3") || path.endsWith(".eac3")) {
            return MimeTypes.AUDIO_E_AC3;
        }
        return null;
    }

    private void releasePlayer() {
        firstFrameRendered = false;
        frameLatched = false;
        subtitleNow = "";
        textJoined = "";
        main.removeCallbacks(tick);
        main.removeCallbacks(reconnect);
        if (exo != null) {
            ExoPlayer p = exo;
            exo = null;
            p.removeListener(this);
            p.release();
        }
    }

    /** Position for the progress bar, and the live cushion, refreshed 4 times a second. */
    private final Runnable tick = new Runnable() {
        @Override
        public void run() {
            if (exo != null) {
                update();
                pace();
                noPictureFallback();
                stallWatchdog();
                if (exo != null) {
                    main.postDelayed(this, 250);
                }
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
            // A live stream has no end: the server closed it. Open it again.
            if (retryLive()) {
                return;
            }
            state = ENDED;
        } else if (ps == Player.STATE_READY || (ps == Player.STATE_BUFFERING && state != LOADING)) {
            state = p.getPlayWhenReady() ? PLAYING : PAUSED;
        }
        buffering = ps == Player.STATE_BUFFERING;
        refreshAudio();
        textJoined = trackList(C.TRACK_TYPE_TEXT);
        refreshInfo(p);
    }

    /** Supported tracks of one type, one per line: "1\t" or "0\t" (selected), then a name. */
    private String trackList(int type) {
        ExoPlayer p = exo;
        if (p == null) {
            return "";
        }
        StringBuilder b = new StringBuilder();
        Tracks tracks = p.getCurrentTracks();
        for (int g = 0; g < tracks.getGroups().size(); g++) {
            Tracks.Group group = tracks.getGroups().get(g);
            if (group.getType() != type) {
                continue;
            }
            for (int i = 0; i < group.length; i++) {
                if (!group.isTrackSupported(i)) {
                    continue;
                }
                Format f = group.getTrackFormat(i);
                String label = f.label != null && !f.label.isEmpty() ? f.label
                        : f.language != null && !f.language.isEmpty() ? new java.util.Locale(f.language).getDisplayLanguage(java.util.Locale.UK)
                        : "Subtitles " + (b.length() == 0 ? 1 : b.toString().split("\n").length + 1);
                if ((f.roleFlags & C.ROLE_FLAG_DESCRIBES_MUSIC_AND_SOUND) != 0 || (f.selectionFlags & C.SELECTION_FLAG_FORCED) != 0) {
                    label += (f.selectionFlags & C.SELECTION_FLAG_FORCED) != 0 ? " (forced)" : " (SDH)";
                }
                if (b.length() > 0) {
                    b.append('\n');
                }
                b.append(group.isTrackSelected(i) ? '1' : '0').append('\t').append(label);
            }
        }
        return b.toString();
    }

    /** Names of the sound tracks, one per line. A leading "1\t" marks the one that is playing. */
    private void refreshAudio() {
        ExoPlayer p = exo;
        if (p == null) {
            audioJoined = "";
            return;
        }
        StringBuilder b = new StringBuilder();
        Tracks tracks = p.getCurrentTracks();
        for (int g = 0; g < tracks.getGroups().size(); g++) {
            Tracks.Group group = tracks.getGroups().get(g);
            if (group.getType() != C.TRACK_TYPE_AUDIO) {
                continue;
            }
            for (int i = 0; i < group.length; i++) {
                if (!group.isTrackSupported(i)) {
                    continue;
                }
                Format f = group.getTrackFormat(i);
                String label = f.label != null && !f.label.isEmpty() ? f.label : (f.language != null && !f.language.isEmpty() ? f.language : "Audio");
                String mime = f.sampleMimeType != null ? f.sampleMimeType.replace("audio/", "") : "";
                if (b.length() > 0) {
                    b.append('\n');
                }
                b.append(group.isTrackSelected(i) ? '1' : '0').append('\t').append(label);
                if (!mime.isEmpty()) {
                    b.append(" · ").append(mime);
                }
                if (f.channelCount > 0) {
                    b.append(" · ").append(f.channelCount).append(" ch");
                }
            }
        }
        audioJoined = b.toString();
    }

    /** Rates over the last second, then the text for {@link #streamInfo()}. */
    private void refreshInfo(ExoPlayer p) {
        long now = SystemClock.elapsedRealtime();
        long bytes = netBytes.get(), frames = framesShown.get();
        DecoderCounters dc = p.getVideoDecoderCounters();
        if (infoAt == 0) {
            infoAt = now;
            infoBytes = bytes;
            infoFrames = frames;
            rememberDecoderCounters(dc);
            return;
        }
        long dt = now - infoAt;
        if (dt < 1000) {
            return;
        }
        bitrateBps = (bytes - infoBytes) * 8_000 / dt;
        fpsMilli = (frames - infoFrames) * 1_000_000 / dt;
        infoAt = now;
        infoBytes = bytes;
        infoFrames = frames;
        StringBuilder b = new StringBuilder();
        Format v = p.getVideoFormat();
        if (v != null) {
            line(b, "size", v.width + "x" + v.height);
            line(b, "codec", codecName(v.sampleMimeType, v.codecs));
            if (v.frameRate > 0) {
                line(b, "nominal_fps", String.valueOf(v.frameRate));
            }
            ColorInfo c = v.colorInfo;
            if (c != null && c.colorTransfer == C.COLOR_TRANSFER_ST2084) {
                line(b, "hdr", "HDR10");
            } else if (c != null && c.colorTransfer == C.COLOR_TRANSFER_HLG) {
                line(b, "hdr", "HLG");
            } else {
                line(b, "hdr", "SDR");
            }
        }
        line(b, "fps", String.valueOf(fpsMilli / 1000.0));
        Format a = p.getAudioFormat();
        if (a != null) {
            String ch = a.channelCount == 6 ? "5.1" : a.channelCount == 8 ? "7.1" : a.channelCount == 2 ? "Stereo" : a.channelCount == 1 ? "Mono" : (a.channelCount > 0 ? a.channelCount + " ch" : "");
            String rate = a.sampleRate > 0 ? (a.sampleRate / 1000) + " kHz" : "";
            line(b, "audio", join(codecName(a.sampleMimeType, a.codecs), ch, rate));
        }
        line(b, "kbps", String.valueOf(bitrateBps / 1000));
        line(b, "buffer_ms", String.valueOf(Math.max(0, p.getTotalBufferedDuration())));
        if (dc != null) {
            dc.ensureUpdated();
            int outputCount = dc.renderedOutputBufferCount;
            int dropCount = dc.droppedBufferCount;
            if (dc == infoDecoder) {
                long output = (long) outputCount - infoDecoderOutput;
                long drops = (long) dropCount - infoDecoderDrops;
                if (output >= 0 && drops >= 0) {
                    line(b, "decoder_fps", String.valueOf(output * 1000.0 / dt));
                    line(b, "dropped", String.valueOf(drops));
                    line(b, "shown", String.valueOf(output));
                }
            }
            infoDecoderOutput = outputCount;
            infoDecoderDrops = dropCount;
        }
        infoDecoder = dc;
        line(b, "vdec", videoDecoder);
        line(b, "adec", audioDecoderName);
        infoJoined = b.toString();
    }

    private void rememberDecoderCounters(DecoderCounters dc) {
        infoDecoder = dc;
        if (dc != null) {
            dc.ensureUpdated();
            infoDecoderOutput = dc.renderedOutputBufferCount;
            infoDecoderDrops = dc.droppedBufferCount;
        }
    }

    private static void line(StringBuilder b, String k, String v) {
        if (v == null || v.isEmpty()) {
            return;
        }
        b.append(k).append('\t').append(v.replace('\n', ' ').replace('\t', ' ')).append('\n');
    }

    private static String join(String... parts) {
        StringBuilder b = new StringBuilder();
        for (String s : parts) {
            if (s != null && !s.isEmpty()) {
                if (b.length() > 0) {
                    b.append(" · ");
                }
                b.append(s);
            }
        }
        return b.toString();
    }

    /** "video/avc" + "avc1.640028" → "H.264 High"; unknown types keep their short name. */
    static String codecName(String mime, String codecs) {
        if (mime == null) {
            return "";
        }
        String c = codecs == null ? "" : codecs;
        switch (mime) {
            case MimeTypes.VIDEO_H264:
                return c.startsWith("avc1.6400") ? "H.264 High" : c.startsWith("avc1.4d") ? "H.264 Main" : "H.264";
            case MimeTypes.VIDEO_H265:
                return c.contains(".2.") ? "HEVC Main 10" : "HEVC";
            case MimeTypes.VIDEO_VP9:
                return "VP9";
            case MimeTypes.VIDEO_AV1:
                return "AV1";
            case MimeTypes.VIDEO_MPEG2:
                return "MPEG-2";
            case MimeTypes.AUDIO_AAC:
                return "AAC";
            case MimeTypes.AUDIO_AC3:
                return "AC-3";
            case MimeTypes.AUDIO_E_AC3:
            case MimeTypes.AUDIO_E_AC3_JOC:
                return "E-AC-3";
            case MimeTypes.AUDIO_MPEG:
            case MimeTypes.AUDIO_MPEG_L2:
                return "MPEG audio";
            case MimeTypes.AUDIO_DTS:
                return "DTS";
            case MimeTypes.AUDIO_OPUS:
                return "Opus";
            default:
                int slash = mime.indexOf('/');
                return slash >= 0 ? mime.substring(slash + 1).toUpperCase() : mime;
        }
    }

    /**
     * The stream has a picture format but no picture has been shown 6 s after opening: it may
     * lack access unit delimiters, so open it again once with the split worked out from slices.
     */
    private void noPictureFallback() {
        ExoPlayer p = exo;
        if (p == null || detectAccessUnits || firstFrameRendered || state == ERROR || !p.getPlayWhenReady()) {
            return;
        }
        if (SystemClock.elapsedRealtime() - openedAt < NO_PICTURE_MS || p.getVideoFormat() == null) {
            return;
        }
        android.util.Log.i("LumenTV", "no picture yet: reopening with access unit detection");
        detectAccessUnits = true;
        start(lastAsHls);
    }

    /**
     * A live channel that stops delivering pictures (the provider stalls but keeps the connection
     * open) would otherwise sit on a frozen frame indefinitely: reconnect it instead.
     */
    private void stallWatchdog() {
        ExoPlayer p = exo;
        long now = SystemClock.elapsedRealtime();
        long frames = framesShown.get();
        // Progress is a new frame on screen or the playback clock moving on (the latter also
        // covers a picture that is playing but not being drawn).
        long position = p != null ? p.getCurrentPosition() : 0;
        if (frames != lastFramesSeen || Math.abs(position - lastPosSeen) > 500) {
            lastFramesSeen = frames;
            lastPosSeen = position;
            lastProgressMs = now;
            return;
        }
        if (p == null || !firstFrameRendered || state == ERROR || !p.getPlayWhenReady() || p.getVideoFormat() == null) {
            lastProgressMs = now;
            return;
        }
        if (now - lastProgressMs < STALL_RECONNECT_MS) {
            return;
        }
        lastProgressMs = now;
        android.util.Log.i("LumenTV", "picture stalled for " + STALL_RECONNECT_MS + " ms: reconnecting");
        retryLive();
    }

    /** Refill a thin raw-live cushion by drifting the speed, instead of stopping to buffer. */
    private void pace() {
        ExoPlayer p = exo;
        if (p == null || isFilm(url) || p.isCurrentMediaItemLive() || !p.isPlaying()) {
            return;
        }
        long now = SystemClock.elapsedRealtime();
        if (now - openedAt < PACE_AFTER_MS || now - lastPaceMs < PACE_EVERY_MS) {
            return;
        }
        long buffered = p.getTotalBufferedDuration();
        float cur = p.getPlaybackParameters().speed;
        // Wide bands, so the speed does not flip back and forth around one threshold.
        float want = cur;
        if (buffered < 2_000) {
            want = PACE_SLOW;
        } else if (buffered > 6_000 && cur < 1f) {
            want = 1f;
        } else if (buffered > 18_000) {
            want = PACE_FAST;
        } else if (buffered < 12_000 && cur > 1f) {
            want = 1f;
        }
        if (Math.abs(cur - want) < 0.005f) {
            return;
        }
        lastPaceMs = now;
        speedNow = want;
        p.setPlaybackParameters(new PlaybackParameters(want));
    }

    // ---- frame-rate matching ----

    // Gaps between the first frames' timestamps. IPTV streams often don't state their frame
    // rate, so it is measured. Written on the playback thread only.
    private long lastPtsUs = Long.MIN_VALUE;
    private final long[] ptsGaps = new long[30];
    private int ptsGapCount;
    private volatile boolean rateMeasured;

    /** Each decoded frame's timestamp, from the video renderer (playback thread). */
    void notePts(long ptsUs) {
        if (rateMeasured || !matchFrameRate || ptsUs == lastPtsUs) {
            return;
        }
        long last = lastPtsUs;
        lastPtsUs = ptsUs;
        if (last == Long.MIN_VALUE) {
            return;
        }
        long gap = ptsUs - last;
        if (gap <= 0 || gap > 200_000) {
            return;
        }
        ptsGaps[ptsGapCount++] = gap;
        if (ptsGapCount < ptsGaps.length) {
            return;
        }
        rateMeasured = true;
        long[] g = ptsGaps.clone();
        java.util.Arrays.sort(g);
        final float fps = 1_000_000f / g[g.length / 2];
        ui.post(new Runnable() {
            @Override
            public void run() {
                matchRate(fps);
            }
        });
    }

    /**
     * Ask for the display mode at the current resolution whose refresh rate is a whole multiple
     * of the stream's (25 fps → 50 Hz, 23.976 → 23.976 or 47.95 Hz, 29.97 → 59.94 Hz). Each video
     * frame then stays on screen for the same time, so motion doesn't judder. Main thread.
     */
    private static void matchRate(float fps) {
        Activity a = modeActivity;
        if (!matchFrameRate || a == null || fps < 10 || fps > 121 || Build.VERSION.SDK_INT < 23) {
            return;
        }
        ui.removeCallbacks(resetMode);
        try {
            android.view.Display d = a.getWindowManager().getDefaultDisplay();
            android.view.Display.Mode cur = d.getMode();
            if (rateFits(cur.getRefreshRate(), fps) >= 0) {
                return;
            }
            android.view.Display.Mode best = null;
            double bestErr = 1;
            for (android.view.Display.Mode m : d.getSupportedModes()) {
                if (m.getPhysicalWidth() != cur.getPhysicalWidth() || m.getPhysicalHeight() != cur.getPhysicalHeight()) {
                    continue;
                }
                double err = rateFits(m.getRefreshRate(), fps);
                if (err >= 0 && (best == null || err < bestErr - 1e-5
                        || (Math.abs(err - bestErr) <= 1e-5 && m.getRefreshRate() < best.getRefreshRate()))) {
                    best = m;
                    bestErr = err;
                }
            }
            if (best != null) {
                setDisplayMode(best.getModeId());
            }
        } catch (RuntimeException ignored) {
            // Some TVs refuse mode changes. Playback carries on at the current rate.
        }
    }

    /** How far `hz` is from a whole multiple (1×–4×) of `fps`, relative; -1 if not close enough. */
    private static double rateFits(float hz, float fps) {
        double ratio = hz / fps;
        long k = Math.round(ratio);
        if (k < 1 || k > 4) {
            return -1;
        }
        double err = Math.abs(ratio - k) / k;
        return err <= 0.0025 ? err : -1;
    }

    /** 0 gives the TV back its own choice. Main thread. */
    private static void setDisplayMode(int modeId) {
        Activity a = modeActivity;
        if (a == null || Build.VERSION.SDK_INT < 23) {
            return;
        }
        try {
            WindowManager.LayoutParams lp = a.getWindow().getAttributes();
            if (lp.preferredDisplayModeId != modeId) {
                lp.preferredDisplayModeId = modeId;
                a.getWindow().setAttributes(lp);
            }
        } catch (RuntimeException ignored) {
            // Window gone: nothing to change.
        }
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
            texture.setDefaultBufferSize(v.width, v.height);
        }
    }

    /**
     * Schedule the next reconnect of a live stream. False for films and catch-up (they have a
     * length) and once the attempts are used up, so the caller shows the end or the error.
     */
    private boolean retryLive() {
        if (url == null || isFilm(url) || dur > 0 || retries >= RETRY_MS.length) {
            return false;
        }
        long wait = RETRY_MS[retries++];
        releasePlayer();
        state = LOADING;
        buffering = true;
        what = extra = 0;
        main.postDelayed(reconnect, wait);
        return true;
    }

    /** Network trouble worth another try; not "removed" (404), not a format the TV cannot play. */
    private static boolean retryable(PlaybackException e, int http) {
        switch (e.errorCode) {
            case PlaybackException.ERROR_CODE_IO_UNSPECIFIED:
            case PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED:
            case PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT:
            case PlaybackException.ERROR_CODE_TIMEOUT:
            case PlaybackException.ERROR_CODE_UNSPECIFIED:
                return true;
            case PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS:
                return http >= 500 || http == 403 || http == 429 || http == 458;
            default:
                return false;
        }
    }

    @Override
    public void onRenderedFirstFrame() {
        firstFrameRendered = true;
        retries = 0;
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
        if (retryable(e, code) && retryLive()) {
            return;
        }
        what = e.errorCode;
        extra = code;
        buffering = false;
        state = ERROR;
        keepScreenOn(false);
    }

    // ---- app sent to the background (Home button): stop, so sound does not carry on ----
    // Only when the app is no longer visible (stopped). A pause alone is the Assistant / voice
    // overlay, the quick settings panel, the install prompt or picture-in-picture: the picture is
    // still on screen and keeps playing.

    @Override
    public void onActivityPaused(Activity a) {
        if (keepForPip || (Build.VERSION.SDK_INT >= 26 && a.isInPictureInPictureMode())) {
            pip = true;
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
        if (Build.VERSION.SDK_INT < 26 || !a.isInPictureInPictureMode()) {
            keepForPip = false;
            pip = false;
        }
    }

    @Override
    public void onActivityStopped(Activity a) {
        // Still in a picture-in-picture window: keep playing. Closing that window stops it.
        if (Build.VERSION.SDK_INT >= 26 && a.isInPictureInPictureMode()) {
            return;
        }
        if (exo != null || state == LOADING) {
            releasePlayer();
            state = STOPPED_IN_BACKGROUND;
            keepScreenOn(false);
        }
    }

    @Override
    public void onActivitySaveInstanceState(Activity a, Bundle b) {
    }

    @Override
    public void onActivityDestroyed(Activity a) {
    }

    /** Picture: hardware decoders only, unless the television has nothing else. */
    static final class HardwareVideo implements MediaCodecSelector {
        @Override
        public List<MediaCodecInfo> getDecoderInfos(String mime, boolean secure, boolean tunneling)
                throws MediaCodecUtil.DecoderQueryException {
            List<MediaCodecInfo> all = MediaCodecSelector.DEFAULT.getDecoderInfos(mime, secure, tunneling);
            if (mime == null || !mime.startsWith("video/")) {
                return all;
            }
            List<MediaCodecInfo> hw = new ArrayList<MediaCodecInfo>();
            for (int i = 0; i < all.size(); i++) {
                if (all.get(i).hardwareAccelerated) {
                    hw.add(all.get(i));
                }
            }
            return hw.isEmpty() ? all : hw;
        }
    }

    /** A dropped packet is retried a few times, quickly, so a blip does not become an error card. */
    static final class Retry extends DefaultLoadErrorHandlingPolicy {
        Retry() {
            super(8);
        }

        @Override
        public long getRetryDelayMsFor(LoadErrorHandlingPolicy.LoadErrorInfo info) {
            long delay = super.getRetryDelayMsFor(info);
            if (delay == C.TIME_UNSET) {
                return delay;
            }
            return Math.min(delay, 1000L * Math.min(info.errorCount, 5));
        }
    }

    /** HTTP and files go to the engine's source. udp:// and rtp:// are read as MPEG-TS datagrams. */
    static final class SchemeSource implements DataSource {
        private final Context context;
        private final DataSource http;
        private final List<androidx.media3.datasource.TransferListener> listeners = new ArrayList<androidx.media3.datasource.TransferListener>();
        private DataSource active;

        SchemeSource(Context context, DataSource http) {
            this.context = context;
            this.http = http;
        }

        @Override
        public void addTransferListener(androidx.media3.datasource.TransferListener transferListener) {
            http.addTransferListener(transferListener);
            listeners.add(transferListener);
            if (active != null && active != http) {
                active.addTransferListener(transferListener);
            }
        }

        @Override
        public long open(androidx.media3.datasource.DataSpec dataSpec) throws java.io.IOException {
            String scheme = dataSpec.uri.getScheme();
            if ("udp".equalsIgnoreCase(scheme) || "rtp".equalsIgnoreCase(scheme)) {
                UdpDataSource udp = new UdpDataSource(context);
                for (int i = 0; i < listeners.size(); i++) {
                    udp.addTransferListener(listeners.get(i));
                }
                active = udp;
            } else {
                active = http;
            }
            return active.open(dataSpec);
        }

        @Override
        public int read(byte[] buffer, int offset, int length) throws java.io.IOException {
            return active.read(buffer, offset, length);
        }

        @Override
        public Uri getUri() {
            return active != null ? active.getUri() : null;
        }

        @Override
        public void close() throws java.io.IOException {
            if (active != null) {
                active.close();
            }
        }
    }

    /** Hardware video plus the sound path from {@link DefaultRenderersFactory}. Applies this pane's audio offset. */
    final class Factory extends DefaultRenderersFactory {
        Factory(Context context) {
            super(context);
        }

        @Override
        protected void buildVideoRenderers(Context context, int extensionRendererMode, MediaCodecSelector mediaCodecSelector,
                boolean enableDecoderFallback, Handler eventHandler, VideoRendererEventListener eventListener,
                long allowedVideoJoiningTimeMs, ArrayList<Renderer> out) {
            // No software video renderer: those stutter on television chips. Sound extensions stay.
            out.add(new OffsetVideoRenderer(VideoPlayer.this, context, getCodecAdapterFactory(), mediaCodecSelector, allowedVideoJoiningTimeMs,
                    enableDecoderFallback, eventHandler, eventListener, MAX_DROPPED_VIDEO_FRAME_COUNT_TO_NOTIFY));
        }

        @Override
        protected AudioSink buildAudioSink(Context context, boolean enableFloatOutput, boolean enableAudioTrackPlaybackParams) {
            AudioSink sink = super.buildAudioSink(context, enableFloatOutput, enableAudioTrackPlaybackParams);
            if (sink == null || audioPassthrough) {
                return sink;
            }
            return new PcmSink(sink);
        }
    }

    /** Releases pictures early or late so the sound can sit ahead of or behind the image. */
    static final class OffsetVideoRenderer extends MediaCodecVideoRenderer {
        private final VideoPlayer owner;

        OffsetVideoRenderer(VideoPlayer owner, Context context, MediaCodecAdapter.Factory codecAdapterFactory, MediaCodecSelector mediaCodecSelector,
                long allowedJoiningTimeMs, boolean enableDecoderFallback, Handler eventHandler, VideoRendererEventListener eventListener,
                int maxDroppedFramesToNotify) {
            super(context, codecAdapterFactory, mediaCodecSelector, allowedJoiningTimeMs, enableDecoderFallback, eventHandler, eventListener,
                    maxDroppedFramesToNotify);
            this.owner = owner;
        }

        @Override
        protected boolean processOutputBuffer(long positionUs, long elapsedRealtimeUs, MediaCodecAdapter codec, java.nio.ByteBuffer buffer,
                int bufferIndex, int bufferFlags, int sampleCount, long bufferPresentationTimeUs, boolean isDecodeOnlyBuffer, boolean isLastBuffer,
                Format format) throws androidx.media3.exoplayer.ExoPlaybackException {
            owner.notePts(bufferPresentationTimeUs);
            if (DIAG) {
                diagEarly(bufferPresentationTimeUs - (positionUs + owner.offsetUs), elapsedRealtimeUs, isDecodeOnlyBuffer);
            }
            return super.processOutputBuffer(positionUs + owner.offsetUs, elapsedRealtimeUs, codec, buffer, bufferIndex, bufferFlags, sampleCount,
                    bufferPresentationTimeUs, isDecodeOnlyBuffer, isLastBuffer, format);
        }

        // ---- diagnostics (DIAG): how early each output buffer is against the clock, and what happens to it
        private long dN, dSum, dMin = Long.MAX_VALUE, dMax = Long.MIN_VALUE, dDecodeOnly, dRendered, dDropped, dSkipped, dAheadSumNs, dLastLog, dCalls;
        private long dLastBuf = -1;

        private void diagEarly(long earlyUs, long elapsedRealtimeUs, boolean decodeOnly) {
            dCalls++;
            dN++;
            dSum += earlyUs;
            dMin = Math.min(dMin, earlyUs);
            dMax = Math.max(dMax, earlyUs);
            if (decodeOnly) {
                dDecodeOnly++;
            }
            long now = SystemClock.elapsedRealtime();
            if (dLastLog == 0) {
                dLastLog = now;
            }
            if (now - dLastLog >= 1000) {
                android.util.Log.i("LumenDiag", String.format(java.util.Locale.US,
                        "in=%d speed=%.3f calls=%d bufs=%d early_ms avg=%.1f min=%.1f max=%.1f decodeOnly=%d rendered=%d dropped=%d skipped=%d releaseAhead_ms=%.1f",
                        dIn, owner.speedNow, dCalls, dN, dN > 0 ? dSum / 1000.0 / dN : 0, dMin / 1000.0, dMax / 1000.0, dDecodeOnly, dRendered, dDropped, dSkipped,
                        dRendered > 0 ? dAheadSumNs / 1e6 / dRendered : 0));
                dLastLog = now;
                dIn = 0;
                dN = dSum = dDecodeOnly = dRendered = dDropped = dSkipped = dAheadSumNs = dCalls = 0;
                dMin = Long.MAX_VALUE;
                dMax = Long.MIN_VALUE;
            }
        }

        private long dIn;

        @Override
        protected void onQueueInputBuffer(androidx.media3.decoder.DecoderInputBuffer buffer) throws androidx.media3.exoplayer.ExoPlaybackException {
            if (DIAG) {
                dIn++;
            }
            super.onQueueInputBuffer(buffer);
        }

        @Override
        protected void renderOutputBufferV21(MediaCodecAdapter codec, int index, long presentationTimeUs, long releaseTimeNs) {
            if (DIAG) {
                dRendered++;
                dAheadSumNs += releaseTimeNs - System.nanoTime();
            }
            super.renderOutputBufferV21(codec, index, presentationTimeUs, releaseTimeNs);
        }

        @Override
        protected void dropOutputBuffer(MediaCodecAdapter codec, int index, long presentationTimeUs) {
            if (DIAG) {
                dDropped++;
            }
            super.dropOutputBuffer(codec, index, presentationTimeUs);
        }

        @Override
        protected void skipOutputBuffer(MediaCodecAdapter codec, int index, long presentationTimeUs) {
            if (DIAG) {
                dSkipped++;
            }
            super.skipOutputBuffer(codec, index, presentationTimeUs);
        }
    }

    /** Logs per-second video timing to logcat (tag LumenDiag). Development only. */
    static final boolean DIAG = false;


    /** Hides encoded formats so the chip or FFmpeg decodes them instead of passing them through. */
    static final class PcmSink implements AudioSink {
        private final AudioSink inner;

        PcmSink(AudioSink inner) {
            this.inner = inner;
        }

        private boolean pcm(Format format) {
            return format != null && MimeTypes.AUDIO_RAW.equals(format.sampleMimeType);
        }

        @Override
        public void setListener(AudioSink.Listener listener) {
            inner.setListener(listener);
        }

        @Override
        public void setPlayerId(androidx.media3.exoplayer.analytics.PlayerId playerId) {
            inner.setPlayerId(playerId);
        }

        @Override
        public void setClock(androidx.media3.common.util.Clock clock) {
            inner.setClock(clock);
        }

        @Override
        public boolean supportsFormat(Format format) {
            return pcm(format) && inner.supportsFormat(format);
        }

        @Override
        public int getFormatSupport(Format format) {
            if (!pcm(format)) {
                return SINK_FORMAT_UNSUPPORTED;
            }
            return inner.getFormatSupport(format);
        }

        @Override
        public AudioOffloadSupport getFormatOffloadSupport(Format format) {
            return inner.getFormatOffloadSupport(format);
        }

        @Override
        public long getCurrentPositionUs(boolean sourceEnded) {
            return inner.getCurrentPositionUs(sourceEnded);
        }

        @Override
        public void configure(Format inputFormat, int specifiedBufferSize, int[] outputChannels) throws AudioSink.ConfigurationException {
            inner.configure(inputFormat, specifiedBufferSize, outputChannels);
        }

        @Override
        public void play() {
            inner.play();
        }

        @Override
        public void handleDiscontinuity() {
            inner.handleDiscontinuity();
        }

        @Override
        public boolean handleBuffer(java.nio.ByteBuffer buffer, long presentationTimeUs, int encodedAccessUnitCount)
                throws AudioSink.InitializationException, AudioSink.WriteException {
            return inner.handleBuffer(buffer, presentationTimeUs, encodedAccessUnitCount);
        }

        @Override
        public void playToEndOfStream() throws AudioSink.WriteException {
            inner.playToEndOfStream();
        }

        @Override
        public boolean isEnded() {
            return inner.isEnded();
        }

        @Override
        public boolean hasPendingData() {
            return inner.hasPendingData();
        }

        @Override
        public void setPlaybackParameters(PlaybackParameters playbackParameters) {
            inner.setPlaybackParameters(playbackParameters);
        }

        @Override
        public PlaybackParameters getPlaybackParameters() {
            return inner.getPlaybackParameters();
        }

        @Override
        public void setSkipSilenceEnabled(boolean skipSilenceEnabled) {
            inner.setSkipSilenceEnabled(skipSilenceEnabled);
        }

        @Override
        public boolean getSkipSilenceEnabled() {
            return inner.getSkipSilenceEnabled();
        }

        @Override
        public void setAudioAttributes(AudioAttributes audioAttributes) {
            inner.setAudioAttributes(audioAttributes);
        }

        @Override
        public AudioAttributes getAudioAttributes() {
            return inner.getAudioAttributes();
        }

        @Override
        public void setAudioSessionId(int audioSessionId) {
            inner.setAudioSessionId(audioSessionId);
        }

        @Override
        public void setAuxEffectInfo(androidx.media3.common.AuxEffectInfo auxEffectInfo) {
            inner.setAuxEffectInfo(auxEffectInfo);
        }

        @Override
        public void setPreferredDevice(android.media.AudioDeviceInfo audioDeviceInfo) {
            inner.setPreferredDevice(audioDeviceInfo);
        }

        @Override
        public void setOutputStreamOffsetUs(long outputStreamOffsetUs) {
            inner.setOutputStreamOffsetUs(outputStreamOffsetUs);
        }

        @Override
        public void enableTunnelingV21() {
            inner.enableTunnelingV21();
        }

        @Override
        public void disableTunneling() {
            inner.disableTunneling();
        }

        @Override
        public void setOffloadMode(int offloadMode) {
            inner.setOffloadMode(offloadMode);
        }

        @Override
        public void setOffloadDelayPadding(int delayInFrames, int paddingInFrames) {
            inner.setOffloadDelayPadding(delayInFrames, paddingInFrames);
        }

        @Override
        public void setVolume(float volume) {
            inner.setVolume(volume);
        }

        @Override
        public void pause() {
            inner.pause();
        }

        @Override
        public void flush() {
            inner.flush();
        }

        @Override
        public void reset() {
            inner.reset();
        }

        @Override
        public void release() {
            inner.release();
        }
    }
}
