package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import androidx.annotation.Nullable;
import androidx.media3.common.MimeTypes;

import org.json.JSONException;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

@RunWith(RobolectricTestRunner.class)
public class SubtitleFileTest {
    private static final String BARE_URL = "https://cdn.example.com/subtitles?id=7";

    @Test
    public void shouldKnowWebVtt() throws Exception {
        String mimeType = mimeType(BARE_URL, "vtt");

        assertEquals(MimeTypes.TEXT_VTT, mimeType);
    }

    @Test
    public void shouldKnowSubRip() throws Exception {
        String mimeType = mimeType(BARE_URL, "srt");

        assertEquals(MimeTypes.APPLICATION_SUBRIP, mimeType);
    }

    @Test
    public void shouldKnowAdvancedSubStationAlpha() throws Exception {
        String mimeType = mimeType(BARE_URL, "ass");

        assertEquals(MimeTypes.TEXT_SSA, mimeType);
    }

    @Test
    public void shouldKnowSubStationAlpha() throws Exception {
        String mimeType = mimeType(BARE_URL, "ssa");

        assertEquals(MimeTypes.TEXT_SSA, mimeType);
    }

    @Test
    public void shouldKnowTtml() throws Exception {
        String mimeType = mimeType(BARE_URL, "ttml");

        assertEquals(MimeTypes.APPLICATION_TTML, mimeType);
    }

    @Test
    public void shouldIgnoreTheCaseOfTheFormat() throws Exception {
        String mimeType = mimeType(BARE_URL, "SRT");

        assertEquals(MimeTypes.APPLICATION_SUBRIP, mimeType);
    }

    @Test
    public void shouldTellTheMimeTypeByTheExtensionWithoutAFormat() throws Exception {
        String mimeType = mimeType("https://cdn.example.com/ru.full.srt?key=a.vtt", null);

        assertEquals(MimeTypes.APPLICATION_SUBRIP, mimeType);
    }

    @Test
    public void shouldPreferTheFormatToTheExtension() throws Exception {
        String mimeType = mimeType("https://cdn.example.com/ru.srt", "vtt");

        assertEquals(MimeTypes.TEXT_VTT, mimeType);
    }

    @Test
    public void shouldGoByTheExtensionWhenTheFormatIsUnknown() throws Exception {
        String mimeType = mimeType("https://cdn.example.com/ru.vtt", "text");

        assertEquals(MimeTypes.TEXT_VTT, mimeType);
    }

    @Test
    public void shouldKnowNoMimeTypeWithoutAFormatAndAnExtension() throws Exception {
        String mimeType = mimeType(BARE_URL, null);

        assertNull(mimeType);
    }

    @Nullable
    private static String mimeType(String url, @Nullable String format) throws JSONException {
        JSONObject json = new JSONObject().put("url", url).put("format", format);
        return new SubtitleFile(json).mimeType();
    }
}
