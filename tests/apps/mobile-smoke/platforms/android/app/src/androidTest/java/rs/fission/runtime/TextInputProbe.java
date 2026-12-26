package rs.fission.runtime;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.SurfaceView;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import java.util.Arrays;
import java.util.concurrent.Callable;
import java.util.concurrent.FutureTask;

/** Drive the actual GameActivity input connection, not LiveTest's synthetic TypeText. */
public final class TextInputProbe extends Instrumentation {
    private static final String FIELD = "mobile-smoke.label";
    private static final String BUTTON = "mobile-smoke.increment";
    private Activity activity;

    @Override public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            Intent launch = new Intent().setClassName(getTargetContext(),
                    "rs.fission.runtime.FissionActivity").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            activity = startActivitySync(launch);
            LiveTest.waitForStartup();
            LiveTest.waitForField(FIELD, false, "");
            LiveTest.tap(FIELD);
            LiveTest.waitForField(FIELD, true, "");
            waitForKeyboard(true);

            // Replace preedit with a commit, then edit after a surrogate pair.
            onUi(() -> {
                InputConnection connection = connection();
                require(connection.setComposingText("Hel", 1), "compose");
                require(connection.commitText("Hello 💚", 1), "commit");
                return null;
            });
            LiveTest.waitForField(FIELD, true, "Hello 💚");
            LiveTest.tap(BUTTON);
            LiveTest.waitForField(FIELD, false, "Hello 💚");
            waitForKeyboard(false);
            LiveTest.waitForCount("1");

            LiveTest.tap(FIELD);
            LiveTest.waitForField(FIELD, true, "Hello 💚");
            waitForKeyboard(true);
            onUi(() -> {
                InputConnection connection = connection();
                int end = "Hello 💚".length();
                require(connection.setSelection(end, end), "set UTF-16 caret");
                require(connection.commitText("42", 1), "edit after refocus");
                return null;
            });
            LiveTest.waitForField(FIELD, true, "Hello 💚42");
            require(onUi(() -> connection().deleteSurroundingText(1, 0)), "delete");
            LiveTest.waitForField(FIELD, true, "Hello 💚4");
            LiveTest.tap(BUTTON);
            LiveTest.waitForField(FIELD, false, "Hello 💚4");
            waitForKeyboard(false);
            LiveTest.waitForCount("2");
            result.putString("stream", "Android TextInput passed on API " + Build.VERSION.SDK_INT
                    + " pid=" + android.os.Process.myPid());
            finish(Activity.RESULT_OK, result);
        } catch (Throwable failure) {
            android.util.Log.e("TextInputProbe", "Input regression", failure);
            result.putString("stream", android.util.Log.getStackTraceString(failure));
            finish(Activity.RESULT_CANCELED, result);
        }
    }

    private <T> T onUi(Callable<T> action) throws Exception {
        FutureTask<T> task = new FutureTask<>(action);
        runOnMainSync(task);
        return task.get();
    }

    private static void require(boolean success, String operation) {
        if (!success) throw new AssertionError("InputConnection rejected " + operation);
    }

    private InputConnection connection() {
        return activity.getCurrentFocus().onCreateInputConnection(new EditorInfo());
    }

    private void waitForKeyboard(boolean enabled) throws Exception {
        long deadline = SystemClock.elapsedRealtime() + 15000;
        do {
            if (onUi(() -> {
                View view = activity.getCurrentFocus();
                if (!(view instanceof SurfaceView) || (connection() != null) != enabled) return false;
                if (Build.VERSION.SDK_INT >= 29 && view.getAccessibilityDelegate() == null) {
                    return false;
                }
                if (Build.VERSION.SDK_INT < 26) return true;
                // This is the view served by the keyboard, not its FrameLayout parent.
                String[] hints = view.getAutofillHints();
                if (enabled) {
                    return Arrays.equals(hints, new String[] {"name"})
                            && view.getImportantForAutofill() == View.IMPORTANT_FOR_AUTOFILL_YES;
                }
                return (hints == null || hints.length == 0)
                        && view.getImportantForAutofill() == View.IMPORTANT_FOR_AUTOFILL_AUTO;
            })) return;
            SystemClock.sleep(100);
        } while (SystemClock.elapsedRealtime() < deadline);
        throw new AssertionError("Input connection, accessibility delegate or autofill mismatch; enabled=" + enabled);
    }
}
