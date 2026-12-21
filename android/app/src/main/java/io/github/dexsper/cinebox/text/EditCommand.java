package io.github.dexsper.cinebox.text;

import android.view.KeyEvent;

import androidx.annotation.Nullable;

import java.util.Collections;
import java.util.EnumSet;
import java.util.HashMap;
import java.util.Map;
import java.util.Set;
import java.util.function.Predicate;

/** An edit the keyboard asks the field for by a menu item or a key instead of typing it. */
enum EditCommand {
    DELETE_BACKWARD(FieldEditor::deleteBackward),
    DELETE_FORWARD(FieldEditor::deleteForward),
    SELECT_ALL(FieldEditor::selectAll),
    CUT(FieldEditor::cut),
    COPY(FieldEditor::copy),
    PASTE(FieldEditor::paste);

    /** Everything a field takes. */
    static final Set<EditCommand> ALL = Collections.unmodifiableSet(EnumSet.allOf(EditCommand.class));

    /** What a secret takes: it never reaches the clipboard. */
    static final Set<EditCommand> SECRET = Collections.unmodifiableSet(EnumSet.complementOf(EnumSet.of(CUT, COPY)));

    private static final Map<Integer, EditCommand> BY_MENU_ITEM = new HashMap<>();
    private static final Map<Integer, EditCommand> BY_KEY = new HashMap<>();

    static {
        BY_MENU_ITEM.put(android.R.id.selectAll, SELECT_ALL);
        BY_MENU_ITEM.put(android.R.id.cut, CUT);
        BY_MENU_ITEM.put(android.R.id.copy, COPY);
        BY_MENU_ITEM.put(android.R.id.paste, PASTE);
        BY_MENU_ITEM.put(android.R.id.pasteAsPlainText, PASTE);

        BY_KEY.put(KeyEvent.KEYCODE_DEL, DELETE_BACKWARD);
        BY_KEY.put(KeyEvent.KEYCODE_FORWARD_DEL, DELETE_FORWARD);
    }

    private final Predicate<FieldEditor> edit;

    EditCommand(Predicate<FieldEditor> edit) {
        this.edit = edit;
    }

    /** {@code null} for a menu item the field has no command for. */
    @Nullable
    static EditCommand forMenuItem(int id) {
        return BY_MENU_ITEM.get(id);
    }

    /** {@code null} for a key that types or reaches the app. */
    @Nullable
    static EditCommand forKey(int keyCode) {
        return BY_KEY.get(keyCode);
    }

    /** Whether the field or the clipboard changed. */
    boolean applyTo(FieldEditor editor) {
        return edit.test(editor);
    }
}
