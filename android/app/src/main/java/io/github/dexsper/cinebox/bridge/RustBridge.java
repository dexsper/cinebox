package io.github.dexsper.cinebox.bridge;

import io.github.dexsper.cinebox.media.MediaCommand;
import io.github.dexsper.cinebox.media.MediaCommandListener;
import io.github.dexsper.cinebox.player.PipState;
import io.github.dexsper.cinebox.player.PlayerListener;
import io.github.dexsper.cinebox.speech.SpeechListener;
import io.github.dexsper.cinebox.system.CoveredInsets;
import io.github.dexsper.cinebox.system.FilePickListener;
import io.github.dexsper.cinebox.system.SystemListener;
import io.github.dexsper.cinebox.text.FieldText;
import io.github.dexsper.cinebox.text.TextInputListener;

/** Hands every event of the app's Java parts to the Rust side, which queues it for its next frame. */
public final class RustBridge
        implements FilePickListener, MediaCommandListener, PlayerListener, SpeechListener, SystemListener,
        TextInputListener {
    private static final double MS_PER_SECOND = 1_000.0;

    @Override
    public void onMediaCommand(MediaCommand command) {
        Natives.onMediaCommand(command.code(), 0);
    }

    @Override
    public void onSeekTo(long positionMs) {
        Natives.onMediaCommand(MediaCommand.SEEK_TO.code(), positionMs / MS_PER_SECOND);
    }

    @Override
    public void onPlayerChanged() {
        Natives.onPlayerChanged();
    }

    @Override
    public void onPictureInPictureChanged(PipState state) {
        Natives.onPictureInPictureChanged(state.code());
    }

    @Override
    public void onListening() {
        Natives.onSpeechListening();
    }

    @Override
    public void onPartial(String text) {
        Natives.onSpeechPartial(text);
    }

    @Override
    public void onResult(String text) {
        Natives.onSpeechResult(text);
    }

    @Override
    public void onEnded() {
        Natives.onSpeechEnded();
    }

    @Override
    public void onInsetsChanged(CoveredInsets insets) {
        Natives.onInsetsChanged(insets.left, insets.top, insets.right, insets.bottom, insets.keyboard);
    }

    @Override
    public void onBack() {
        Natives.onBack();
    }

    @Override
    public void onTextEdited(FieldText field) {
        Natives.onTextEdited(field.text, field.start, field.end);
    }

    @Override
    public void onEditorAction() {
        Natives.onEditorAction();
    }

    @Override
    public void onKeyboardHidden() {
        Natives.onKeyboardHidden();
    }

    @Override
    public void onFilePicked(String name, byte[] contents) {
        Natives.onFilePicked(name, contents);
    }

    @Override
    public void onFilePickCancelled() {
        Natives.onFilePickCancelled();
    }

    @Override
    public void onFileTooBig() {
        Natives.onFileTooBig();
    }

    @Override
    public void onFilePickFailed(String reason) {
        Natives.onFilePickFailed(reason);
    }
}
