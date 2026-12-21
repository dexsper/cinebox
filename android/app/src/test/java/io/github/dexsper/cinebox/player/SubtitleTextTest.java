package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import android.graphics.Bitmap;

import androidx.media3.common.text.Cue;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import java.util.List;

@RunWith(RobolectricTestRunner.class)
public class SubtitleTextTest {
    private static Cue text(String text) {
        return new Cue.Builder().setText(text).build();
    }

    private static Cue picture() {
        return new Cue.Builder().setBitmap(Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)).build();
    }

    @Test
    public void shouldJoinCuesWithNewlines() {
        assertEquals("- Who?\n- Me.", SubtitleText.of(List.of(text("- Who?"), text("- Me."))));
    }

    @Test
    public void shouldSkipPictureCues() {
        assertEquals("Hello", SubtitleText.of(List.of(picture(), text("Hello"))));
    }

    @Test
    public void shouldBeNullWithoutText() {
        assertNull(SubtitleText.of(List.of()));
        assertNull(SubtitleText.of(List.of(picture())));
    }
}
