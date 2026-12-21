package io.github.dexsper.cinebox.media;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.robolectric.Shadows.shadowOf;

import android.media.AudioManager;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.shadows.ShadowAudioManager;

import java.util.List;

@RunWith(RobolectricTestRunner.class)
public class AudioFocusTest {
    private final AudioManager audio = ApplicationProvider.getApplicationContext()
            .getSystemService(AudioManager.class);
    private final ShadowAudioManager system = shadowOf(audio);
    private final RecordingCommands listener = new RecordingCommands();
    private final AudioFocus focus = new AudioFocus(audio, listener);

    private void changeFocus(int change) {
        system.getLastAudioFocusRequest().listener.onAudioFocusChange(change);
    }

    @Test
    public void shouldPauseWhenTheFocusIsRefused() {
        system.setNextFocusRequestResponse(AudioManager.AUDIOFOCUS_REQUEST_FAILED);

        focus.setPlaying(true);

        assertEquals(List.of("PAUSE"), listener.commands);
    }

    @Test
    public void shouldResumeAfterAShortLoss() {
        focus.setPlaying(true);

        changeFocus(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT);
        changeFocus(AudioManager.AUDIOFOCUS_GAIN);

        assertEquals(List.of("PAUSE", "PLAY"), listener.commands);
    }

    @Test
    public void shouldNotResumeWhatWasAlreadyPaused() {
        focus.setPlaying(true);
        focus.setPlaying(false);

        changeFocus(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT);
        changeFocus(AudioManager.AUDIOFOCUS_GAIN);

        assertEquals(List.of("PAUSE"), listener.commands);
    }

    @Test
    public void shouldGiveUpTheFocusAfterALongLoss() {
        focus.setPlaying(true);

        changeFocus(AudioManager.AUDIOFOCUS_LOSS);
        changeFocus(AudioManager.AUDIOFOCUS_GAIN);

        assertEquals(List.of("PAUSE"), listener.commands);
        assertNotNull(system.getLastAbandonedAudioFocusRequest());
    }

    @Test
    public void shouldAskForTheFocusAgainAfterAbandoning() {
        focus.setPlaying(true);
        focus.abandon();
        system.setNextFocusRequestResponse(AudioManager.AUDIOFOCUS_REQUEST_FAILED);

        focus.setPlaying(true);

        assertEquals(List.of("PAUSE"), listener.commands);
    }
}
