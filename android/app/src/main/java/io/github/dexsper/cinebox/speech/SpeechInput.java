package io.github.dexsper.cinebox.speech;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;

import androidx.annotation.Nullable;

/**
 * Speech recognition inside the app, so voice search keeps the app's own look
 * instead of the system's overlay. The recognizer service checks that the
 * calling app holds the microphone permission, which is asked for on first use.
 * UI thread only.
 */
public final class SpeechInput {
    /** The request code of the microphone permission; its result goes to {@link #onPermissionResult}. */
    public static final int PERMISSION_REQUEST = 1;

    private final Activity activity;
    private final SpeechListener listener;
    @Nullable
    private SpeechRecognizer recognizer;
    /** Language to listen in once the microphone permission is granted. */
    @Nullable
    private String waitingLanguage;

    public SpeechInput(Activity activity, SpeechListener listener) {
        this.activity = activity;
        this.listener = listener;
    }

    public static boolean isAvailable(Context context) {
        return SpeechRecognizer.isRecognitionAvailable(context);
    }

    /** {@code language} is a BCP 47 tag, such as {@code ru-RU}. */
    public void start(String language) {
        int permission = activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO);
        if (permission == PackageManager.PERMISSION_GRANTED) {
            listen(language);
            return;
        }

        waitingLanguage = language;
        String[] wanted = {Manifest.permission.RECORD_AUDIO};
        activity.requestPermissions(wanted, PERMISSION_REQUEST);
    }

    public void onPermissionResult(boolean isGranted) {
        String language = waitingLanguage;
        waitingLanguage = null;

        // No language: stopped while the permission dialog was open.
        if (!isGranted || language == null) {
            listener.onEnded();
            return;
        }

        listen(language);
    }

    public void stop() {
        waitingLanguage = null;
        if (recognizer != null) {
            recognizer.cancel();
        }
    }

    public void release() {
        if (recognizer == null) {
            return;
        }

        recognizer.destroy();
        recognizer = null;
    }

    private void listen(String language) {
        if (recognizer == null) {
            recognizer = SpeechRecognizer.createSpeechRecognizer(activity);
            recognizer.setRecognitionListener(new RecognitionRelay(listener));
        }

        String model = RecognizerIntent.LANGUAGE_MODEL_FREE_FORM;
        Intent intent = new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, model)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE, language)
                .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
                .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1);
        recognizer.startListening(intent);
    }
}
