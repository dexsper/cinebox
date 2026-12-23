package io.github.dexsper.cinebox.system;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;

import androidx.annotation.Nullable;

import java.io.ByteArrayOutputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.util.concurrent.Executor;

/** The system's own document picker, which needs no permission. UI thread only. */
public final class FilePicker {
    /** The request code of the picker; its result goes to {@link #onResult}. */
    public static final int PICK_REQUEST = 2;

    private static final int CHUNK_BYTES = 64 * 1_024;

    private final Activity activity;
    private final FilePickListener listener;
    /** Where files are read: one may come from the network. */
    private final Executor reader;
    private int maxBytes;
    private boolean isOpen;

    public FilePicker(Activity activity, FilePickListener listener, Executor reader) {
        this.activity = activity;
        this.listener = listener;
        this.reader = reader;
    }

    /** Does nothing while the picker is open already. */
    public void open(int maxBytes) {
        if (isOpen) {
            return;
        }

        // Every type: the system takes a .ts file for a video and may not know .js at all.
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*");

        try {
            activity.startActivityForResult(intent, PICK_REQUEST);
        } catch (ActivityNotFoundException error) {
            listener.onFilePickFailed(reason(error));
            return;
        }

        this.maxBytes = maxBytes;
        isOpen = true;
    }

    /** {@code data} is what the picker answered, if it did. */
    public void onResult(@Nullable Intent data) {
        isOpen = false;

        Uri file = data == null ? null : data.getData();
        if (file == null) {
            listener.onFilePickCancelled();
            return;
        }

        int limit = maxBytes;
        reader.execute(() -> read(file, limit));
    }

    private void read(Uri file, int limit) {
        ContentResolver resolver = activity.getContentResolver();

        try {
            byte[] contents = contents(resolver, file, limit);
            if (contents == null) {
                listener.onFileTooBig();
                return;
            }

            listener.onFilePicked(name(resolver, file), contents);
        } catch (IOException | RuntimeException error) {
            // The app that owns the file answers here, and any of its failures arrives as a runtime exception.
            listener.onFilePickFailed(reason(error));
        }
    }

    /** {@code null} when the file is larger than {@code limit}. */
    @Nullable
    private static byte[] contents(ContentResolver resolver, Uri file, int limit) throws IOException {
        try (InputStream input = resolver.openInputStream(file)) {
            if (input == null) {
                throw new FileNotFoundException(file.toString());
            }

            ByteArrayOutputStream contents = new ByteArrayOutputStream();
            byte[] chunk = new byte[CHUNK_BYTES];
            int read = input.read(chunk);
            while (read != -1) {
                if (read > limit - contents.size()) {
                    return null;
                }

                contents.write(chunk, 0, read);
                read = input.read(chunk);
            }

            return contents.toByteArray();
        }
    }

    private static String name(ContentResolver resolver, Uri file) {
        String[] columns = {OpenableColumns.DISPLAY_NAME};
        try (Cursor cursor = resolver.query(file, columns, null, null, null)) {
            if (cursor != null && cursor.moveToFirst() && !cursor.isNull(0)) {
                return cursor.getString(0);
            }
        }

        String last = file.getLastPathSegment();
        return last == null ? "" : last;
    }

    private static String reason(Exception error) {
        String message = error.getMessage();
        return message == null ? error.getClass().getSimpleName() : message;
    }
}
