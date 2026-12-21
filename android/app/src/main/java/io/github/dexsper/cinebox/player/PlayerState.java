package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;

import io.github.dexsper.cinebox.contract.CalledFromRust;

/**
 * What the player shows at one moment. Immutable, so the Rust thread reads
 * one consistent state while the UI thread publishes the next.
 */
public final class PlayerState {
    /** Nothing loaded. */
    static final PlayerState IDLE = new Builder().build();

    private final long positionMs;
    private final long durationMs;
    private final boolean isPaused;
    private final boolean hasEnded;
    private final int videoWidth;
    private final int videoHeight;
    @Nullable
    private final String subtitle;
    private final PlaybackFailure failure;
    @Nullable
    private final String failureMessage;

    private PlayerState(Builder builder) {
        positionMs = builder.positionMs;
        durationMs = builder.durationMs;
        isPaused = builder.isPaused;
        hasEnded = builder.hasEnded;
        videoWidth = builder.videoWidth;
        videoHeight = builder.videoHeight;
        subtitle = builder.subtitle;
        failure = builder.failure;
        failureMessage = builder.failureMessage;
    }

    @CalledFromRust
    public long positionMs() {
        return positionMs;
    }

    /** 0 while unknown. */
    @CalledFromRust
    public long durationMs() {
        return durationMs;
    }

    @CalledFromRust
    public boolean isPaused() {
        return isPaused;
    }

    @CalledFromRust
    public boolean hasEnded() {
        return hasEnded;
    }

    /** Display width, with the pixel aspect ratio applied; 0 while unknown. */
    @CalledFromRust
    public int videoWidth() {
        return videoWidth;
    }

    /** 0 while unknown. */
    @CalledFromRust
    public int videoHeight() {
        return videoHeight;
    }

    /** The text on screen now, lines joined with newlines; {@code null} when there is none. */
    @CalledFromRust
    @Nullable
    public String subtitle() {
        return subtitle;
    }

    /** The {@link PlaybackFailure} code. */
    @CalledFromRust
    public int failure() {
        return failure.code();
    }

    /** ExoPlayer's own words for a failure, for the log. */
    @CalledFromRust
    @Nullable
    public String failureMessage() {
        return failureMessage;
    }

    Builder toBuilder() {
        return new Builder(this);
    }

    static final class Builder {
        private long positionMs;
        private long durationMs;
        private boolean isPaused = true;
        private boolean hasEnded;
        private int videoWidth;
        private int videoHeight;
        @Nullable
        private String subtitle;
        private PlaybackFailure failure = PlaybackFailure.NONE;
        @Nullable
        private String failureMessage;

        Builder() {}

        private Builder(PlayerState state) {
            positionMs = state.positionMs;
            durationMs = state.durationMs;
            isPaused = state.isPaused;
            hasEnded = state.hasEnded;
            videoWidth = state.videoWidth;
            videoHeight = state.videoHeight;
            subtitle = state.subtitle;
            failure = state.failure;
            failureMessage = state.failureMessage;
        }

        Builder setPositionMs(long positionMs) {
            this.positionMs = positionMs;
            return this;
        }

        Builder setDurationMs(long durationMs) {
            this.durationMs = durationMs;
            return this;
        }

        Builder setPaused(boolean isPaused) {
            this.isPaused = isPaused;
            return this;
        }

        Builder setEnded(boolean hasEnded) {
            this.hasEnded = hasEnded;
            return this;
        }

        Builder setVideoSize(int width, int height) {
            videoWidth = width;
            videoHeight = height;
            return this;
        }

        Builder setSubtitle(@Nullable String subtitle) {
            this.subtitle = subtitle;
            return this;
        }

        Builder setFailure(PlaybackFailure failure, @Nullable String message) {
            this.failure = failure;
            failureMessage = message;
            return this;
        }

        PlayerState build() {
            return new PlayerState(this);
        }
    }
}
