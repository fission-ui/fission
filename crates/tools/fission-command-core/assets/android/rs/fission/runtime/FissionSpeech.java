package rs.fission.runtime;

import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.speech.tts.TextToSpeech;
import android.speech.tts.UtteranceProgressListener;
import android.speech.tts.Voice;

import java.util.Locale;

/**
 * Text to speech for Fission's speech host (fission-shell-winit
 * src/speech.rs): speaks with the device's own engine and reports each word
 * as it is spoken. One engine per process, made on the main thread when
 * first needed; a new utterance replaces the one being spoken.
 */
public final class FissionSpeech {
    private static final int STARTED = 0, WORD = 1, FINISHED = 2, STOPPED = 3, FAILED = 4;

    private static TextToSpeech engine;
    private static boolean ready;
    private static Runnable waiting;
    private static long current;

    private FissionSpeech() { }

    private static native void nativeSpeechEvent(long id, int kind, int start, int end, String message);

    /** Speaks text for utterance id; rate 1 is normal; voice and language may be empty. */
    public static void speak(final Context context, final long id, final String text, final float rate, final String voice, final String language) {
        final Context app = context.getApplicationContext() != null ? context.getApplicationContext() : context;
        new Handler(Looper.getMainLooper()).post(new Runnable() {
            @Override public void run() {
                if (current != 0 && current != id) nativeSpeechEvent(current, STOPPED, -1, -1, null);
                current = id;
                Runnable say = new Runnable() {
                    @Override public void run() { say(id, text, rate, voice, language); }
                };
                if (engine == null) {
                    waiting = say;
                    engine = new TextToSpeech(app, new TextToSpeech.OnInitListener() {
                        @Override public void onInit(int status) {
                            if (status != TextToSpeech.SUCCESS) {
                                engine = null;
                                if (current != 0) nativeSpeechEvent(current, FAILED, -1, -1, "no text-to-speech engine");
                                current = 0;
                                return;
                            }
                            ready = true;
                            engine.setOnUtteranceProgressListener(new Progress());
                            Runnable r = waiting;
                            waiting = null;
                            if (r != null) r.run();
                        }
                    });
                } else if (!ready) {
                    waiting = say;
                } else {
                    say.run();
                }
            }
        });
    }

    /** Stops speaking. */
    public static void stop() {
        new Handler(Looper.getMainLooper()).post(new Runnable() {
            @Override public void run() {
                waiting = null;
                if (engine != null && ready) engine.stop();
                if (current != 0) nativeSpeechEvent(current, STOPPED, -1, -1, null);
                current = 0;
            }
        });
    }

    private static void say(long id, String text, float rate, String voice, String language) {
        if (current != id) return;
        engine.setSpeechRate(rate > 0 ? rate : 1f);
        if (language != null && !language.isEmpty()) engine.setLanguage(Locale.forLanguageTag(language));
        if (voice != null && !voice.isEmpty() && Build.VERSION.SDK_INT >= 21) {
            for (Voice v : engine.getVoices()) {
                if (v.getName().equals(voice)) { engine.setVoice(v); break; }
            }
        }
        int result = engine.speak(text, TextToSpeech.QUEUE_FLUSH, new Bundle(), Long.toString(id));
        if (result != TextToSpeech.SUCCESS) {
            nativeSpeechEvent(id, FAILED, -1, -1, "the engine refused the text");
            current = 0;
        }
    }

    private static long idOf(String utterance) {
        try { return Long.parseLong(utterance); } catch (RuntimeException e) { return 0; }
    }

    private static final class Progress extends UtteranceProgressListener {
        @Override public void onStart(String utterance) {
            nativeSpeechEvent(idOf(utterance), STARTED, -1, -1, null);
        }

        @Override public void onRangeStart(String utterance, int start, int end, int frame) {
            nativeSpeechEvent(idOf(utterance), WORD, start, end, null);
        }

        @Override public void onDone(String utterance) {
            long id = idOf(utterance);
            if (current == id) current = 0;
            nativeSpeechEvent(id, FINISHED, -1, -1, null);
        }

        @Override public void onStop(String utterance, boolean interrupted) {
            long id = idOf(utterance);
            if (current == id) current = 0;
            nativeSpeechEvent(id, STOPPED, -1, -1, null);
        }

        @Override @SuppressWarnings("deprecation") public void onError(String utterance) {
            long id = idOf(utterance);
            if (current == id) current = 0;
            nativeSpeechEvent(id, FAILED, -1, -1, "the engine failed");
        }

        @Override public void onError(String utterance, int code) {
            long id = idOf(utterance);
            if (current == id) current = 0;
            nativeSpeechEvent(id, FAILED, -1, -1, "the engine failed (" + code + ")");
        }
    }
}
