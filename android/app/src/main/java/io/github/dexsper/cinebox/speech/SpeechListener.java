package io.github.dexsper.cinebox.speech;

/** What the recognizer heard. Called on the UI thread. */
public interface SpeechListener {
    /** The microphone is open. */
    void onListening();

    /** A guess at what is being said so far; never empty. */
    void onPartial(String text);

    /** What was said; never empty. Listening has ended. */
    void onResult(String text);

    /** Listening ended without a result: an error, silence, a refused permission, or a stop. */
    void onEnded();
}
