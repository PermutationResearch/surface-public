package surface;

import android.app.ActivityThread;
import android.app.UiAutomation;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.HandlerThread;
import android.os.Looper;
import android.util.Base64;
import android.view.accessibility.AccessibilityNodeInfo;
import java.io.BufferedReader;
import java.io.FileOutputStream;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

/**
 * Reads the screen for Surface. `uiautomator dump` starts from nothing each time
 * and always waits a second for the screen to rest. This stays, so it already
 * knows how long the screen has been at rest.
 *
 * Each line in asks for one thing, each line out answers it. It ends when `adb`
 * closes the connection.
 */
public final class Helper {
    /** The screen counts as at rest after this long without a change. */
    private static final long REST_MS = 120;
    /** Longer at first, as some apps only now start to describe their screen. */
    private static final long FIRST_REST_MS = 400;
    /** Something that always moves is read while it does. */
    private static final long REST_LIMIT_MS = 1500;
    /** How long an action may wait for what it started. */
    private static final long SETTLE_LIMIT_MS = 600;
    /** Android lets one program at a time read the screen, so leave it to others. */
    private static final long LET_GO_MS = 60000;
    /** And give its memory back. Surface starts it again when it needs it. */
    private static final long END_MS = 600000;
    private static final int KEEP_OTHER_SERVICES = 1;
    private static final int DEEPEST = 100;

    private static UiAutomation screen;
    private static PackageManager packages;

    public static void main(String[] args) throws Exception {
        final HandlerThread events = new HandlerThread("events");
        events.start();
        final BlockingQueue<String> asked = new LinkedBlockingQueue<>();
        Thread reader = new Thread(() -> {
            try (BufferedReader in = new BufferedReader(new InputStreamReader(System.in))) {
                for (String line; (line = in.readLine()) != null; ) {
                    asked.add(line);
                }
            } catch (Exception closed) {
                // Ends below.
            }
            System.exit(0);
        });
        reader.start();
        FileOutputStream out = new FileOutputStream(java.io.FileDescriptor.out);
        answer(out, "ready");
        while (true) {
            String line = asked.poll(LET_GO_MS, TimeUnit.MILLISECONDS);
            if (line == null) {
                letGo();
                line = asked.poll(END_MS, TimeUnit.MILLISECONDS);
            }
            if (line == null) {
                System.exit(0);
            }
            String reply;
            try {
                if (line.equals("tree")) {
                    String tree = tree(events.getLooper());
                    // Nothing is in front for a moment when a phone wakes.
                    reply = tree == null ? "none" : "ok " + tree;
                } else if (line.equals("apps")) {
                    reply = "ok " + apps();
                } else if (line.startsWith("type ")) {
                    String why = type(events.getLooper(), new String(
                            Base64.decode(line.substring(5), Base64.DEFAULT), StandardCharsets.UTF_8));
                    reply = why == null ? "ok " : "error " + why;
                } else if (line.equals("rest") && screen != null) {
                    rest(REST_MS, SETTLE_LIMIT_MS);
                    reply = "ok ";
                } else {
                    reply = "error cannot do that now";
                }
            } catch (Throwable err) {
                letGo();
                Throwable cause = err.getCause() == null ? err : err.getCause();
                reply = "error " + String.valueOf(cause).replaceAll("\\s+", " ");
            }
            answer(out, reply);
        }
    }

