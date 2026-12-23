package io.github.dexsper.cinebox.bridge;

/**
 * Calls into the Rust app. The Rust library registers these methods as it
 * loads (crates/internal/cinebox-android/src/natives.rs); their names and signatures
 * are in android/jni-contract.json. Safe from any thread.
 */
final class Natives {
    private Natives() {}

    /** {@code command} is a {@code MediaCommand} code; {@code seconds} is read only for a seek. */
    static native void onMediaCommand(int command, double seconds);

    static native void onSpeechListening();

    static native void onSpeechPartial(String text);

    static native void onSpeechResult(String text);

    static native void onSpeechEnded();

    /** The whole field after the keyboard's edit; {@code start} and {@code end} count code points. */
    static native void onTextEdited(String text, int start, int end);

    static native void onEditorAction();

    static native void onKeyboardHidden();

    static native void onBack();

    /** The video player has something new to show. */
    static native void onPlayerChanged();

    /** {@code state} is a {@code PipState} code. */
    static native void onPictureInPictureChanged(int state);

    /** Physical pixels, see {@code CoveredInsets}. */
    static native void onInsetsChanged(int left, int top, int right, int bottom, int keyboard);

    static native void onFilePicked(String name, byte[] contents);

    static native void onFilePickCancelled();

    static native void onFileTooBig();

    static native void onFilePickFailed(String reason);
}
