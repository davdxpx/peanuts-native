// the app's version as people see it (Home, About, the bottom screen, the update page): a hotfix's fourth number is left out
package dev.peanuts.update;

import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * A hotfix release (0.2.2.1) is the same release as 0.2.2 with a fix: the screens say 0.2.2, and the update page, offering 0.2.2.1 to an app on 0.2.2, says
 * "0.2.2" and "Patch" (Shown.patch). The full version stays where it is read back: logs, build logs, reports, the update check (UpdateCheck) and the release tags.
 */
public final class Shown {
    private Shown() { }

    private static final Pattern HOTFIX = Pattern.compile("(\\d{1,6}\\.\\d{1,6}\\.\\d{1,6})\\.\\d{1,6}(?!\\d)");

    /** The text with each X.Y.Z.W in it as X.Y.Z ("0.2.2.1" and "peanuts-native-0.2.2.1" give "0.2.2" and "peanuts-native-0.2.2"); other text as it is */
    public static String version(String text) {
        if (text == null) return null;
        Matcher m = HOTFIX.matcher(text);
        return m.find() ? m.replaceAll("$1") : text;
    }

    /** An offered version that differs from the installed one only in the hotfix number: the update page calls it a Patch (UpdatePage.offered) */
    public static boolean patch(String offered, String installed) {
        return offered != null && installed != null && !offered.equals(installed) && version(offered).equals(version(installed));
    }
}
