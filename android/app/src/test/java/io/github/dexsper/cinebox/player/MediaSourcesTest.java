package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;

import android.net.Uri;

import androidx.media3.common.MediaItem;
import androidx.media3.common.MimeTypes;
import androidx.media3.exoplayer.source.MediaSource;

import org.json.JSONException;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import io.github.dexsper.cinebox.contract.JniContract;

@RunWith(RobolectricTestRunner.class)
public class MediaSourcesTest {
    private static final String URL = "https://cdn.example.com/watch?id=7";

    @Test
    public void shouldNameTheMimeTypeOfHls() throws Exception {
        MediaItem item = MediaSources.videoItem(request("hls"));

        assertEquals(MimeTypes.APPLICATION_M3U8, item.localConfiguration.mimeType);
    }

    @Test
    public void shouldNameTheMimeTypeOfDash() throws Exception {
        MediaItem item = MediaSources.videoItem(request("dash"));

        assertEquals(MimeTypes.APPLICATION_MPD, item.localConfiguration.mimeType);
    }

    @Test
    public void shouldLeaveUnknownStreamsToTheUrl() throws Exception {
        MediaItem item = MediaSources.videoItem(request("unknown"));

        assertEquals(MediaItem.fromUri(URL), item);
    }

    @Test
    public void shouldLeaveFilesToTheUrl() throws Exception {
        MediaItem item = MediaSources.videoItem(request("file"));

        assertEquals(MediaItem.fromUri(URL), item);
    }

    /** Media3 looks the module up by class name, so a missing one shows only here. */
    @Test
    public void shouldHaveTheHlsModule() throws Exception {
        MediaSource source = MediaSources.create(request("hls"));

        assertEquals("HlsMediaSource", source.getClass().getSimpleName());
    }

    @Test
    public void shouldHaveTheDashModule() throws Exception {
        MediaSource source = MediaSources.create(request("dash"));

        assertEquals("DashMediaSource", source.getClass().getSimpleName());
    }

    @Test
    public void shouldPlaySubtitleFilesAlong() throws Exception {
        JSONObject golden = JniContract.format("stream");
        JSONObject parsed = golden.getJSONObject("parsed").getJSONArray("subtitles").getJSONObject(0);
        StreamRequest request = StreamRequest.parse(golden.getString("text"));

        MediaItem item = MediaSources.videoItem(request);

        MediaItem.SubtitleConfiguration subtitle = item.localConfiguration.subtitleConfigurations.get(0);
        assertEquals(Uri.parse(parsed.getString("url")), subtitle.uri);
        assertEquals(MimeTypes.TEXT_VTT, subtitle.mimeType);
        assertEquals(parsed.getString("lang"), subtitle.language);
        assertEquals(parsed.getString("title"), subtitle.label);
    }

    private static StreamRequest request(String kind) throws JSONException {
        JSONObject json = new JSONObject().put("url", URL).put("kind", kind);
        return StreamRequest.parse(json.toString());
    }
}
