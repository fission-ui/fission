package rs.fission.runtime;

import com.google.androidgamesdk.GameActivity;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.media.MediaPlayer;
import android.media.PlaybackParams;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.VideoView;

import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Map;

public final class FissionActivity extends GameActivity {
    private static volatile FissionActivity INSTANCE;
    private static final Map<Long, FissionVideoSlot> VIDEOS = new HashMap<>();
    private static final Object INCOMING_FILE_LOCK = new Object();
    private static final ArrayList<PendingIncomingFile> PENDING_INCOMING_FILES = new ArrayList<>();
    private static boolean NATIVE_INCOMING_FILE_BRIDGE_READY;
    private static final int MAX_PENDING_INCOMING_FILES = 32;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        INSTANCE = this;
        dispatchIncomingIntent(getIntent(), true);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        dispatchIncomingIntent(intent, false);
    }

    @Override
    protected void onDestroy() {
        runOnUiThread(() -> {
            synchronized (VIDEOS) {
                for (FissionVideoSlot slot : VIDEOS.values()) {
                    slot.destroy();
                }
                VIDEOS.clear();
            }
        });
        INSTANCE = null;
        super.onDestroy();
    }

    private void dispatchIncomingIntent(Intent intent, boolean coldStart) {
        if (intent == null) {
            return;
        }
        String action = intent.getAction();
        ArrayList<Uri> uris = new ArrayList<>();
        if (Intent.ACTION_VIEW.equals(action) || Intent.ACTION_EDIT.equals(action)
                || Intent.ACTION_OPEN_DOCUMENT.equals(action)
                || Intent.ACTION_GET_CONTENT.equals(action)) {
            addUri(uris, intent.getData());
        } else if (Intent.ACTION_SEND.equals(action)) {
            Object value = intent.getParcelableExtra(Intent.EXTRA_STREAM);
            if (value instanceof Uri) {
                addUri(uris, (Uri)value);
            }
        } else if (Intent.ACTION_SEND_MULTIPLE.equals(action)) {
            ArrayList<Uri> values = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (values != null) {
                for (Uri uri : values) {
                    addUri(uris, uri);
                }
            }
        } else {
            return;
        }

        ClipData clip = intent.getClipData();
        if (clip != null) {
            for (int index = 0; index < clip.getItemCount(); index++) {
                addUri(uris, clip.getItemAt(index).getUri());
            }
        }
        for (Uri uri : uris) {
            dispatchIncomingUri(uri, coldStart);
        }
    }

    private static void addUri(ArrayList<Uri> uris, Uri uri) {
        if (uri != null && !uris.contains(uri)) {
            uris.add(uri);
        }
    }

    private void dispatchIncomingUri(Uri uri, boolean coldStart) {
        ParcelFileDescriptor descriptor = null;
        try {
            ContentResolver resolver = getContentResolver();
            descriptor = resolver.openFileDescriptor(uri, "r");
            if (descriptor == null) {
                return;
            }
            String name = uri.getLastPathSegment();
            long byteLen = -1;
            Cursor cursor = resolver.query(
                    uri,
                    new String[] { OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE },
                    null,
                    null,
                    null
            );
            if (cursor != null) {
                try {
                    if (cursor.moveToFirst()) {
                        int nameColumn = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                        if (nameColumn >= 0) {
                            name = cursor.getString(nameColumn);
                        }
                        int sizeColumn = cursor.getColumnIndex(OpenableColumns.SIZE);
                        if (sizeColumn >= 0 && !cursor.isNull(sizeColumn)) {
                            byteLen = cursor.getLong(sizeColumn);
                        }
                    }
                } finally {
                    cursor.close();
                }
            }
            String contentType = resolver.getType(uri);
            int fd = descriptor.detachFd();
            descriptor = null;
            submitIncomingFile(new PendingIncomingFile(
                    fd,
                    name == null ? "opened-file" : name,
                    contentType,
                    byteLen,
                    coldStart
            ));
        } catch (IOException | SecurityException error) {
            android.util.Log.w("Fission", "Could not open an incoming document", error);
        } finally {
            if (descriptor != null) {
                try {
                    descriptor.close();
                } catch (IOException ignored) {
                }
            }
        }
    }

    public static void fissionMarkNativeBridgeReady() {
        ArrayList<PendingIncomingFile> pending = new ArrayList<>();
        synchronized (INCOMING_FILE_LOCK) {
            NATIVE_INCOMING_FILE_BRIDGE_READY = true;
            pending.addAll(PENDING_INCOMING_FILES);
            PENDING_INCOMING_FILES.clear();
        }
        for (PendingIncomingFile file : pending) {
            sendIncomingFile(file);
        }
    }

    private static void submitIncomingFile(PendingIncomingFile file) {
        synchronized (INCOMING_FILE_LOCK) {
            if (!NATIVE_INCOMING_FILE_BRIDGE_READY) {
                if (PENDING_INCOMING_FILES.size() >= MAX_PENDING_INCOMING_FILES) {
                    closeDetachedFileDescriptor(file.fd);
                    android.util.Log.w("Fission", "Incoming document queue is full");
                    return;
                }
                PENDING_INCOMING_FILES.add(file);
                return;
            }
        }
        sendIncomingFile(file);
    }

    private static void sendIncomingFile(PendingIncomingFile file) {
        try {
            nativeIncomingFile(file.fd, file.name, file.contentType, file.byteLen, file.coldStart);
        } catch (UnsatisfiedLinkError error) {
            closeDetachedFileDescriptor(file.fd);
            android.util.Log.w("Fission", "Native document delivery is unavailable", error);
        }
    }

    private static void closeDetachedFileDescriptor(int fd) {
        try {
            ParcelFileDescriptor.adoptFd(fd).close();
        } catch (IOException error) {
            android.util.Log.w("Fission", "Could not release an incoming document", error);
        }
    }

    private static final class PendingIncomingFile {
        final int fd;
        final String name;
        final String contentType;
        final long byteLen;
        final boolean coldStart;

        PendingIncomingFile(int fd, String name, String contentType, long byteLen, boolean coldStart) {
            this.fd = fd;
            this.name = name;
            this.contentType = contentType;
            this.byteLen = byteLen;
            this.coldStart = coldStart;
        }
    }

    private static native void nativeIncomingFile(
            int fd,
            String name,
            String contentType,
            long byteLen,
            boolean coldStart
    );

    public static void fissionCreateVideo(long id, String source) {
        runOnUiThreadOrRecordError(id, () -> {
            synchronized (VIDEOS) {
                FissionVideoSlot previous = VIDEOS.remove(id);
                if (previous != null) {
                    previous.destroy();
                }
                FissionVideoSlot slot = new FissionVideoSlot(INSTANCE, source);
                VIDEOS.put(id, slot);
            }
        });
    }

    public static void fissionUpdateVideoSurface(
            long id,
            int left,
            int top,
            int width,
            int height,
            boolean visible
    ) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null) {
                slot.update(left, top, width, height, visible);
            }
        });
    }

    public static void fissionSetVideoVisible(long id, boolean visible) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null && slot.view != null) {
                slot.view.setVisibility(visible ? View.VISIBLE : View.GONE);
            }
        });
    }

    public static void fissionDestroyVideo(long id) {
        runOnUiThreadOrRecordError(id, () -> {
            synchronized (VIDEOS) {
                FissionVideoSlot slot = VIDEOS.remove(id);
                if (slot != null) {
                    slot.destroy();
                }
            }
        });
    }

    public static void fissionPlayVideo(long id) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null) {
                slot.ended = false;
                slot.view.start();
            }
        });
    }

    public static void fissionPauseVideo(long id) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null) {
                slot.view.pause();
            }
        });
    }

    public static void fissionStopVideo(long id) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null) {
                slot.view.pause();
                slot.view.seekTo(0);
                slot.ended = false;
            }
        });
    }

    public static void fissionSeekVideo(long id, long positionMs) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null) {
                slot.view.seekTo((int)Math.max(0L, Math.min(positionMs, Integer.MAX_VALUE)));
            }
        });
    }

    public static void fissionSetVideoRate(long id, float rate) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null) {
                slot.rate = Math.max(0.1f, rate);
                slot.applyPlaybackParams();
            }
        });
    }

    public static void fissionSetVideoVolume(long id, float volume) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null) {
                slot.volume = Math.max(0.0f, Math.min(volume, 1.0f));
                slot.applyVolume();
            }
        });
    }

    public static void fissionSetVideoMuted(long id, boolean muted) {
        runOnUiThreadOrRecordError(id, () -> {
            FissionVideoSlot slot = slot(id);
            if (slot != null) {
                slot.muted = muted;
                slot.applyVolume();
            }
        });
    }

    public static long fissionVideoPosition(long id) {
        FissionVideoSlot slot = slot(id);
        return slot == null || slot.view == null ? 0L : Math.max(0, slot.view.getCurrentPosition());
    }

    public static long fissionVideoDuration(long id) {
        FissionVideoSlot slot = slot(id);
        return slot == null || !slot.ready ? -1L : Math.max(0, slot.durationMs);
    }

    public static boolean fissionVideoReady(long id) {
        FissionVideoSlot slot = slot(id);
        return slot != null && slot.ready;
    }

    public static boolean fissionVideoEnded(long id) {
        FissionVideoSlot slot = slot(id);
        return slot != null && slot.ended;
    }

    public static String fissionVideoError(long id) {
        FissionVideoSlot slot = slot(id);
        return slot == null ? null : slot.error;
    }

    private static FissionVideoSlot slot(long id) {
        synchronized (VIDEOS) {
            return VIDEOS.get(id);
        }
    }

    private static void runOnUiThreadOrRecordError(long id, Runnable action) {
        FissionActivity activity = INSTANCE;
        if (activity == null) {
            recordError(id, "Fission Android video host is not attached to FissionActivity");
            return;
        }
        activity.runOnUiThread(() -> {
            try {
                action.run();
            } catch (Throwable error) {
                recordError(id, "Android video host error: " + error);
            }
        });
    }

    private static void recordError(long id, String error) {
        synchronized (VIDEOS) {
            FissionVideoSlot slot = VIDEOS.get(id);
            if (slot == null) {
                slot = new FissionVideoSlot(error);
                VIDEOS.put(id, slot);
            } else {
                slot.error = error;
            }
        }
    }

    private static final class FissionVideoSlot {
        final VideoView view;
        MediaPlayer mediaPlayer;
        volatile boolean ready;
        volatile boolean ended;
        volatile int durationMs = -1;
        volatile String error;
        volatile float rate = 1.0f;
        volatile float volume = 1.0f;
        volatile boolean muted;

        FissionVideoSlot(String error) {
            this.view = null;
            this.error = error;
        }

        FissionVideoSlot(FissionActivity activity, String source) {
            this.view = new VideoView(activity);
            this.view.setVisibility(View.GONE);
            this.view.setZOrderOnTop(true);
            this.view.setOnPreparedListener(player -> {
                mediaPlayer = player;
                ready = true;
                ended = false;
                durationMs = Math.max(0, view.getDuration());
                applyVolume();
                applyPlaybackParams();
            });
            this.view.setOnCompletionListener(player -> ended = true);
            this.view.setOnErrorListener((player, what, extra) -> {
                error = "Android MediaCodec playback error: what=" + what + ", extra=" + extra;
                return true;
            });
            this.view.setVideoPath(source);
            FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(1, 1);
            activity.addContentView(this.view, params);
        }

        void update(int left, int top, int width, int height, boolean visible) {
            if (view == null) {
                return;
            }
            FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(
                    Math.max(1, width),
                    Math.max(1, height)
            );
            view.setLayoutParams(params);
            view.setX(left);
            view.setY(top);
            view.setVisibility(visible ? View.VISIBLE : View.GONE);
        }

        void applyPlaybackParams() {
            if (mediaPlayer == null) {
                return;
            }
            PlaybackParams params = mediaPlayer.getPlaybackParams();
            params.setSpeed(rate);
            mediaPlayer.setPlaybackParams(params);
        }

        void applyVolume() {
            if (mediaPlayer == null) {
                return;
            }
            float effective = muted ? 0.0f : volume;
            mediaPlayer.setVolume(effective, effective);
        }

        void destroy() {
            if (view == null) {
                return;
            }
            view.stopPlayback();
            ViewGroup parent = (ViewGroup)view.getParent();
            if (parent != null) {
                parent.removeView(view);
            }
        }
    }
}
