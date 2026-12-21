package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;
import androidx.annotation.OptIn;
import androidx.media3.common.MediaItem;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.exoplayer.source.MediaSource;
import androidx.media3.exoplayer.source.MergingMediaSource;
import androidx.media3.extractor.DefaultExtractorsFactory;

/** Builds what ExoPlayer reads a stream from. */
@OptIn(markerClass = UnstableApi.class)
final class MediaSources {
    /** TorrServer can hold a response while it fetches the pieces a read needs. */
    private static final int CONNECT_TIMEOUT_MS = 30_000;
    private static final int READ_TIMEOUT_MS = 60_000;

    private MediaSources() {}

    /**
     * {@code headers} is sent with every request, see {@link RequestHeaders}.
     * {@code audioUrl} is a separate audio stream played along, or {@code null}.
     */
    static MediaSource create(String url, String headers, @Nullable String audioUrl) {
        DefaultExtractorsFactory extractors = new DefaultExtractorsFactory()
                .setConstantBitrateSeekingEnabled(true);

        DefaultHttpDataSource.Factory http = httpDataSource(headers);
        DefaultMediaSourceFactory sources = new DefaultMediaSourceFactory(http, extractors);
        MediaSource video = sources.createMediaSource(MediaItem.fromUri(url));
        if (audioUrl == null) {
            return video;
        }

        MediaSource audio = sources.createMediaSource(MediaItem.fromUri(audioUrl));
        return new MergingMediaSource(video, audio);
    }

    private static DefaultHttpDataSource.Factory httpDataSource(String headers) {
        return new DefaultHttpDataSource.Factory()
                .setConnectTimeoutMs(CONNECT_TIMEOUT_MS)
                .setReadTimeoutMs(READ_TIMEOUT_MS)
                .setAllowCrossProtocolRedirects(true)
                .setDefaultRequestProperties(RequestHeaders.parse(headers));
    }
}
