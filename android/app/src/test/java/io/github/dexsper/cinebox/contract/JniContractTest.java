package io.github.dexsper.cinebox.contract;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.json.JSONException;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.net.JarURLConnection;
import java.net.URL;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import java.util.stream.Stream;

/**
 * Checks the Java side against android/jni-contract.json. The Rust side has
 * the same checks (crates/internal/cinebox-android/src/contract/tests.rs).
 */
@RunWith(RobolectricTestRunner.class)
public class JniContractTest {
    @Test
    public void shouldDeclareEveryNativeOfTheContract() throws Exception {
        JSONObject natives = JniContract.load().getJSONObject("natives");
        Class<?> type = javaClass(natives.getString("class"));

        Map<String, String> declared = new TreeMap<>();
        for (Method method : type.getDeclaredMethods()) {
            if (!Modifier.isNative(method.getModifiers())) {
                continue;
            }

            assertTrue(method.getName() + " is static", Modifier.isStatic(method.getModifiers()));
            String overloaded = declared.put(method.getName(), JniContract.descriptor(method));
            assertNull(method.getName() + " is overloaded", overloaded);
        }

        assertEquals(JniContract.strings(natives.getJSONObject("methods")), declared);
    }

    @Test
    public void shouldMarkEveryMethodRustCalls() throws Exception {
        JSONObject calls = JniContract.load().getJSONObject("calls");
        Iterator<String> classes = calls.keys();
        while (classes.hasNext()) {
            String name = classes.next();
            Map<String, String> expected = JniContract.strings(calls.getJSONObject(name));

            assertEquals(name, expected, calledFromRust(javaClass(name)));
        }
    }

    @Test
    public void shouldCodeEveryEnumAsTheContractSays() throws Exception {
        JSONObject codes = JniContract.load().getJSONObject("codes");
        Iterator<String> enums = codes.keys();
        while (enums.hasNext()) {
            String name = enums.next();
            Map<String, Integer> expected = integers(codes.getJSONObject(name));

            assertEquals(name, expected, codesOf(javaClass(name)));
        }
    }

    @Test
    public void shouldListEveryCodedEnumInTheContract() throws Exception {
        Set<String> listed = new TreeSet<>();
        JniContract.load().getJSONObject("codes").keys().forEachRemaining(listed::add);

        assertEquals(listed, codedEnums());
    }

    /** Not initialized: CineboxActivity would load the Rust library. */
    private static Class<?> javaClass(String jniName) throws ClassNotFoundException {
        ClassLoader loader = JniContractTest.class.getClassLoader();
        return Class.forName(jniName.replace('/', '.'), false, loader);
    }

    /** Rust calls them on an object it holds, by name alone. */
    private static Map<String, String> calledFromRust(Class<?> type) {
        Map<String, String> methods = new TreeMap<>();
        for (Method method : type.getDeclaredMethods()) {
            if (!method.isAnnotationPresent(CalledFromRust.class)) {
                continue;
            }

            int modifiers = method.getModifiers();
            assertTrue(method + " is public", Modifier.isPublic(modifiers));
            assertFalse(method + " is static", Modifier.isStatic(modifiers));
            String overloaded = methods.put(method.getName(), JniContract.descriptor(method));
            assertNull(method.getName() + " is overloaded", overloaded);
        }

        return methods;
    }

    /** JNI names of the {@link Coded} enums among the app's classes, which are packed with {@link Coded}. */
    private static Set<String> codedEnums() throws Exception {
        Set<String> names = new TreeSet<>();
        for (String entry : classFilesBeside(Coded.class)) {
            String jniName = entry.substring(0, entry.length() - ".class".length());
            Class<?> type = javaClass(jniName);
            if (type.isEnum() && Coded.class.isAssignableFrom(type)) {
                names.add(jniName);
            }
        }

        return names;
    }

    /** Paths such as {@code a/b/C.class} of the jar or the folder that holds {@code type}. */
    private static List<String> classFilesBeside(Class<?> type) throws Exception {
        URL own = type.getResource(type.getSimpleName() + ".class");
        List<String> entries = new ArrayList<>();
        if (own.getProtocol().equals("jar")) {
            JarURLConnection connection = (JarURLConnection) own.openConnection();
            connection.setUseCaches(false);
            try (JarFile jar = connection.getJarFile()) {
                for (JarEntry entry : Collections.list(jar.entries())) {
                    entries.add(entry.getName());
                }
            }
        } else {
            Path root = Paths.get(own.toURI()).getParent();
            for (int depth = type.getPackage().getName().split("\\.").length; depth > 0; depth--) {
                root = root.getParent();
            }

            try (Stream<Path> files = Files.walk(root)) {
                for (Path file : (Iterable<Path>) files::iterator) {
                    entries.add(root.relativize(file).toString().replace('\\', '/'));
                }
            }
        }

        entries.removeIf(entry -> !entry.endsWith(".class"));
        return entries;
    }

    private static Map<String, Integer> codesOf(Class<?> type) {
        Map<String, Integer> codes = new TreeMap<>();
        for (Object constant : type.getEnumConstants()) {
            codes.put(((Enum<?>) constant).name(), ((Coded) constant).code());
        }

        return codes;
    }

    private static Map<String, Integer> integers(JSONObject entries) throws JSONException {
        Map<String, Integer> values = new TreeMap<>();
        Iterator<String> keys = entries.keys();
        while (keys.hasNext()) {
            String key = keys.next();
            values.put(key, entries.getInt(key));
        }

        return values;
    }
}
