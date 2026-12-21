package io.github.dexsper.cinebox.text;

/** What the keyboard did to the field being edited. Called on the UI thread. */
public interface TextInputListener {
    /** The whole field after an edit settled; only sent when it differs from what Rust last knew. */
    void onTextEdited(FieldText field);

    /** The confirm key. */
    void onEditorAction();

    /** Back closed the keyboard, which ends typing. */
    void onKeyboardHidden();
}
