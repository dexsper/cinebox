package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import androidx.media3.common.C;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.TrackSelectionOverride;
import androidx.media3.common.TrackSelectionParameters;
import androidx.media3.common.Tracks;
import androidx.test.core.app.ApplicationProvider;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

@RunWith(RobolectricTestRunner.class)
public class TrackChoicesTest {
    private final TrackSelectionParameters defaults =
            TrackSelectionParameters.getDefaults(ApplicationProvider.getApplicationContext());
    private final Tracks tracks = new TestTracks()
            .add(MimeTypes.AUDIO_AAC, "en", null, true)
            .add(MimeTypes.AUDIO_AAC, "ru", null, false)
            .add(MimeTypes.TEXT_VTT, "ru", null, false)
            .build();
    private final TrackChoices choices = new TrackChoices();

    @Test
    public void shouldChangeNothingWithoutAChoice() {
        assertNull(choices.applyTo(tracks, defaults));
    }

    @Test
    public void shouldHoldTheChoiceUntilTracksAreKnown() {
        choices.chooseAudio(2);

        assertNull(choices.applyTo(Tracks.EMPTY, defaults));
        assertNotNull(choices.applyTo(tracks, defaults));
    }

    @Test
    public void shouldOverrideTheChosenAudio() {
        choices.chooseAudio(2);

        TrackSelectionParameters params = choices.applyTo(tracks, defaults);

        Tracks.Group russian = tracks.getGroups().get(1);
        TrackSelectionOverride override = params.overrides.get(russian.getMediaTrackGroup());
        assertNotNull(override);
        assertEquals(0, (int) override.trackIndices.get(0));
    }

    @Test
    public void shouldTurnSubtitlesOffForZero() {
        choices.chooseSubtitle(0);

        TrackSelectionParameters params = choices.applyTo(tracks, defaults);

        assertTrue(params.disabledTrackTypes.contains(C.TRACK_TYPE_TEXT));
    }

    @Test
    public void shouldTurnSubtitlesBackOnForAChosenTrack() {
        TrackSelectionParameters off = defaults.buildUpon().setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build();
        choices.chooseSubtitle(1);

        TrackSelectionParameters params = choices.applyTo(tracks, off);

        assertFalse(params.disabledTrackTypes.contains(C.TRACK_TYPE_TEXT));
        assertTrue(params.overrides.containsKey(tracks.getGroups().get(2).getMediaTrackGroup()));
    }

    @Test
    public void shouldDropAnIdPastTheTracks() {
        choices.chooseAudio(5);

        TrackSelectionParameters params = choices.applyTo(tracks, defaults);

        assertTrue(params.overrides.isEmpty());
    }

    @Test
    public void shouldApplyAChoiceOnce() {
        choices.chooseAudio(1);
        choices.applyTo(tracks, defaults);

        assertNull(choices.applyTo(tracks, defaults));
    }

    @Test
    public void shouldForgetClearedChoices() {
        choices.chooseAudio(1);
        choices.chooseSubtitle(0);
        choices.clear();

        assertNull(choices.applyTo(tracks, defaults));
    }
}
