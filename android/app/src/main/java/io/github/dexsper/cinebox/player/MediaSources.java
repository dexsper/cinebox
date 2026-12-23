package io.github.dexsper.cinebox.player;

import android.net.Uri;

import androidx.annotation.OptIn;
import androidx.media3.common.MediaItem;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.exoplayer.source.MediaSource;
import androidx.media3.exoplayer.source.MergingMediaSource;
import androidx.media3.extractor.DefaultExtractorsFactory;

import java.util.ArrayList;
import java.util.List;

/** Builds what ExoPlayer reads a stream from. */
@OptIn(markerClass = UnstableApi.class)
final class MediaSources {
    /** TorrServer can hold a response while it fetches the pieces a read needs. */
    private static final int CONNECT_TIMEOUT_MS = 30_000;
    private static final int READ_TIMEOUT_MS = 60_000;

    private MediaSources() {}

    static MediaSource create(StreamRequest request) {
        DefaultExtractorsFactory extractors = new DefaultExtractorsFactory()
                .setConstantBitrateSeekingEnabled(true);

        DefaultHttpDataSource.Factory http = httpDataSource(request.headers());
        DefaultMediaSourceFactory sources = new DefaultMediaSourceFactory(http, extractors);
        MediaSource video = sources.createMediaSource(videoItem(request));
        String audioUrl = request.audioUrl();
        if (audioUrl == null) {
            return video;
        }

        MediaSource audio = sources.createMediaSource(MediaItem.fromUri(audioUrl));
        return new MergingMediaSource(video, audio);
    }

    /** The picture with its subtitle files, without the separate audio. */
    static MediaItem videoItem(StreamRequest request) {
        List<MediaItem.SubtitleConfiguration> subtitles = new ArrayList<>();
        for (SubtitleFile file : request.subtitles()) {
            subtitles.add(subtitleConfiguration(file));
        }

        return new MediaItem.Builder()
                .setUri(request.url())
                .setMimeType(request.kind().mimeType())
                .setSubtitleConfigurations(subtitles)
                .build();
    }

    private static MediaItem.SubtitleConfiguration subtitleConfiguration(SubtitleFile file) {
        return new MediaItem.SubtitleConfiguration.Builder(Uri.parse(file.url()))
                .setMimeType(file.mimeType())
                .setLanguage(file.language())
                .setLabel(file.title())
                .build();
    }

    private static DefaultHttpDataSource.Factory httpDataSource(String headers) {
        return new DefaultHttpDataSource.Factory()
                .setConnectTimeoutMs(CONNECT_TIMEOUT_MS)
                .setReadTimeoutMs(READ_TIMEOUT_MS)
                .setAllowCrossProtocolRedirects(true)
                .setDefaultRequestProperties(RequestHeaders.parse(headers));
    }
}
