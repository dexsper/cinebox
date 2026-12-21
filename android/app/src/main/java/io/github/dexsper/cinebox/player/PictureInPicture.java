package io.github.dexsper.cinebox.player;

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
public final class PictureInPicture {
    private static final String TAG = "CineboxPip";
    /** The widest and the tallest windows the system accepts. */
    private static final Rational WIDEST = new Rational(239, 100);
    private static final Rational TALLEST = new Rational(100, 239);

    private final Activity activity;
    private final PlayerListener listener;
    private final boolean isSupported;
    /** A video plays, so leaving the app moves it into the window. */
    private boolean isReady;
    private boolean isShown;
    @Nullable
    private Rational aspect;
    @Nullable
    private Rect source;

    /** A TV has no home screen for the window to float over. */
    public PictureInPicture(Activity activity, boolean isTelevision, PlayerListener listener) {
        this.activity = activity;
        this.listener = listener;
        PackageManager packages = activity.getPackageManager();
        isSupported = !isTelevision && packages.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE);
    }

    /** From Android 12 the system enters the window by itself; before, the app does as the user leaves. */
    public void onUserLeaveHint() {
        if (!isReady || Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            return;
        }

        try {
            activity.enterPictureInPictureMode(params());
        } catch (IllegalStateException refused) {
            // The user turned the window off for the app; the video pauses in onStop.
            Log.i(TAG, "picture in picture refused", refused);
        }
    }

    public void onModeChanged(boolean isInWindow) {
        isShown = isInWindow;
        publish();
    }

    /**
     * What the player shows now. {@code width} and {@code height} are the
     * video's, 0 while unknown; {@code picture} is where it lies in the window.
     */
    void update(boolean isPlaying, int width, int height, @Nullable Rect picture) {
        if (!isSupported) {
            return;
        }

        Rational nextAspect = aspectOf(width, height);
        Rect nextSource = clip(picture);
        if (!differs(isPlaying, nextAspect, nextSource)) {
            return;
        }

        isReady = isPlaying;
        aspect = nextAspect;
        source = nextSource;
        activity.setPictureInPictureParams(params());
        publish();
    }

    /** The system refuses a window wider or taller than its limits; {@code null} while the size is unknown. */
    @Nullable
    static Rational aspectOf(int width, int height) {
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

    /** Each update is a call into the system, so only changes are sent. */
    private boolean differs(boolean isPlaying, @Nullable Rational nextAspect, @Nullable Rect nextSource) {
        if (isPlaying != isReady) {
            return true;
        }

        if (!Objects.equals(nextAspect, aspect)) {
            return true;
        }

        return !Objects.equals(nextSource, source);
    }

    private void publish() {
        listener.onPictureInPictureChanged(state());
    }

    private PipState state() {
        if (isShown) {
            return PipState.SHOWN;
        }

        return isReady ? PipState.READY : PipState.OFF;
    }

    private PictureInPictureParams params() {
        PictureInPictureParams.Builder params = new PictureInPictureParams.Builder()
                .setAspectRatio(aspect)
                .setSourceRectHint(source);

        // Video is better scaled at the end of a resize than stretched along it.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            params.setAutoEnterEnabled(isReady).setSeamlessResizeEnabled(false);
        }

        return params.build();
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
