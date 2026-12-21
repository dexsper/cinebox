package io.github.dexsper.cinebox.text;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.text.Editable;
import android.text.Selection;
import android.view.inputmethod.BaseInputConnection;

/**
 * Edits of a single-line field that the keyboard asks for by name instead
 * of typing them: deleting, selecting all, and the clipboard.
 *
 * <p>Each edit returns whether it changed the field or the clipboard.
 */
final class FieldEditor {
    private final Editable text;
    private final Context context;
    private final ClipboardManager clipboard;

    FieldEditor(Editable text, Context context) {
        this.text = text;
        this.context = context;
        clipboard = context.getSystemService(ClipboardManager.class);
    }

    boolean deleteBackward() {
        if (hasSelection()) {
            return deleteSelection();
        }

        int end = selectionEnd();
        return delete(previousCodePoint(end), end);
    }

    boolean deleteForward() {
        if (hasSelection()) {
            return deleteSelection();
        }

        int start = selectionStart();
        return delete(start, nextCodePoint(start));
    }

    boolean selectAll() {
        Selection.setSelection(text, 0, text.length());
        return true;
    }

    boolean copy() {
        if (!hasSelection()) {
            return false;
        }

        String picked = text.subSequence(selectionStart(), selectionEnd()).toString();
        clipboard.setPrimaryClip(ClipData.newPlainText(null, picked));
        return true;
    }

    boolean cut() {
        return copy() && deleteSelection();
    }

    boolean paste() {
        ClipData clip = clipboard.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) {
            return false;
        }

        CharSequence pasted = clip.getItemAt(0).coerceToText(context);
        // The field is a single line: line breaks become spaces, as egui pastes them.
        String line = pasted.toString().replace('\r', ' ').replace('\n', ' ');
        int start = selectionStart();
        BaseInputConnection.removeComposingSpans(text);
        text.replace(start, selectionEnd(), line);

        int caret = start + line.length();
        Selection.setSelection(text, caret);
        return true;
    }

    private boolean deleteSelection() {
        return delete(selectionStart(), selectionEnd());
    }

    private boolean delete(int start, int end) {
        if (start == end) {
            return false;
        }

        BaseInputConnection.removeComposingSpans(text);
        text.delete(start, end);
        return true;
    }

    private boolean hasSelection() {
        return selectionStart() != selectionEnd();
    }

    // A selection made backwards has its start after its end.
    private int selectionStart() {
        return Math.min(Selection.getSelectionStart(text), Selection.getSelectionEnd(text));
    }

    private int selectionEnd() {
        return Math.max(Selection.getSelectionStart(text), Selection.getSelectionEnd(text));
    }

    private int previousCodePoint(int index) {
        if (index <= 0) {
            return 0;
        }

        return Character.offsetByCodePoints(text, index, -1);
    }

    private int nextCodePoint(int index) {
        if (index >= text.length()) {
            return text.length();
        }

        return Character.offsetByCodePoints(text, index, 1);
    }
}
