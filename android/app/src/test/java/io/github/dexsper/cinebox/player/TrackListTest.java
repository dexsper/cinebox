package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;

import androidx.media3.common.C;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.Tracks;

import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import io.github.dexsper.cinebox.contract.JniContract;

@RunWith(RobolectricTestRunner.class)
public class TrackListTest {
    @Test
    public void shouldDescribeTracksAsTheContractDoes() throws Exception {
        JSONObject golden = JniContract.format("tracks");
        Tracks tracks = TestTracks.fromContract(golden.getJSONArray("tracks"));

        assertEquals(golden.getString("text"), TrackList.describe(tracks));
    }

    @Test
    public void shouldReplaceSeparatorsInsideLabels() {
        Tracks tracks = new TestTracks()
                .add(MimeTypes.AUDIO_AAC, "en", "Director\tcommentary\npart 1", true)
                .build();

        assertEquals("audio\t1\t1\ten\tDirector commentary part 1\n", TrackList.describe(tracks));
    }

    @Test
    public void shouldLeavePictureSubtitlesOutButKeepTheirIds() {
        Tracks tracks = new TestTracks()
                .add(TestTracks.format(MimeTypes.APPLICATION_PGS, null, "en", null), C.FORMAT_HANDLED, false)
                .add(TestTracks.format(MimeTypes.APPLICATION_MEDIA3_CUES, MimeTypes.APPLICATION_VOBSUB, "de", null),
                        C.FORMAT_HANDLED, false)
                .add(MimeTypes.TEXT_VTT, "ru", null, false)
                .build();

        assertEquals("sub\t3\t0\tru\t\n", TrackList.describe(tracks));
    }

    @Test
    public void shouldFindTheGroupByKindAndId() {
        Tracks tracks = new TestTracks()
                .add(MimeTypes.VIDEO_H264, null, null, true)
                .addUnsupported(MimeTypes.AUDIO_AAC)
                .add(MimeTypes.AUDIO_AAC, "ru", null, true)
                .build();

        assertSame(tracks.getGroups().get(2), TrackList.find(tracks, C.TRACK_TYPE_AUDIO, 2));
        assertNull(TrackList.find(tracks, C.TRACK_TYPE_AUDIO, 3));
        assertNull(TrackList.find(tracks, C.TRACK_TYPE_TEXT, 1));
    }
}
