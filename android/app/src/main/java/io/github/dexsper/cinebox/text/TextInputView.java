package io.github.dexsper.cinebox.text;

import android.content.Context;
import android.os.Build;
import android.text.Editable;
import android.text.Selection;
import android.text.SpannableStringBuilder;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

import androidx.annotation.Nullable;

/**
 * An invisible editor the soft keyboard can attach to. NativeActivity has no
 * text view of its own, so without this the keyboard would neither show nor
 * deliver text.
 *
 * <p>It holds a copy of the Rust field being typed. Keyboards read the field
 * back, and typing from a phone (the Google TV remote) sends nothing to a
 * field that will not say what it holds. Every edit goes back to Rust as the
 * whole field; Rust sends its own changes with {@link #update}. UI thread only.
 */
public final class TextInputView extends View {
    private static final FieldText EMPTY = new FieldText("", 0, 0);

    private final InputMethodManager inputMethods;
    private final TextInputListener listener;
    private final Editable text = new SpannableStringBuilder();
    private final FieldEditor editor;
    private TextPurpose purpose = TextPurpose.TEXT;
    private TextAction action = TextAction.DONE;
    private boolean isEditing;
    /** Set while the keyboard asked to be told of every change to the text. */
    @Nullable
    private ExtractedTextRequest monitor;
    /** The field as Rust last knew it. */
    private FieldText reported = EMPTY;

    public TextInputView(Context context, TextInputListener listener) {
        super(context);
        this.listener = listener;
        inputMethods = context.getSystemService(InputMethodManager.class);
        editor = new FieldEditor(text, context);
    }

    public void start(TextPurpose purpose, TextAction action, FieldText field) {
        this.purpose = purpose;
        this.action = action;
        isEditing = true;
        monitor = null;
        replace(field);

        // Focusable only while typing: the system shows the keyboard on its own
        // for a focused editor when the window gains focus.
        setFocusable(true);
        setFocusableInTouchMode(true);
        requestFocus();
        inputMethods.restartInput(this);
        inputMethods.showSoftInput(this, 0);
    }

    /** The field changed on the Rust side, not through the keyboard. */
    public void update(FieldText field) {
        if (!isEditing) {
            return;
        }

        if (field.equals(reported)) {
            return;
        }

        replace(field);
        tellKeyboard();
    }

    public void stop() {
        isEditing = false;
        monitor = null;
        inputMethods.hideSoftInputFromWindow(getWindowToken(), 0);
        clearFocus();
        setFocusable(false);
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return isEditing;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo info) {
        info.inputType = purpose.inputType();
        // Fullscreen (extract) mode would cover the app with the keyboard's
        // own copy of the field.
        info.imeOptions = action.imeAction()
                | EditorInfo.IME_FLAG_NO_FULLSCREEN
                | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
        info.initialSelStart = Selection.getSelectionStart(text);
        info.initialSelEnd = Selection.getSelectionEnd(text);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            info.setInitialSurroundingText(text);
        }

        return new Relay();
    }

    /**
     * Back while typing would only close the keyboard, never reaching the app,
     * and leave the field waiting for a second Back. It ends typing here
     * instead, before the keyboard sees it.
     */
    @Override
    public boolean onKeyPreIme(int keyCode, KeyEvent event) {
        boolean isEndingTyping = isEditing && keyCode == KeyEvent.KEYCODE_BACK;
        if (!isEndingTyping) {
            return super.onKeyPreIme(keyCode, event);
        }

        if (event.getAction() == KeyEvent.ACTION_UP) {
            stop();
            listener.onKeyboardHidden();
        }

        return true;
    }

    private void replace(FieldText field) {
        BaseInputConnection.removeComposingSpans(text);
        text.replace(0, text.length(), field.text);

        int start = CodePoints.toCharIndex(field.text, field.start);
        int end = CodePoints.toCharIndex(field.text, field.end);
        Selection.setSelection(text, start, end);
        reported = field;
    }

    /** After the keyboard's edit settled: what the field holds now, to both sides. */
    private void edited() {
        tellKeyboard();

        FieldText field = field();
        if (field.equals(reported)) {
            return;
        }

        reported = field;
        listener.onTextEdited(field);
    }

    private FieldText field() {
        String value = text.toString();
        int start = CodePoints.toCodePointIndex(value, Selection.getSelectionStart(text));
        int end = CodePoints.toCodePointIndex(value, Selection.getSelectionEnd(text));
        return new FieldText(value, start, end);
    }

    private void tellKeyboard() {
        int start = Selection.getSelectionStart(text);
        int end = Selection.getSelectionEnd(text);
        int composingStart = BaseInputConnection.getComposingSpanStart(text);
        int composingEnd = BaseInputConnection.getComposingSpanEnd(text);
        inputMethods.updateSelection(this, start, end, composingStart, composingEnd);

        if (monitor != null) {
            inputMethods.updateExtractedText(this, monitor.token, extractedText());
        }
    }

    private ExtractedText extractedText() {
        ExtractedText out = new ExtractedText();
        out.text = text.toString();
        out.startOffset = 0;
        out.partialStartOffset = -1;
        out.partialEndOffset = -1;
        out.selectionStart = Selection.getSelectionStart(text);
        out.selectionEnd = Selection.getSelectionEnd(text);
        out.flags = ExtractedText.FLAG_SINGLE_LINE;
        return out;
    }

    /**
     * BaseInputConnection edits {@link #text} itself and wraps each edit in a
     * batch, so the end of the outermost batch is when an edit has settled.
     * An edit asked for by a menu item or a key is an {@link EditCommand},
     * run in a batch of its own. Other keys, such as Enter, reach the app as
     * usual input.
     */
    private final class Relay extends BaseInputConnection {
        private int batches;

        Relay() {
            super(TextInputView.this, true);
        }

        @Override
        public Editable getEditable() {
            return text;
        }

        @Override
        public boolean beginBatchEdit() {
            batches++;
            return true;
        }

        @Override
        public boolean endBatchEdit() {
            if (batches > 0) {
                batches--;
            }

            if (batches == 0) {
                edited();
            }

            return batches > 0;
        }

        @Override
        public boolean setSelection(int start, int end) {
            beginBatchEdit();
            boolean isDone = super.setSelection(start, end);
            endBatchEdit();
            return isDone;
        }

        @Override
        public boolean performContextMenuAction(int id) {
            EditCommand command = EditCommand.forMenuItem(id);
            if (command == null) {
                return false;
            }

            return perform(command);
        }

        @Override
        public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
            if ((flags & GET_EXTRACTED_TEXT_MONITOR) != 0) {
                monitor = request;
            }

            return extractedText();
        }

        /**
         * Backspace and Delete are applied to the copy: in the app they would
         * land after the keyboard's next edit of the copy.
         */
        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            EditCommand command = EditCommand.forKey(event.getKeyCode());
            if (command == null) {
                return super.sendKeyEvent(event);
            }

            if (event.getAction() == KeyEvent.ACTION_DOWN) {
                perform(command);
            }

            // Even with nothing to delete, the key must not reach the app.
            return true;
        }

        @Override
        public boolean performEditorAction(int actionCode) {
            finishComposingText();
            listener.onEditorAction();
            return true;
        }

        private boolean perform(EditCommand command) {
            if (!purpose.commands().contains(command)) {
                return false;
            }

            beginBatchEdit();
            boolean isDone = command.applyTo(editor);
            endBatchEdit();

            return isDone;
        }
    }
}
