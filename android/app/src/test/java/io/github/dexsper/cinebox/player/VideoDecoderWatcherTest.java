package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import androidx.media3.common.C;
import androidx.media3.common.ColorInfo;
import androidx.media3.common.Format;
import androidx.media3.common.MimeTypes;

import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import io.github.dexsper.cinebox.contract.JniContract;

@RunWith(RobolectricTestRunner.class)
public class VideoDecoderWatcherTest {
    @Test
    public void shouldDescribeTheFormatAsTheContractDoes() throws Exception {
        JSONObject golden = JniContract.format("decoderFormat");
        Format format = TestTracks.format(MimeTypes.VIDEO_H265, golden.getString("codec"), null, null);

        assertEquals(golden.getString("text"), VideoDecoderWatcher.describe(format));
    }

    @Test
    public void shouldFallBackToTheMimeTypeWithoutCodecs() {
        Format format = TestTracks.format(MimeTypes.VIDEO_AV1, null, null, null);

        assertEquals(MimeTypes.VIDEO_AV1 + "\t", VideoDecoderWatcher.describe(format));
    }

    @Test
    public void shouldAppendTheColourAfterATab() {
        ColorInfo hdr = new ColorInfo.Builder()
                .setColorSpace(C.COLOR_SPACE_BT2020)
                .setColorRange(C.COLOR_RANGE_LIMITED)
                .setColorTransfer(C.COLOR_TRANSFER_ST2084)
                .build();
        Format format = TestTracks.format(MimeTypes.VIDEO_H265, "hvc1.2.4.L153.B0", null, null)
                .buildUpon()
                .setColorInfo(hdr)
                .build();

        assertEquals("hvc1.2.4.L153.B0\t" + hdr.toLogString(), VideoDecoderWatcher.describe(format));
    }

    @Test
    public void shouldForgetTheDecoderOnClear() {
        VideoDecoderWatcher watcher = new VideoDecoderWatcher();
        watcher.onVideoDecoderInitialized(null, "c2.android.hevc.decoder", 0, 0);
        watcher.onVideoInputFormatChanged(null, TestTracks.format(MimeTypes.VIDEO_H265, null, null, null), null);

        watcher.clear();

        assertNull(watcher.name());
        assertNull(watcher.format());
    }
}
