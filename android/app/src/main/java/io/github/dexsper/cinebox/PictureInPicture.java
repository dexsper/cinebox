package io.github.dexsper.cinebox;

import android.app.Activity;
import android.app.PictureInPictureParams;
import android.content.pm.PackageManager;
import android.graphics.Rect;
import android.os.Build;
import android.util.Log;
import android.util.Rational;
import android.view.View;

import androidx.annotation.Nullable;

import java.util.Objects;

/**
 * On a phone, leaving the app while a video plays shrinks it into a floating
 * window. The system draws that window's buttons from the media session.
 * UI thread only.
 */
final class PictureInPicture {
    /** Values passed to {@link Natives#onPictureInPictureChanged}, mirrored in events.rs. */
    static final int STATE_OFF = 0;
    static final int STATE_READY = 1;
    static final int STATE_SHOWN = 2;

    private static final String TAG = "CineboxPip";
    /** The widest and the tallest windows the system accepts. */
    private static final Rational WIDEST = new Rational(239, 100);
    private static final Rational TALLEST = new Rational(100, 239);

    private final Activity activity;
    private final boolean supported;
    /** A video plays, so leaving the app moves it into the window. */
    private boolean ready;
    private boolean shown;
    @Nullable
    private Rational aspect;
    @Nullable
    private Rect source;

    /** A TV has no home screen for the window to float over. */
    PictureInPicture(Activity activity, boolean television) {
        this.activity = activity;
        PackageManager packages = activity.getPackageManager();
        supported = !television && packages.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE);
    }

    /**
     * What the player shows now. {@code width} and {@code height} are the
     * video's, 0 while unknown; {@code picture} is where it lies in the window.
     */
    void update(boolean playing, int width, int height, @Nullable Rect picture) {
        if (!supported) {
            return;
        }

        Rational nextAspect = aspectOf(width, height);
        Rect nextSource = clip(picture);
        if (!differs(playing, nextAspect, nextSource)) {
            return;
        }

        ready = playing;
        aspect = nextAspect;
        source = nextSource;
        activity.setPictureInPictureParams(params());
        publish();
    }

    /** From Android 12 the system enters the window by itself; before, the app does as the user leaves. */
    void onUserLeaveHint() {
        if (!ready || Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            return;
        }

        try {
            activity.enterPictureInPictureMode(params());
        } catch (IllegalStateException refused) {
            // The user turned the window off for the app; the video pauses in onStop.
            Log.i(TAG, "picture in picture refused", refused);
        }
    }

    void onModeChanged(boolean inWindow) {
        shown = inWindow;
        publish();
    }

    /** Each update is a call into the system, so only changes are sent. */
    private boolean differs(boolean playing, @Nullable Rational nextAspect, @Nullable Rect nextSource) {
        if (playing != ready) {
            return true;
        }

        if (!Objects.equals(nextAspect, aspect)) {
            return true;
        }

        return !Objects.equals(nextSource, source);
    }

    private void publish() {
        Natives.onPictureInPictureChanged(state());
    }

    private int state() {
        if (shown) {
            return STATE_SHOWN;
        }

        return ready ? STATE_READY : STATE_OFF;
    }

    private PictureInPictureParams params() {
        PictureInPictureParams.Builder params = new PictureInPictureParams.Builder()
                .setAspectRatio(aspect)
                .setSourceRectHint(source);

        // Video is better scaled at the end of a resize than stretched along it.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            params.setAutoEnterEnabled(ready).setSeamlessResizeEnabled(false);
        }

        return params.build();
    }

    /** The system refuses a window wider or taller than its limits. */
    @Nullable
    private static Rational aspectOf(int width, int height) {
        if (width <= 0 || height <= 0) {
            return null;
        }

        Rational aspect = new Rational(width, height);
        if (aspect.compareTo(WIDEST) > 0) {
            return WIDEST;
        }

        if (aspect.compareTo(TALLEST) < 0) {
            return TALLEST;
        }

        return aspect;
    }

    /** The picture may reach past the window when zoomed; the hint has to stay inside. */
    @Nullable
    private Rect clip(@Nullable Rect picture) {
        if (picture == null) {
            return null;
        }

        View window = activity.getWindow().getDecorView();
        Rect visible = new Rect(picture);
        if (!visible.intersect(0, 0, window.getWidth(), window.getHeight())) {
            return null;
        }

        return visible;
    }
}
