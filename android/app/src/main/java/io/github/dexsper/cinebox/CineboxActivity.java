package io.github.dexsper.cinebox;

import android.app.NativeActivity;
import android.app.UiModeManager;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Insets;
import android.graphics.PixelFormat;
import android.os.Build;
import android.os.Bundle;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.window.OnBackInvokedDispatcher;

import androidx.annotation.Nullable;
import androidx.annotation.RequiresApi;

/**
 * The app's only activity. The Rust library draws and runs the app; the
 * public methods here are what it calls for things only Java can reach, from
 * its own thread (crates/cinebox-android/src/device.rs).
 */
public final class CineboxActivity extends NativeActivity {
    // NativeActivity opens the library by path, outside the class loader, so
    // the JVM would not find the native methods of Natives without this.
    static {
        System.loadLibrary("cinebox_android");
    }

    private MediaSessionController mediaSession;
    private TextInputView textInput;
    private SpeechInput speech;
    private PictureInPicture pip;
    private VideoPlayer videoPlayer;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Ready before NativeActivity starts the Rust side, which may call in at once.
        mediaSession = new MediaSessionController(this);
        textInput = new TextInputView(this);
        speech = new SpeechInput(this);

        pip = new PictureInPicture(this, isTelevision());
        videoPlayer = new VideoPlayer(this, pip);

        super.onCreate(savedInstanceState);
        addContentView(textInput, new ViewGroup.LayoutParams(1, 1));

        // The video plays in a layer below the window and shows through where
        // the app leaves the window clear.
        getWindow().setFormat(PixelFormat.TRANSLUCENT);
        videoPlayer.attachView();

        // Before Android 11 the window is laid out clear of the bars and the cutout.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            watchInsets();
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            takeBack();
        }
    }

    @Override
    protected void onUserLeaveHint() {
        super.onUserLeaveHint();
        pip.onUserLeaveHint();
    }

    @Override
    public void onPictureInPictureModeChanged(boolean inWindow, Configuration config) {
        super.onPictureInPictureModeChanged(inWindow, config);
        pip.onModeChanged(inWindow);
    }

    /**
     * Nothing of the app is seen any more: the floating window was closed, or
     * the app left without one. The Rust side may draw no frame now to pause.
     */
    @Override
    protected void onStop() {
        super.onStop();
        videoPlayer.setPaused(true);
    }

    @Override
    protected void onDestroy() {
        videoPlayer.release();
        mediaSession.release();
        speech.release();
        super.onDestroy();
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(requestCode, permissions, results);
        if (requestCode != SpeechInput.PERMISSION_REQUEST) {
            return;
        }

        speech.onPermissionResult(isGranted(results));
    }

    public VideoPlayer videoPlayer() {
        return videoPlayer;
    }

    public void keepScreenOn(boolean on) {
        int flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
        onUiThread(() -> {
            if (on) {
                getWindow().addFlags(flag);
            } else {
                getWindow().clearFlags(flag);
            }
        });
    }

    /**
     * Some TV boxes run phone Android and report a normal UI mode, but they
     * have no touchscreen, so that counts as a TV too.
     */
    public boolean isTelevision() {
        UiModeManager uiMode = getSystemService(UiModeManager.class);
        if (uiMode != null && uiMode.getCurrentModeType() == Configuration.UI_MODE_TYPE_TELEVISION) {
            return true;
        }

        PackageManager packages = getPackageManager();
        if (packages.hasSystemFeature(PackageManager.FEATURE_LEANBACK)) {
            return true;
        }

        return !packages.hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN);
    }

    /** Playback turns the screen to landscape; elsewhere it follows the user's rotation setting. */
    public void lockLandscape(boolean locked) {
        int orientation = locked
                ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                : ActivityInfo.SCREEN_ORIENTATION_FULL_USER;
        onUiThread(() -> setRequestedOrientation(orientation));
    }

    public void playUiSound(int sound, boolean repeat) {
        onUiThread(() -> UiSounds.play(getWindow().getDecorView(), sound, repeat));
    }

    public void setMediaMetadata(
            String title,
            @Nullable String subtitle,
            long durationMs,
            @Nullable byte[] artwork
    ) {
        Bitmap art = decode(artwork);
        onUiThread(() -> mediaSession.setMetadata(title, subtitle, durationMs, art));
    }

    public void setMediaPlayback(
            boolean playing,
            long positionMs,
            boolean canNext,
            boolean canPrevious
    ) {
        onUiThread(() -> mediaSession.setPlayback(playing, positionMs, canNext, canPrevious));
    }

    public void clearMediaSession() {
        onUiThread(mediaSession::clear);
    }

    public boolean isSpeechInputAvailable() {
        return SpeechInput.isAvailable(this);
    }

    public void startSpeechInput(String language) {
        onUiThread(() -> speech.start(language));
    }

    public void stopSpeechInput() {
        onUiThread(speech::stop);
    }

    public void startTextInput(int purpose, int action, String text, int start, int end) {
        onUiThread(() -> textInput.start(purpose, action, text, start, end));
    }

    public void updateTextInput(String text, int start, int end) {
        onUiThread(() -> textInput.update(text, start, end));
    }

    public void stopTextInput() {
        onUiThread(textInput::stop);
    }

    /**
     * Calls from the Rust side that reach the UI thread after onDestroy would
     * act on released objects, so they are dropped.
     */
    private void onUiThread(Runnable action) {
        runOnUiThread(() -> {
            if (isDestroyed()) {
                return;
            }

            action.run();
        });
    }

    /** From Android 15 the window is drawn edge to edge, under the navigation bar and the display cutout. */
    @RequiresApi(Build.VERSION_CODES.R)
    private void watchInsets() {
        getWindow().getDecorView().setOnApplyWindowInsetsListener((view, insets) -> {
            int covering = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout();
            Insets covered = insets.getInsets(covering);

            int keyboard = insets.getInsets(WindowInsets.Type.ime()).bottom;
            Natives.onInsetsChanged(covered.left, covered.top, covered.right, covered.bottom, keyboard);

            return view.onApplyWindowInsets(insets);
        });
    }

    /**
     * From Android 16 an app targeting API 36 gets no KEYCODE_BACK: the system
     * finishes the activity on Back unless a callback takes it. The app decides
     * itself: it goes back a screen, and from the first one it closes. Before
     * Android 16 Back still comes as a key, so nothing is registered there.
     */
    @RequiresApi(Build.VERSION_CODES.BAKLAVA)
    private void takeBack() {
        int priority = OnBackInvokedDispatcher.PRIORITY_DEFAULT;
        getOnBackInvokedDispatcher().registerOnBackInvokedCallback(priority, Natives::onBack);
    }

    private static boolean isGranted(int[] results) {
        if (results.length == 0) {
            return false;
        }

        return results[0] == PackageManager.PERMISSION_GRANTED;
    }

    @Nullable
    private static Bitmap decode(@Nullable byte[] image) {
        if (image == null) {
            return null;
        }

        return BitmapFactory.decodeByteArray(image, 0, image.length);
    }
}
