package io.github.dexsper.cinebox.player;

import android.app.Activity;
import android.graphics.Rect;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.SurfaceView;
import android.view.View;
import android.widget.FrameLayout;

import androidx.annotation.Nullable;
import androidx.annotation.OptIn;
import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.TrackSelectionParameters;
import androidx.media3.common.Tracks;
import androidx.media3.common.VideoSize;
import androidx.media3.common.text.CueGroup;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.exoplayer.DefaultRenderersFactory;
import androidx.media3.exoplayer.ExoPlayer;

import io.github.dexsper.cinebox.contract.CalledFromRust;

import org.json.JSONException;

import java.util.function.Consumer;

/**
 * The app's video player: Media3 ExoPlayer showing the picture in a SurfaceView
 * below the window, where the Rust side leaves the window clear. Commands come
 * from the Rust thread and run on the main thread; what they change is read
 * back from any thread (crates/internal/cinebox-android/src/player.rs).
 */
@OptIn(markerClass = UnstableApi.class)
public final class VideoPlayer {
    private static final String TAG = "CineboxPlayer";
    private static final String MALFORMED_STREAM = "the stream to play is malformed";
    /** How often the position is refreshed while a stream is loaded. */
    private static final long TICK_MS = 250;

    private final Activity activity;
    private final PictureInPicture pip;
    private final PlayerListener listener;
    private final SurfaceView view;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Runnable tick = this::tick;
    private final TrackChoices choices = new TrackChoices();
    private final VideoDecoderWatcher decoder = new VideoDecoderWatcher();
    @Nullable
    private ExoPlayer player;
    private boolean isReleased;
    /** Where {@link #place} put the picture, in window pixels. */
    @Nullable
    private Rect placed;

    private volatile PlayerState state = PlayerState.IDLE;
    private volatile String tracks = "";

    /** The floating window follows what plays: {@code pip} hears of every change. */
    public VideoPlayer(Activity activity, PictureInPicture pip, PlayerListener listener) {
        this.activity = activity;
        this.pip = pip;
        this.listener = listener;

        view = new UnderlayView(activity);
        view.setVisibility(View.GONE);
    }

    /** Once the activity has its content view: setting that one drops views added before. */
    public void attachView() {
        int match = FrameLayout.LayoutParams.MATCH_PARENT;
        activity.addContentView(view, new FrameLayout.LayoutParams(match, match));
    }

    /** {@code stream} is the JSON of a {@link StreamRequest}. */
    @CalledFromRust
    public void load(String stream) {
        StreamRequest request;
        try {
            request = StreamRequest.parse(stream);
        } catch (JSONException error) {
            // Its message quotes the stream, which can hold cookies.
            Log.e(TAG, MALFORMED_STREAM);
            post(this::failToLoad);
            return;
        }

        post(() -> {
            ExoPlayer exo = getOrCreatePlayer();
            clear();
            view.setVisibility(View.VISIBLE);

            TrackSelectionParameters fresh = exo.getTrackSelectionParameters()
                    .buildUpon()
                    .clearOverrides()
                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                    .build();

            exo.setTrackSelectionParameters(fresh);
            exo.setMediaSource(MediaSources.create(request), startPosition(request));
            exo.prepare();
            exo.setPlayWhenReady(true);

            main.removeCallbacks(tick);
            main.post(tick);
        });
    }

    @CalledFromRust
    public void stop() {
        post(() -> {
            unload();
            listener.onPlayerChanged();
        });
    }

    @CalledFromRust
    public void setPaused(boolean isPaused) {
        withPlayer(exo -> exo.setPlayWhenReady(!isPaused));
    }

    @CalledFromRust
    public void seekTo(long positionMs) {
        withPlayer(exo -> exo.seekTo(Math.max(0, positionMs)));
    }

    @CalledFromRust
    public void seekBy(long deltaMs) {
        withPlayer(exo -> {
            long target = exo.getCurrentPosition() + deltaMs;
            exo.seekTo(Math.max(0, target));
        });
    }

    /** {@code id} counts from 1 among the file's audio tracks. */
    @CalledFromRust
    public void selectAudio(int id) {
        post(() -> {
            choices.chooseAudio(id);
            applyChoices();
        });
    }

    /** {@code id} counts from 1 among the file's subtitle tracks; 0 turns them off. */
    @CalledFromRust
    public void selectSubtitle(int id) {
        post(() -> {
            choices.chooseSubtitle(id);
            applyChoices();
        });
    }

    /** Where the picture goes, in window pixels; it may reach past the window. */
    @CalledFromRust
    public void place(int x, int y, int width, int height) {
        post(() -> {
            FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(width, height);
            params.leftMargin = x;
            params.topMargin = y;
            view.setLayoutParams(params);

            placed = new Rect(x, y, x + width, y + height);
            updatePip();
        });
    }

    public void release() {
        isReleased = true;
        main.removeCallbacks(tick);
        if (player == null) {
            return;
        }

        player.release();
        player = null;
    }

    @CalledFromRust
    public PlayerState state() {
        return state;
    }

    /** See {@link TrackList#describe}. */
    @CalledFromRust
    public String tracks() {
        return tracks;
    }

