package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

public class PlayerStateTest {
    @Test
    public void shouldStartPausedWithoutAFailure() {
        PlayerState idle = PlayerState.IDLE;

        assertTrue(idle.isPaused());
        assertFalse(idle.hasEnded());
        assertEquals(PlaybackFailure.NONE.code(), idle.failure());
        assertNull(idle.failureMessage());
    }

    @Test
    public void shouldReportTheFailureByItsCode() {
        PlayerState failed = PlayerState.IDLE.toBuilder()
                .setFailure(PlaybackFailure.NETWORK, "HTTP 403")
                .build();

        assertEquals(PlaybackFailure.NETWORK.code(), failed.failure());
        assertEquals("HTTP 403", failed.failureMessage());
    }

    @Test
    public void shouldKeepOtherFieldsWhenOneChanges() {
        PlayerState playing = PlayerState.IDLE.toBuilder()
                .setPositionMs(1_500)
                .setDurationMs(60_000)
                .setPaused(false)
                .setVideoSize(1920, 1080)
                .setSubtitle("Hello")
                .build();

        PlayerState moved = playing.toBuilder().setPositionMs(2_000).build();

        assertEquals(2_000, moved.positionMs());
        assertEquals(60_000, moved.durationMs());
        assertFalse(moved.isPaused());
        assertEquals(1920, moved.videoWidth());
        assertEquals(1080, moved.videoHeight());
        assertEquals("Hello", moved.subtitle());
        assertEquals(1_500, playing.positionMs());
    }
}
