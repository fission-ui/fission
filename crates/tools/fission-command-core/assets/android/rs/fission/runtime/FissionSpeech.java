package rs.fission.runtime;

import android.content.Context;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.speech.tts.TextToSpeech;
import android.speech.tts.UtteranceProgressListener;
import android.speech.tts.Voice;

import java.util.Locale;
import java.util.Set;

/**
 * The Android bridge for fission_shell_winit::speech. Both requests and
 * engine callbacks pass through the main looper; only it touches the shared
 * engine, the pending request, or the current utterance ID.
 */
public final class FissionSpeech {
    public static final int FISSION_SPEECH_API_VERSION = 1;
    private static final int STARTED = 0, WORD = 1, FINISHED = 2, STOPPED = 3, FAILED = 4;
    private static final Handler MAIN = new Handler(Looper.getMainLooper());

    private static TextToSpeech engine;
    private static long generation;
    private static boolean ready;
    private static Runnable waiting;
    private static long current;

    private FissionSpeech() { }

    private static native void nativeSpeechEvent(long id, int kind, int start, int end, String message);

    private static void post(Runnable command) {
        if (!MAIN.post(command)) {
            // Propagate a rejected command to the initiating JNI call.
            throw new IllegalStateException("Android main looper is shutting down");
        }
    }

    /** Speaks text for utterance id; rate 1 is normal; voice and language may be empty. */
    public static void speak(Context app, long id, String text, float rate, String voice, String language) {
        post(() -> {
            stopCurrent();
            current = id;
            if (ready) {
                say(id, text, rate, voice, language);
                return;
            }
            waiting = () -> say(id, text, rate, voice, language);
            if (engine == null) {
                try {
                    // Android may report failure from inside the constructor.
                    // Queue even that callback so the assignment finishes first.
                    long attempt = ++generation;
                    engine = new TextToSpeech(app, status -> MAIN.post(() -> {
                        if (attempt == generation && engine != null && !ready) initialized(status);
                    }));
                } catch (RuntimeException error) {
                    failEngine();
                }
            }
        });
    }

    private static void initialized(int status) {
        try {
            if (status != TextToSpeech.SUCCESS
                    || engine.setOnUtteranceProgressListener(new Progress()) != TextToSpeech.SUCCESS) {
                failEngine();
                return;
            }
            ready = true;
            Runnable pending = waiting;
            waiting = null;
            if (pending != null) pending.run();
        } catch (RuntimeException error) {
            failEngine();
        }
    }

    /** Stops speaking, including a request still waiting for initialization. */
    public static void stop() {
        post(FissionSpeech::stopCurrent);
    }

    private static void stopCurrent() {
        waiting = null;
        if (current == 0) return;
        try {
            if (ready && engine.stop() != TextToSpeech.SUCCESS) releaseEngine();
        } catch (RuntimeException error) {
            releaseEngine();
        }
        finish(STOPPED, null);
    }

    private static void failEngine() {
        releaseEngine();
        finish(FAILED, "text-to-speech engine unavailable");
    }

    private static void releaseEngine() {
        TextToSpeech failed = engine;
        engine = null;
        ready = false;
        waiting = null;
        try {
            if (failed != null) failed.shutdown();
        } catch (RuntimeException ignored) {
            // A broken engine must not prevent a later request from retrying.
        }
    }

    private static void finish(int kind, String message) {
        long id = current;
        current = 0;
        if (id != 0) nativeSpeechEvent(id, kind, -1, -1, message);
    }

    private static void say(long id, String text, float rate, String voice, String language) {
        if (current != id) return;
        try {
            if (engine.setSpeechRate(rate) != TextToSpeech.SUCCESS || !selectVoice(voice, language)) {
                finish(FAILED, "could not select speech settings");
                return;
            }
            if (engine.speak(text, TextToSpeech.QUEUE_FLUSH, new Bundle(), Long.toString(id))
                    != TextToSpeech.SUCCESS) {
                finish(FAILED, "the engine refused the text");
            }
        } catch (RuntimeException error) {
            failEngine();
        }
    }

    private static boolean selectVoice(String voice, String language) {
        if (voice != null && !voice.isEmpty()) {
            Set<Voice> voices = engine.getVoices();
            if (voices != null) {
                for (Voice v : voices) {
                    if (voice.equals(v.getName())) {
                        return engine.setVoice(v) == TextToSpeech.SUCCESS;
                    }
                }
            }
        }
        if (language != null && !language.isEmpty()) {
            return engine.setLanguage(Locale.forLanguageTag(language)) >= TextToSpeech.LANG_AVAILABLE;
        }
        // TextToSpeech retains settings. Never inherit a previous utterance's voice.
        Voice preferred = engine.getDefaultVoice();
        return preferred != null ? engine.setVoice(preferred) == TextToSpeech.SUCCESS
                : engine.setLanguage(Locale.getDefault()) >= TextToSpeech.LANG_AVAILABLE;
    }

    private static final class Progress extends UtteranceProgressListener {
        // These callbacks can run on multiple binder threads. Filter stale IDs
        // after posting so an old completion cannot clear a replacement.
        private void event(String utterance, int kind, int start, int end, String message) {
            MAIN.post(() -> {
                if (current == 0 || !Long.toString(current).equals(utterance)) return;
                if (kind == STARTED || kind == WORD) {
                    nativeSpeechEvent(current, kind, start, end, message);
                } else {
                    finish(kind, message);
                }
            });
        }

        @Override public void onStart(String utterance) {
            event(utterance, STARTED, -1, -1, null);
        }

        @Override public void onRangeStart(String utterance, int start, int end, int frame) {
            event(utterance, WORD, start, end, null);
        }

        @Override public void onDone(String utterance) {
            event(utterance, FINISHED, -1, -1, null);
        }

        @Override public void onStop(String utterance, boolean interrupted) {
            event(utterance, STOPPED, -1, -1, null);
        }

        @Override @SuppressWarnings("deprecation") public void onError(String utterance) {
            event(utterance, FAILED, -1, -1, "the engine failed");
        }

        @Override public void onError(String utterance, int code) {
            event(utterance, FAILED, -1, -1, "the engine failed (" + code + ")");
        }
    }
}
