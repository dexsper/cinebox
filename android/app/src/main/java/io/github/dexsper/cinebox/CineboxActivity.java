package io.github.dexsper.cinebox;

import android.app.NativeActivity;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.PixelFormat;
import android.os.Bundle;
import android.view.ViewGroup;
import android.view.WindowManager;

import androidx.annotation.Nullable;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import io.github.dexsper.cinebox.bridge.RustBridge;
import io.github.dexsper.cinebox.contract.CalledFromRust;
import io.github.dexsper.cinebox.media.MediaSessionController;
import io.github.dexsper.cinebox.player.PictureInPicture;
import io.github.dexsper.cinebox.player.VideoPlayer;
import io.github.dexsper.cinebox.speech.SpeechInput;
import io.github.dexsper.cinebox.system.FilePicker;
import io.github.dexsper.cinebox.system.FormFactor;
import io.github.dexsper.cinebox.system.SystemEvents;
import io.github.dexsper.cinebox.system.UiSound;
import io.github.dexsper.cinebox.system.UiSounds;
import io.github.dexsper.cinebox.text.FieldText;
import io.github.dexsper.cinebox.text.TextAction;
import io.github.dexsper.cinebox.text.TextInputView;
import io.github.dexsper.cinebox.text.TextPurpose;

/**
 * The app's only activity. The Rust library draws and runs the app; the
 * {@link CalledFromRust} methods here are what it calls for things only Java
 * can reach, from its own thread (crates/internal/cinebox-android/src/device.rs).
 */
public final class CineboxActivity extends NativeActivity {
    // NativeActivity opens the library by path, outside the class loader, so
    // without this the library's JNI_OnLoad, which registers the methods of
    // Natives, would never run.
    static {
        System.loadLibrary("cinebox_android");
    }

    private MediaSessionController mediaSession;
    private TextInputView textInput;
    private SpeechInput speech;
    private PictureInPicture pip;
    private VideoPlayer videoPlayer;
    private FilePicker filePicker;
    private final ExecutorService fileReader = Executors.newSingleThreadExecutor();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Ready before NativeActivity starts the Rust side, which may call in at once.
        RustBridge rust = new RustBridge();
        mediaSession = new MediaSessionController(this, rust);
        textInput = new TextInputView(this, rust);
        speech = new SpeechInput(this, rust);
        pip = new PictureInPicture(this, isTelevision(), rust);
        videoPlayer = new VideoPlayer(this, pip, rust);
        filePicker = new FilePicker(this, rust, fileReader);

        super.onCreate(savedInstanceState);
        addContentView(textInput, new ViewGroup.LayoutParams(1, 1));

        // The video plays in a layer below the window and shows through where
        // the app leaves the window clear.
        getWindow().setFormat(PixelFormat.TRANSLUCENT);
        videoPlayer.attachView();
        SystemEvents.watch(this, rust);
    }

    @Override
    protected void onUserLeaveHint() {
        super.onUserLeaveHint();
        pip.onUserLeaveHint();
    }

    @Override
    public void onPictureInPictureModeChanged(boolean isInWindow, Configuration config) {
        super.onPictureInPictureModeChanged(isInWindow, config);
        pip.onModeChanged(isInWindow);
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
        fileReader.shutdown();
        super.onDestroy();
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, @Nullable Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != FilePicker.PICK_REQUEST) {
            return;
        }

        filePicker.onResult(resultCode == RESULT_OK ? data : null);
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(requestCode, permissions, results);
        if (requestCode != SpeechInput.PERMISSION_REQUEST) {
            return;
        }

        speech.onPermissionResult(isGranted(results));
    }

    @CalledFromRust
    public VideoPlayer videoPlayer() {
        return videoPlayer;
    }

    @CalledFromRust
    public void keepScreenOn(boolean isOn) {
        int flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
        onUiThread(() -> {
            if (isOn) {
                getWindow().addFlags(flag);
                return;
            }

            getWindow().clearFlags(flag);
        });
    }

    @CalledFromRust
    public boolean isTelevision() {
        return FormFactor.isTelevision(this);
    }

    /** Playback turns the screen to landscape; elsewhere it follows the user's rotation setting. */
    @CalledFromRust
    public void lockLandscape(boolean isLocked) {
        int orientation = isLocked
                ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                : ActivityInfo.SCREEN_ORIENTATION_FULL_USER;
        onUiThread(() -> setRequestedOrientation(orientation));
    }

    /** {@code sound} is a {@link UiSound} code; an unknown one plays nothing. */
    @CalledFromRust
    public void playUiSound(int sound, boolean isRepeat) {
        UiSound known = UiSound.fromCode(sound);
        if (known == null) {
            return;
        }

        onUiThread(() -> UiSounds.play(getWindow().getDecorView(), known, isRepeat));
    }

    /** {@code artwork} is an encoded image, such as a JPEG. */
    @CalledFromRust
    public void setMediaMetadata(
            String title,
            @Nullable String subtitle,
            long durationMs,
            @Nullable byte[] artwork
    ) {
        Bitmap art = decode(artwork);
        onUiThread(() -> mediaSession.setMetadata(title, subtitle, durationMs, art));
    }

    @CalledFromRust
    public void setMediaPlayback(
            boolean isPlaying,
            long positionMs,
            boolean canNext,
            boolean canPrevious
    ) {
        onUiThread(() -> mediaSession.setPlayback(isPlaying, positionMs, canNext, canPrevious));
    }

    @CalledFromRust
    public void clearMediaSession() {
        onUiThread(mediaSession::clear);
    }

    @CalledFromRust
    public boolean isSpeechInputAvailable() {
        return SpeechInput.isAvailable(this);
    }

    @CalledFromRust
    public void startSpeechInput(String language) {
        onUiThread(() -> speech.start(language));
    }

    @CalledFromRust
    public void stopSpeechInput() {
        onUiThread(speech::stop);
    }

    /** {@code purpose} and {@code action} are {@link TextPurpose} and {@link TextAction} codes. */
    @CalledFromRust
    public void startTextInput(int purpose, int action, String text, int start, int end) {
        TextPurpose knownPurpose = TextPurpose.fromCode(purpose);
        TextAction knownAction = TextAction.fromCode(action);
        FieldText field = new FieldText(text, start, end);
        onUiThread(() -> textInput.start(knownPurpose, knownAction, field));
    }

    @CalledFromRust
    public void updateTextInput(String text, int start, int end) {
        FieldText field = new FieldText(text, start, end);
        onUiThread(() -> textInput.update(field));
    }

    @CalledFromRust
    public void stopTextInput() {
        onUiThread(textInput::stop);
    }

    @CalledFromRust
    public void pickFile(int maxBytes) {
        onUiThread(() -> filePicker.open(maxBytes));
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
