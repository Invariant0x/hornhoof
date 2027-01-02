// Types any text into the field that has the cursor: through the clipboard, which is then put back.
// Run on the phone by app_process with the text on stdin; nothing is installed. The clipboard service of
// Android is asked directly, as the shell, and its classes are reached by reflection, so a plain JDK
// compiles this. type.dex beside it is rebuilt in this folder by:
//   docker run --rm -v "$PWD:/w" -w /tmp eclipse-temurin:21-jdk sh -c 'curl -fsSLo r8.jar \
//     https://maven.google.com/com/android/tools/r8/8.7.18/r8-8.7.18.jar && javac --release 11 -g:none -d . /w/Type.java \
//     && java -cp r8.jar com.android.tools.r8.D8 --min-api 29 --release *.class && cp classes.dex /w/type.dex'
import java.io.ByteArrayOutputStream;
import java.lang.reflect.Method;

public final class Type {
    private static Object service;

    /** Calls the service's method, whatever its parameters are on this Android: the caller is the shell. */
    private static Object ask(String name, Object clip) throws Exception {
        for (Method method : service.getClass().getMethods()) {
            if (!method.getName().equals(name)) continue;
            Class<?>[] types = method.getParameterTypes();
            Object[] args = new Object[types.length];
            boolean named = false;
            for (int i = 0; i < types.length; i++) {
                if (types[i] == int.class) args[i] = 0; // the first user, the phone itself
                else if (types[i] == String.class && !named) {
                    args[i] = "com.android.shell";
                    named = true;
                } else if (types[i].getName().equals("android.content.ClipData")) args[i] = clip;
            }
            return method.invoke(service, args);
        }
        throw new NoSuchMethodException(name);
    }

    public static void main(String[] args) throws Exception {
        ByteArrayOutputStream said = new ByteArrayOutputStream();
        byte[] piece = new byte[4096];
        for (int n; (n = System.in.read(piece)) > 0; ) said.write(piece, 0, n);
        String text = said.toString("UTF-8");

        Object binder = Class.forName("android.os.ServiceManager")
                .getMethod("getService", String.class)
                .invoke(null, "clipboard");
        service = Class.forName("android.content.IClipboard$Stub")
                .getMethod("asInterface", Class.forName("android.os.IBinder"))
                .invoke(null, binder);
        Object ours = Class.forName("android.content.ClipData")
                .getMethod("newPlainText", CharSequence.class, CharSequence.class)
                .invoke(null, "", text);
        Object former = ask("getPrimaryClip", null);
        ask("setPrimaryClip", ours);

        int code = new ProcessBuilder("input", "keyevent", "KEYCODE_PASTE").inheritIO().start().waitFor();
        // The field reads the clipboard after the key has arrived.
        Thread.sleep(500);
        ask(former == null ? "clearPrimaryClip" : "setPrimaryClip", former);
        System.out.println(former == null ? "clipboard was empty" : "clipboard put back");
        System.exit(code);
    }
}
