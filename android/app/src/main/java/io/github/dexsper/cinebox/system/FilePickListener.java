package io.github.dexsper.cinebox.system;

/** How picking a file ended; exactly one of these for each. Called on any thread. */
public interface FilePickListener {
    void onFilePicked(String name, byte[] contents);

    /** The user left without a file. */
    void onFilePickCancelled();

    /** The file is larger than asked for, and was not read to its end. */
    void onFileTooBig();

    void onFilePickFailed(String reason);
}
