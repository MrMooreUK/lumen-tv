package tv.lumen.player;

import android.app.Activity;
import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.speech.RecognizerIntent;

import java.util.ArrayList;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;

/**
 * The app's screen: the NativeActivity that runs the Rust app, plus voice search. The TV's own
 * speech screen listens (this app never touches the microphone) and the first result goes back
 * to Rust, which polls {@link #takeVoiceResult()}.
 */
public class MainActivity extends NativeActivity {
    private static final int REQ_VOICE_SEARCH = 4721;
    /** The last answer, not yet taken. "" means cancelled, nothing heard or the screen failed. */
    private static final AtomicReference<String> RESULT = new AtomicReference<>();
    /** True from launch until the speech screen answers, so a second press cannot stack a second one. */
    private static final AtomicBoolean LISTENING = new AtomicBoolean();

    private static Intent speechIntent() {
        return new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH);
    }

    /** Does this TV have a speech screen to hand the request to? */
    public static boolean voiceSearchAvailable(Activity activity) {
        try {
            return speechIntent().resolveActivity(activity.getPackageManager()) != null;
        } catch (RuntimeException e) {
            return false;
        }
    }

    /** Opens the speech screen. False if one is already open or this TV has none. */
    public static boolean startVoiceSearch(final Activity activity) {
        if (!voiceSearchAvailable(activity) || !LISTENING.compareAndSet(false, true)) {
            return false;
        }
        RESULT.set(null);
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Intent intent = speechIntent();
                intent.putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM);
                intent.putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1);
                intent.putExtra(RecognizerIntent.EXTRA_PROMPT, "Search Lumen TV");
                try {
                    activity.startActivityForResult(intent, REQ_VOICE_SEARCH);
                } catch (ActivityNotFoundException | SecurityException e) {
                    RESULT.set("");
                    LISTENING.set(false);
                }
            }
        });
        return true;
    }

    /** The answer once, then null until the next one. "" means there was nothing to use. */
    public static String takeVoiceResult() {
        return RESULT.getAndSet(null);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (requestCode != REQ_VOICE_SEARCH) {
            super.onActivityResult(requestCode, resultCode, data);
            return;
        }
        String text = "";
        if (resultCode == RESULT_OK && data != null) {
            try {
                ArrayList<String> heard = data.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS);
                if (heard != null && !heard.isEmpty() && heard.get(0) != null) {
                    text = heard.get(0);
                }
            } catch (RuntimeException ignored) {
                // A malformed answer counts as nothing heard.
            }
        }
        RESULT.set(text);
        LISTENING.set(false);
    }
}
