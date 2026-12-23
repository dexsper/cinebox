package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import org.json.JSONException;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import io.github.dexsper.cinebox.contract.JniContract;

@RunWith(RobolectricTestRunner.class)
public class StreamRequestTest {
    private static final String VIDEO_URL = "https://cdn.example.com/video";
    private static final String AUDIO_URL = "https://cdn.example.com/audio";

    @Test
    public void shouldParseAStreamAsTheContractSendsIt() throws Exception {
        JSONObject golden = JniContract.format("stream");
        JSONObject parsed = golden.getJSONObject("parsed");

        StreamRequest request = StreamRequest.parse(golden.getString("text"));

        assertEquals(parsed.getString("url"), request.url());
        assertEquals(parsed.getString("headers"), request.headers());
        assertEquals(parsed.getLong("startMs"), request.startMs());
        assertEquals(StreamKind.HLS, request.kind());
    }

    @Test
    public void shouldParseSubtitleFilesAsTheContractSendsThem() throws Exception {
        JSONObject golden = JniContract.format("stream");
        JSONObject parsed = golden.getJSONObject("parsed").getJSONArray("subtitles").getJSONObject(0);

        StreamRequest request = StreamRequest.parse(golden.getString("text"));

        assertEquals(1, request.subtitles().size());
        SubtitleFile subtitle = request.subtitles().get(0);
        assertEquals(parsed.getString("url"), subtitle.url());
        assertEquals(parsed.getString("lang"), subtitle.language());
        assertEquals(parsed.getString("title"), subtitle.title());
    }

    @Test
    public void shouldReadASeparateAudioStream() throws Exception {
        JSONObject json = new JSONObject().put("url", VIDEO_URL).put("audioUrl", AUDIO_URL);

        StreamRequest request = StreamRequest.parse(json.toString());

        assertEquals(AUDIO_URL, request.audioUrl());
    }

    @Test
    public void shouldDoWithoutTheOptions() throws Exception {
        JSONObject json = new JSONObject().put("url", VIDEO_URL);

        StreamRequest request = StreamRequest.parse(json.toString());

        assertNull(request.audioUrl());
        assertTrue(request.subtitles().isEmpty());
    }

    @Test
    public void shouldRejectMalformedJson() {
        assertThrows(JSONException.class, () -> StreamRequest.parse("{\"url\":"));
    }

    @Test
    public void shouldRejectAStreamWithoutAUrl() {
        assertThrows(JSONException.class, () -> StreamRequest.parse("{\"kind\":\"hls\"}"));
    }
}
