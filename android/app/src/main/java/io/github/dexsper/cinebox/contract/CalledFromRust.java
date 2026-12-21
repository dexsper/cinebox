package io.github.dexsper.cinebox.contract;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

/**
 * Marks a method the Rust side calls by name and JNI signature. Each one is
 * listed in android/jni-contract.json, and renaming it or changing its
 * parameters breaks the app at runtime, not at build time.
 */
@Retention(RetentionPolicy.RUNTIME)
@Target(ElementType.METHOD)
public @interface CalledFromRust {}
