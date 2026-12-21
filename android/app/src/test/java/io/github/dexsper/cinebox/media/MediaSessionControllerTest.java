package io.github.dexsper.cinebox.media;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.media.session.PlaybackState;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

@RunWith(RobolectricTestRunner.class)
public class MediaSessionControllerTest {
    private static boolean allows(PlaybackState state, long action) {
        return (state.getActions() & action) != 0;
    }

    @Test
    public void shouldRunTheClockOnlyWhilePlaying() {
        PlaybackState playing = MediaSessionController.playbackState(true, 1_500, false, false);
        PlaybackState paused = MediaSessionController.playbackState(false, 1_500, false, false);

        assertEquals(PlaybackState.STATE_PLAYING, playing.getState());
        assertEquals(1f, playing.getPlaybackSpeed(), 0f);
        assertEquals(PlaybackState.STATE_PAUSED, paused.getState());
        assertEquals(0f, paused.getPlaybackSpeed(), 0f);
        assertEquals(1_500, paused.getPosition());
    }

    @Test
    public void shouldAlwaysAllowTransportAndSeeking() {
        PlaybackState state = MediaSessionController.playbackState(false, 0, false, false);

        assertTrue(allows(state, PlaybackState.ACTION_PLAY_PAUSE));
        assertTrue(allows(state, PlaybackState.ACTION_SEEK_TO));
        assertFalse(allows(state, PlaybackState.ACTION_SKIP_TO_NEXT));
        assertFalse(allows(state, PlaybackState.ACTION_SKIP_TO_PREVIOUS));
    }

    @Test
    public void shouldAllowSkippingOnlyWhereThereIsAnEpisode() {
        PlaybackState next = MediaSessionController.playbackState(true, 0, true, false);
        PlaybackState previous = MediaSessionController.playbackState(true, 0, false, true);

        assertTrue(allows(next, PlaybackState.ACTION_SKIP_TO_NEXT));
        assertFalse(allows(next, PlaybackState.ACTION_SKIP_TO_PREVIOUS));
        assertTrue(allows(previous, PlaybackState.ACTION_SKIP_TO_PREVIOUS));
        assertFalse(allows(previous, PlaybackState.ACTION_SKIP_TO_NEXT));
    }
}
