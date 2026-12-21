package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;
import androidx.media3.common.C;
import androidx.media3.common.TrackSelectionOverride;
import androidx.media3.common.TrackSelectionParameters;
import androidx.media3.common.Tracks;

/**
 * Tracks the user picked, held until the file's tracks are known. Ids are
 * {@link TrackList}'s. UI thread only.
 */
final class TrackChoices {
    private static final int NO_CHOICE = -1;
    private static final int SUBTITLES_OFF = 0;

    private int audio = NO_CHOICE;
    private int subtitle = NO_CHOICE;

    /** {@code id} counts from 1 among the file's audio tracks. */
    void chooseAudio(int id) {
        audio = id;
    }

    /** {@code id} counts from 1 among the file's subtitle tracks; 0 turns them off. */
    void chooseSubtitle(int id) {
        subtitle = id;
    }

    void clear() {
        audio = NO_CHOICE;
        subtitle = NO_CHOICE;
    }

    /**
     * {@code current} with the pending choices applied, which are then no
     * longer pending; {@code null} while nothing is pending or the tracks are
     * not known yet. An id past the file's tracks is dropped.
     */
    @Nullable
    TrackSelectionParameters applyTo(Tracks tracks, TrackSelectionParameters current) {
        if (!isPending()) {
            return null;
        }

        if (tracks.isEmpty()) {
            return null;
        }

        TrackSelectionParameters.Builder params = current.buildUpon();
        if (audio != NO_CHOICE) {
            override(params, TrackList.find(tracks, C.TRACK_TYPE_AUDIO, audio));
        }

        if (subtitle == SUBTITLES_OFF) {
            params.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true);
        } else if (subtitle != NO_CHOICE) {
            params.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false);
            override(params, TrackList.find(tracks, C.TRACK_TYPE_TEXT, subtitle));
        }

        clear();
        return params.build();
    }

    boolean isPending() {
        if (audio != NO_CHOICE) {
            return true;
        }

        return subtitle != NO_CHOICE;
    }

    private static void override(TrackSelectionParameters.Builder params, @Nullable Tracks.Group group) {
        if (group == null) {
            return;
        }

        params.setOverrideForType(new TrackSelectionOverride(group.getMediaTrackGroup(), 0));
    }
}
