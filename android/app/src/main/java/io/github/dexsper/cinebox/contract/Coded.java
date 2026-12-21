package io.github.dexsper.cinebox.contract;

/**
 * An enum whose constants cross the JNI boundary as numbers. The numbers are
 * listed in android/jni-contract.json and never change meaning.
 */
public interface Coded {
    /** The number the Rust side knows this constant by. */
    int code();
}
