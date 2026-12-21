package io.github.dexsper.cinebox.speech;

import static org.junit.Assert.assertEquals;

import android.os.Bundle;
import android.speech.SpeechRecognizer;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

@RunWith(RobolectricTestRunner.class)
public class RecognitionRelayTest {
    private final RecordingSpeechListener listener = new RecordingSpeechListener();
    private final RecognitionRelay relay = new RecognitionRelay(listener);

    private static Bundle heard(String... texts) {
        Bundle results = new Bundle();
        results.putStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION, new ArrayList<>(List.of(texts)));
        return results;
    }

    @Test
    public void shouldReportListeningWhenReady() {
        relay.onReadyForSpeech(new Bundle());

        assertEquals(List.of("listening"), listener.events);
    }

    @Test
    public void shouldPassOnTheFirstGuess() {
        relay.onPartialResults(heard("hel", "hell"));
        relay.onResults(heard("hello", "yellow"));

        assertEquals(List.of("partial: hel", "result: hello"), listener.events);
    }

    @Test
    public void shouldDropEmptyPartials() {
        relay.onPartialResults(heard(""));
        relay.onPartialResults(new Bundle());

        assertEquals(List.of(), listener.events);
    }

    @Test
    public void shouldEndWithoutAResult() {
        relay.onResults(heard(""));
        relay.onResults(new Bundle());

        assertEquals(List.of("ended", "ended"), listener.events);
    }

    @Test
    public void shouldEndOnAnError() {
        relay.onError(SpeechRecognizer.ERROR_NO_MATCH);

        assertEquals(List.of("ended"), listener.events);
    }
}
