package io.github.dexsper.cinebox.speech;

import android.os.Bundle;
import android.speech.RecognitionListener;
import android.speech.SpeechRecognizer;

import androidx.annotation.Nullable;

import java.util.List;

/** Passes on what the recognizer reports, dropping empty results. */
final class RecognitionRelay implements RecognitionListener {
    private final SpeechListener listener;

    RecognitionRelay(SpeechListener listener) {
        this.listener = listener;
    }

    @Override
    public void onReadyForSpeech(Bundle params) {
        listener.onListening();
    }

    @Override
    public void onPartialResults(Bundle partialResults) {
        String heard = firstResult(partialResults);
        if (heard != null) {
            listener.onPartial(heard);
        }
    }

    @Override
    public void onResults(Bundle results) {
        String heard = firstResult(results);
        if (heard == null) {
            listener.onEnded();
            return;
        }

        listener.onResult(heard);
    }

    @Override
    public void onError(int error) {
        listener.onEnded();
    }

    @Override
    public void onBeginningOfSpeech() {}

    @Override
    public void onRmsChanged(float rmsdB) {}

    @Override
    public void onBufferReceived(byte[] buffer) {}

    @Override
    public void onEndOfSpeech() {}

    @Override
    public void onEvent(int eventType, Bundle params) {}

    @Nullable
    private static String firstResult(Bundle results) {
        List<String> heard = results.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);
        if (heard == null || heard.isEmpty()) {
            return null;
        }

        String text = heard.get(0);
        if (text.isEmpty()) {
            return null;
        }

        return text;
    }
}
