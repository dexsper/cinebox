package io.github.dexsper.cinebox.speech;

import java.util.ArrayList;
import java.util.List;

/** Keeps each call as a line, such as {@code partial: hello}. */
final class RecordingSpeechListener implements SpeechListener {
    final List<String> events = new ArrayList<>();

    @Override
    public void onListening() {
        events.add("listening");
    }

    @Override
    public void onPartial(String text) {
        events.add("partial: " + text);
    }

    @Override
    public void onResult(String text) {
        events.add("result: " + text);
    }

    @Override
    public void onEnded() {
        events.add("ended");
    }
}
