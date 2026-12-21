package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;
import androidx.annotation.OptIn;
import androidx.media3.common.ColorInfo;
import androidx.media3.common.Format;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.exoplayer.DecoderReuseEvaluation;
import androidx.media3.exoplayer.analytics.AnalyticsListener;

import java.util.Objects;

/** The video decoder in use, for the app's playback info. Read from any thread. */
@OptIn(markerClass = UnstableApi.class)
final class VideoDecoderWatcher implements AnalyticsListener {
    @Nullable
    private volatile String name;
    @Nullable
    private volatile String format;

    /** The MediaCodec name, such as {@code c2.android.hevc.decoder}. */
    @Nullable
    String name() {
        return name;
    }

    /** See {@link #describe}. */
    @Nullable
    String format() {
        return format;
    }

    void clear() {
        name = null;
        format = null;
    }

    @Override
    public void onVideoDecoderInitialized(
            EventTime eventTime,
            String decoderName,
            long initializedTimestampMs,
            long initializationDurationMs
    ) {
        name = decoderName;
    }

    @Override
    public void onVideoInputFormatChanged(EventTime eventTime, Format input, DecoderReuseEvaluation reuse) {
        format = describe(input);
    }

    /** The codecs string and the colour description, tab-separated; either may be empty. */
    static String describe(Format format) {
        String codecs = format.codecs != null ? format.codecs : format.sampleMimeType;
        ColorInfo color = format.colorInfo;
        String colorText = color != null ? color.toLogString() : "";
        return Objects.toString(codecs, "") + '\t' + colorText;
    }
}
