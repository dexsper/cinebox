package io.github.dexsper.cinebox.media;

import static org.junit.Assert.assertEquals;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import java.util.List;

@RunWith(RobolectricTestRunner.class)
public class TransportCallbackTest {
    @Test
    public void shouldPassEveryControlOn() {
        RecordingCommands listener = new RecordingCommands();
        TransportCallback callback = new TransportCallback(listener);

        callback.onPlay();
        callback.onPause();
        callback.onStop();
        callback.onSeekTo(1_500);
        callback.onFastForward();
        callback.onRewind();
        callback.onSkipToNext();
        callback.onSkipToPrevious();

        List<String> expected = List.of(
                "PLAY", "PAUSE", "STOP", "seek 1500", "FAST_FORWARD", "REWIND", "NEXT", "PREVIOUS"
        );
        assertEquals(expected, listener.commands);
    }
}
