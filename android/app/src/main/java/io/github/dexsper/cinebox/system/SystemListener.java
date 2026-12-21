package io.github.dexsper.cinebox.system;

/** What the system tells the app about its window. Called on the UI thread. */
public interface SystemListener {
    void onInsetsChanged(CoveredInsets insets);

    /** The system Back, which from Android 16 no longer arrives as a key event. */
    void onBack();
}