    /** The apps of the home screen as package, tab, name, tab and so on. */
    private static String apps() {
        if (packages == null) {
            Looper.prepareMainLooper();
            Context system = ActivityThread.systemMain().getSystemContext();
            packages = system.getPackageManager();
        }
        StringBuilder all = new StringBuilder();
        Intent home = new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER);
        // Also those that slim mode switched off, as opening one switches it on
        // again. A part that an app keeps off itself is not one of its icons.
        for (ResolveInfo app : packages.queryIntentActivities(home, PackageManager.MATCH_DISABLED_COMPONENTS)) {
            boolean on = app.activityInfo.applicationInfo.enabled;
            if (on ? !shown(app.activityInfo) : !app.activityInfo.enabled) continue;
            all.append(app.activityInfo.packageName).append('\t')
                    .append(String.valueOf(app.loadLabel(packages)).replaceAll("\\s+", " ")).append('\t');
        }
        return all.toString();
    }

    private static boolean shown(ActivityInfo part) {
        int set = packages.getComponentEnabledSetting(new ComponentName(part.packageName, part.name));
        return set == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
                ? part.enabled : set == PackageManager.COMPONENT_ENABLED_STATE_ENABLED;
    }

    private static void answer(FileOutputStream out, String text) throws Exception {
        out.write(("surface " + text + "\n").getBytes(StandardCharsets.UTF_8));
        out.flush();
    }

    private static void connect(Looper looper) throws Exception {
        Object connection = Class.forName("android.app.UiAutomationConnection").getConstructor().newInstance();
        screen = UiAutomation.class
                .getConstructor(Looper.class, Class.forName("android.app.IUiAutomationConnection"))
                .newInstance(looper, connection);
        UiAutomation.class.getMethod("connect", int.class).invoke(screen, KEEP_OTHER_SERVICES);
    }

    private static void letGo() {
        UiAutomation old = screen;
        screen = null;
        if (old != null) {
            try {
                UiAutomation.class.getMethod("disconnect").invoke(old);
            } catch (Exception gone) {
                // Nothing is left to let go of.
            }
        }
    }

    private static String tree(Looper looper) throws Exception {
        begin(looper);
        AccessibilityNodeInfo root = null;
        for (int tries = 0; tries < 10 && root == null; tries++) {
            if (tries > 0) {
                Thread.sleep(50);
            }
            forget();
            root = screen.getRootInActiveWindow();
        }
        if (root == null) {
            return null;
        }
        StringBuilder xml = new StringBuilder(32768).append("<hierarchy>");
        Rect all = new Rect();
        root.getBoundsInScreen(all);
        add(xml, root, all, 0);
        return xml.append("</hierarchy>").toString();
    }

    private static void begin(Looper looper) throws Exception {
        boolean first = screen == null;
        if (first) {
            connect(looper);
        }
        rest(first ? FIRST_REST_MS : REST_MS, REST_LIMIT_MS);
    }

    /**
     * Puts text where the cursor is, or in place of what is selected. Says why
     * not, or null. What the field holds is never part of that.
     */
    private static String type(Looper looper, String text) throws Exception {
        begin(looper);
        AccessibilityNodeInfo field = null;
        for (int tries = 0; tries < 10 && field == null; tries++) {
            if (tries > 0) {
                Thread.sleep(100);
            }
            forget();
            field = screen.findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
        }
        if (field == null || !field.isEditable()) {
            return "no text field has the focus, tap one first";
        }
        String held = held(field);
        if (field.isPassword() && !held.isEmpty()) {
            return "a password field that is not empty takes only plain English letters, digits and signs";
        }
        int from = field.getTextSelectionStart();
        int to = field.getTextSelectionEnd();
        if (from < 0 || to < 0 || from > held.length() || to > held.length()) {
            from = to = held.length();
        }
        int start = Math.min(from, to);
        int end = Math.max(from, to);
        Bundle all = new Bundle();
        all.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,
                held.substring(0, start) + text + held.substring(end));
        if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, all)) {
            return "this field takes only plain English letters, digits and signs";
        }
        // Some apps take it a moment later, or say yes and do nothing.
        boolean taken = false;
        for (int tries = 0; tries < 20 && !taken; tries++) {
            Thread.sleep(tries == 0 ? 0 : 50);
            forget();
            taken = field.refresh() && !held(field).equals(held);
        }
        if (!taken) {
            return "the text did not appear in the field";
        }
        if (end < held.length()) {
            Bundle cursor = new Bundle();
            cursor.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, start + text.length());
            cursor.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, start + text.length());
            field.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, cursor);
        }
        return null;
    }

    /** An empty field can give its hint as its text. */
    private static String held(AccessibilityNodeInfo field) {
        CharSequence text = field.getText();
        return text == null || field.isShowingHintText() ? "" : text.toString();
    }

    private static void rest(long quiet, long limit) {
        try {
            screen.waitForIdle(quiet, limit);
        } catch (TimeoutException moving) {
            // Read it anyway.
        }
    }

    /** Not every app says what changed, so nothing is kept from the last read. */
    private static void forget() {
        try {
            UiAutomation.class.getMethod("clearCache").invoke(screen);
            return;
        } catch (Exception older) {
            // Before Android 14.
        }
        try {
            Class<?> client = Class.forName("android.view.accessibility.AccessibilityInteractionClient");
            Object one = client.getMethod("getInstance").invoke(null);
            client.getMethod("clearCache").invoke(one);
        } catch (Exception unknown) {
            // Android keeps it up to date from the app's own events.
        }
    }

    private static void add(StringBuilder xml, AccessibilityNodeInfo node, Rect shown, int depth) {
        Rect box = new Rect();
        node.getBoundsInScreen(box);
        if (!box.intersect(shown)) {
            box.setEmpty();
        }
        xml.append("<node");
        text(xml, "text", node.getText());
        text(xml, "hint", node.getHintText());
        text(xml, "resource-id", node.getViewIdResourceName());
        text(xml, "class", node.getClassName());
        text(xml, "package", node.getPackageName());
        text(xml, "content-desc", node.getContentDescription());
        is(xml, "checked", node.isChecked());
        is(xml, "clickable", node.isClickable());
        is(xml, "enabled", node.isEnabled());
        is(xml, "focused", node.isFocused());
        is(xml, "scrollable", node.isScrollable());
        is(xml, "password", node.isPassword());
        xml.append(" bounds=\"[").append(box.left).append(',').append(box.top).append("][")
                .append(box.right).append(',').append(box.bottom).append("]\">");
        // What scrolls out of a list can still be in it.
        Rect inner = node.isScrollable() ? box : shown;
        for (int i = 0; depth < DEEPEST && i < node.getChildCount(); i++) {
            AccessibilityNodeInfo child = node.getChild(i);
            if (child != null && child.isVisibleToUser()) {
                add(xml, child, inner, depth + 1);
            }
        }
        xml.append("</node>");
    }

    private static void is(StringBuilder xml, String name, boolean value) {
        if (value) {
            xml.append(' ').append(name).append("=\"true\"");
        }
    }

    private static void text(StringBuilder xml, String name, CharSequence value) {
        if (value == null || value.length() == 0) {
            return;
        }
        xml.append(' ').append(name).append("=\"");
        for (int i = 0; i < value.length(); i++) {
            char ch = value.charAt(i);
            boolean pair = Character.isHighSurrogate(ch) && i + 1 < value.length()
                    && Character.isLowSurrogate(value.charAt(i + 1));
            if (pair) {
                xml.append(ch).append(value.charAt(++i));
            } else if (ch == '&') {
                xml.append("&amp;");
            } else if (ch == '<') {
                xml.append("&lt;");
            } else if (ch == '"') {
                xml.append("&quot;");
            } else if (ch == '\n') {
                xml.append("&#10;");
            } else if (ch < ' ' || Character.isSurrogate(ch) || ch >= '\uFFFE') {
                xml.append(' ');
            } else {
                xml.append(ch);
            }
        }
        xml.append('"');
    }
}