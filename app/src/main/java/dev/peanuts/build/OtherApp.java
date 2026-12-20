// an unfinished build another app left in a game's folder (a test app beside the release app, both building from the same game files)
package dev.peanuts.build;

/**
 * Each app's packs live in its own Android/data/&lt;package&gt; folder, which no other app may write. A build job sits beside the game files (&lt;title ID&gt;-work),
 * where every app that builds the game finds it: a job another app left there names a pack in that app's folder, and resuming it stops at the first write
 * (PermissionError, 2026-12-15: 0.2.2.1 resumed a 0.3.0 test app's paused job of Ori and the Blind Forest). Prepare starts its own job instead.
 */
final class OtherApp {
    private OtherApp() { }

    private static final String DATA = "/Android/data/";

    /** The package whose Android/data folder holds this path, null when the path is in no app's folder */
    static String owner(String path) {
        if (path == null) return null;
        int i = path.indexOf(DATA);
        if (i < 0) return null;
        String rest = path.substring(i + DATA.length());
        int s = rest.indexOf('/');
        String pkg = s < 0 ? rest : rest.substring(0, s);
        return pkg.isEmpty() ? null : pkg;
    }

    /** Whether this path is in another app's Android/data folder (a pack this app cannot write) */
    static boolean foreign(String path, String ownPackage) {
        String o = owner(path);
        return o != null && !o.equals(ownPackage);
    }
}