    @CalledFromRust
    @Nullable
    public String decoderName() {
        return decoder.name();
    }

    /** See {@link VideoDecoderWatcher#describe}. */
    @CalledFromRust
    @Nullable
    public String decoderFormat() {
        return decoder.format();
    }

    /** Commands still queued when the activity goes away are dropped. */
    private void post(Runnable command) {
        main.post(() -> {
            if (isReleased) {
                return;
            }

            command.run();
        });
    }

    /** A command that needs the player, dropped before the first load creates one. */
    private void withPlayer(Consumer<ExoPlayer> command) {
        post(() -> {
            if (player == null) {
                return;
            }

            command.accept(player);
            publish(player);
        });
    }

    private void updatePip() {
        pip.update(isPlaying(), state.videoWidth(), state.videoHeight(), placed);
    }

    /**
     * Playing counts while the stream buffers too, so the window does not come
     * and go with every stall; a failed or finished stream is not playing.
     */
    private boolean isPlaying() {
        if (player == null) {
            return false;
        }

        if (view.getVisibility() != View.VISIBLE) {
            return false;
        }

        if (!player.getPlayWhenReady()) {
            return false;
        }

        int playbackState = player.getPlaybackState();
        return playbackState == Player.STATE_BUFFERING || playbackState == Player.STATE_READY;
    }

    private ExoPlayer getOrCreatePlayer() {
        if (player != null) {
            return player;
        }

        // The device's own decoders and passthrough come first; FFmpeg takes the
        // audio they cannot play: phones rarely decode AC3, E-AC3, DTS or TrueHD.
        DefaultRenderersFactory renderers = new DefaultRenderersFactory(activity)
                .setEnableDecoderFallback(true)
                .setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON);

        AudioAttributes movie = new AudioAttributes.Builder()
                .setUsage(C.USAGE_MEDIA)
                .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
                .build();

        // MediaSessionController holds audio focus for the player; a second
        // request from the same app would take it away from the first.
        player = new ExoPlayer.Builder(activity, renderers)
                .setAudioAttributes(movie, false)
                .build();

        player.setVideoSurfaceView(view);
        player.addListener(new StateListener());
        player.addAnalyticsListener(decoder);

        return player;
    }

    /** The default position is the beginning of a film and the edge of a live stream. */
    private static long startPosition(StreamRequest request) {
        return request.startMs() == 0 ? C.TIME_UNSET : request.startMs();
    }

    private void failToLoad() {
        unload();
        state = state.toBuilder().setFailure(PlaybackFailure.OTHER, MALFORMED_STREAM).build();

        listener.onPlayerChanged();
    }

    private void unload() {
        main.removeCallbacks(tick);
        if (player != null) {
            player.stop();
            player.clearMediaItems();
        }

        clear();
        view.setVisibility(View.GONE);
        updatePip();
    }

    private void returnToLiveEdge() {
        if (player == null) {
            return;
        }

        player.seekToDefaultPosition();
        player.prepare();
    }

    private void clear() {
        choices.clear();
        decoder.clear();
        state = PlayerState.IDLE;
        tracks = "";
    }

    private void tick() {
        if (player == null) {
            return;
        }

        publish(player);
        main.postDelayed(tick, TICK_MS);
    }

    private void publish(Player exo) {
        long duration = exo.getDuration();
        long durationMs = duration == C.TIME_UNSET ? 0 : duration;
        VideoSize size = exo.getVideoSize();
        int width = Math.round(size.width * size.pixelWidthHeightRatio);

        state = state.toBuilder()
                .setPositionMs(exo.getCurrentPosition())
                .setDurationMs(durationMs)
                .setPaused(!exo.getPlayWhenReady())
                .setEnded(exo.getPlaybackState() == Player.STATE_ENDED)
                .setVideoSize(width, size.height)
                .build();
    }

    private void applyChoices() {
        if (player == null) {
            return;
        }

        if (!choices.isPending()) {
            return;
        }

        Tracks tracks = player.getCurrentTracks();
        if (tracks.isEmpty()) {
            return;
        }

        TrackSelectionParameters params = choices.applyTo(tracks, player.getTrackSelectionParameters());
        if (params != null) {
            player.setTrackSelectionParameters(params);
        }
    }

    private final class StateListener implements Player.Listener {
        @Override
        public void onEvents(Player changed, Player.Events events) {
            publish(changed);
            updatePip();

            listener.onPlayerChanged();
        }

        @Override
        public void onTracksChanged(Tracks all) {
            tracks = TrackList.describe(all);
            applyChoices();
        }

        @Override
        public void onCues(CueGroup group) {
            state = state.toBuilder().setSubtitle(SubtitleText.of(group.cues)).build();
        }

        @Override
        public void onPlayerError(PlaybackException error) {
            if (error.errorCode == PlaybackException.ERROR_CODE_BEHIND_LIVE_WINDOW) {
                Log.i(TAG, "fell behind the live window, back to its edge");
                returnToLiveEdge();
                return;
            }

            Log.w(TAG, "playback failed: " + error.getErrorCodeName(), error);
            String message = error.getErrorCodeName() + ": " + error.getMessage();
            state = state.toBuilder().setFailure(PlaybackFailure.of(error.errorCode), message).build();
        }
    }
}
