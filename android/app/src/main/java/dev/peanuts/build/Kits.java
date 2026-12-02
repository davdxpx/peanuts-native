package dev.peanuts.build;

import android.content.Context;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.ConnectException;
import java.net.SocketTimeoutException;
import java.net.URL;
import java.net.UnknownHostException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.GeneralSecurityException;
import java.security.KeyFactory;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.security.Signature;
import java.security.spec.X509EncodedKeySpec;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

import javax.net.ssl.HttpsURLConnection;

import dev.nxnative.android.BuildConfig;

/**
 * Build kits (peanuts/docs/BUILD-KITS.md). A remote APK (-PnxKits=remote) carries no game's shader tables: each game's build kit, a zip with what a bundled APK
 * carries for it (dm/games/&lt;title ID&gt;/ and its profiles/ files, at the same paths), is downloaded from the app's own releases when the game is built, checked
 * against the manifest's SHA-256 and kept in files/peanuts/kits/&lt;sha256&gt;.zip. The manifest of this app version comes with the APK (assets/kits/manifest.tsv);
 * a newer one from the releases (a fix) replaces it when it is for this app version. In a bundled APK every method here reads the APK's tools.zip, as before.
 */
public final class Kits {
    private Kits() {}

    /** The kits' release: fixed links on github.com, no API call (the releases API allows 60 calls an hour per address without a token) */
    static final String BASE = "https://github.com/igawa6/peanuts-native/releases/download/kits/";
    /** Where a download may come from: github.com redirects release assets to its object storage */
    static final List<String> HOSTS = Arrays.asList("github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com");
    static final String BAKED = "kits/manifest.tsv", FETCHED = "manifest.tsv";
    // the largest kit is 3 MB and unpacks to 26 MB, its largest play file 0.8 MB (MAX_UNPACKED and MAX_HELD: a kit file no manifest names, uncheckedProblem)
    static final long MAX_KIT = 64L << 20, MAX_UNPACKED = 256L << 20, MAX_HELD = 16L << 20;
    private static final int CONNECT_MS = 8000, READ_MS = 20000, MANIFEST_MS = 4000;

    public static boolean remote() { return "remote".equals(BuildConfig.NX_KITS); }

    static final String ALLOWED = "allowed";

    /**
     * Whether the player allowed downloads of kits (the build card's Allow downloads, Settings › App › Build kits or Mod kits). Until then the app fetches
     * nothing: no manifest, no list, no kit, no check in the background. A kit already on the phone, or a kit file the player picks, needs neither. One answer
     * for build kits and mod kits (ModKits); an APK without the releases' key fetches neither.
     */
    public static boolean allowed(Context c) { return (remote() || ModKits.fetches()) && new File(dir(c), ALLOWED).isFile(); }

    /** Allows or stops downloads of build kits; whether they are allowed now */
    public static boolean allow(Context c, boolean on) {
        File f = new File(dir(c), ALLOWED);
        try { if (on) replace(f, new byte[0]); else Files.deleteIfExists(f.toPath()); }
        catch (IOException e) { /* the answer below says what holds */ }
        return allowed(c);
    }

    /** A manifest row */
    static final class Kit {
        final String titleId, file, sha256, build, play;   // build, play: digests of what a build reads and of what play reads ("" when the manifest has none)
        final String version;
        final long size;
        Kit(String titleId, String version, String file, long size, String sha256, String build, String play) {
            this.titleId = titleId; this.version = version; this.file = file; this.size = size; this.sha256 = sha256; this.build = build; this.play = play;
        }
    }

    /** Progress of a download: bytes so far of total; stopped: the download ends now and its part file goes (a build's never stops) */
    public interface Progress { void at(long done, long total); default boolean stopped() { return false; } }

    /**
     * Where a run of ahead() is, for Settings' Build kits dialog (KitsUi): the wanted kits on the phone of all wanted and their bytes, the kit downloading
     * now and its bytes so far, and at the end why it ended. The run writes it, the dialog reads it; changed() and network() are KitsAhead's
     */
    public static class Tally implements Progress {
        public enum End { ALL, FAILED, OFFLINE, METERED, STOPPED, OFF }
        public volatile int have, of, failed;
        public volatile long haveBytes, ofBytes, part;
        public volatile String now;      // the title ID whose kit downloads now, null between kits
        public volatile End end;         // null while it runs
        public volatile boolean stop;    // Cancel: the kit downloading now is dropped, its part file deleted (download)

        public long bytes() { return haveBytes + part; }
        /** The bar, 0 to 1000: by bytes (the manifest names each kit's size) */
        public int permille() { return ofBytes <= 0 ? 0 : (int) Math.min(1000, bytes() * 1000 / ofBytes); }

        void plan(long[] s) { have = (int) s[0]; of = (int) s[1]; haveBytes = s[2]; ofBytes = s[3]; changed(); }
        void got(long size) { have++; haveBytes += size; part = 0; now = null; changed(); }
        void missed() { failed++; part = 0; now = null; changed(); }
        void end(End e) { part = 0; now = null; end = e; changed(); }
        @Override public void at(long done, long total) { part = done; changed(); }
        @Override public boolean stopped() { return stop; }
        protected void changed() {}
        /** Whether the next kit may come over this network (KitsAhead: on Wi-Fi, or with Use mobile data) */
        protected boolean network() { return true; }
    }

    /** Lines for the build log */
    public interface Log { void line(String s); }

    /**
     * A manifest's kits by title ID, or null when text is not a format 1 manifest of app (the first line: "# build kits", "format 1", "app &lt;version&gt;"; then one
     * row a kit: title ID, version, file, size, SHA-256, and the digests of its build files and of its play files). A row that is not well formed makes the whole
     * manifest null: a damaged file is never half used.
     */
    static Map<String, Kit> parse(String text, String app) {
        if (text == null) return null;
        String[] lines = text.split("\n");
        List<String> head = Arrays.asList(lines[0].split("\t"));
        if (!head.contains("# build kits") || !head.contains("format 1") || !head.contains("app " + app)) return null;
        Map<String, Kit> out = new HashMap<>();
        for (String l : lines) {
            if (l.isEmpty() || l.startsWith("#")) continue;
            String[] c = l.split("\t");
            if (c.length < 5 || !c[0].matches("[0-9A-F]{16}") || !KitNotes.VERSION.matcher(c[1]).matches() || !c[2].matches("kit-[0-9A-F]{16}-[0-9a-f]{12}\\.zip")
                    || !c[3].matches("[1-9][0-9]{0,9}") || !c[4].matches("[0-9a-f]{64}")) return null;
            String build = c.length > 6 ? c[5] : "", play = c.length > 6 ? c[6] : "";
            if (c.length > 6 && !(build.matches("[0-9a-f]{64}") && play.matches("[0-9a-f]{64}"))) return null;
            if (!c[2].equals("kit-" + c[0] + "-" + c[4].substring(0, 12) + ".zip") || Long.parseLong(c[3]) > MAX_KIT) return null;   // another game's kit, or a download without end
            out.put(c[0], new Kit(c[0], c[1], c[2], Long.parseLong(c[3]), c[4], build, play));
        }
        return out;
    }

    static File dir(Context c) { return new File(c.getFilesDir(), "peanuts/kits"); }

    static final String HISTORY = "history.tsv", BAKED_HISTORY = "kits/history.tsv", INDEX = "index.tsv";

    /**
     * The game index the launcher reads (Profile.all, BuildConfig.NX_PROFILES's rows), with the rows of the releases' kits-index-&lt;version&gt;.tsv of this app
     * version in place of the APK's: a fix release can add a game version (a new build row in game.tsv) or change what Home and the sheet show of a game,
     * with no app update. Only rows of games the APK has are taken (a game is never added this way), in the APK's order; read once a process (Profile caches
     * it), so a newer index counts from the next start. A bundled APK, or no fetched index: the APK's table as it is.
     */
    public static String index(String apkTable) {
        if (!remote() || app == null) return apkTable;
        File f = new File(dir(app), INDEX);
        if (!f.isFile()) return apkTable;
        try { return overlay(apkTable, new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8), BuildConfig.VERSION_NAME); }
        catch (IOException e) { return apkTable; }
    }

    /** index(): the APK's table with the fetched rows of its games in place; the APK's table when fetched is not an index of this app version */
    static String overlay(String apkTable, String fetched, String appVersion) {
        String[] lines = fetched.split("\n");
        List<String> head = Arrays.asList(lines[0].split("\t"));
        if (!head.contains("# build kit index") || !head.contains("format 1") || !head.contains("app " + appVersion)) return apkTable;
        Map<String, String> rows = new HashMap<>();
        for (String l : lines) {
            if (l.startsWith("#")) continue;
            String[] c = l.split("\t", -1);
            if (c.length >= 5 && c[0].matches("[0-9A-F]{16}")) rows.put(c[0], l);
        }
        StringBuilder out = new StringBuilder();
        for (String l : apkTable.split("\n")) {
            int t = l.indexOf('\t');
            String id = t > 0 ? l.substring(0, t) : "";
            String r = rows.get(id);
            boolean same = r != null && r.split("\t", -1).length == l.split("\t", -1).length;
            out.append(out.length() > 0 ? "\n" : "").append(same ? r : l);
        }
        return out.toString();
    }

    private static volatile Context app;   // the application, for index(): Profile has no Context

    /** The application context index() reads the fetched index with (NxApp, first in every process of the app) */
    public static void attach(Context c) { if (app == null && c != null) app = c.getApplicationContext(); }

    /**
     * A history's versions by title ID, newest first, or null when text is not one ("# build kit history", "format 1" on its first line). Its rows: version (title ID,
     * "-", version, date, app version) and that version's notes ({@link KitNotes#note}) below it. A row that is not well formed, or of a kind this app does not know,
     * is left out, the others stay
     */
    static Map<String, List<KitNotes.Version>> parseHistory(String text) {
        if (text == null) return null;
        String[] lines = text.split("\n");
        List<String> head = Arrays.asList(lines[0].split("\t"));
        if (!head.contains("# build kit history") || !head.contains("format 1")) return null;
        Map<String, List<KitNotes.Version>> out = new HashMap<>();
        for (String l : lines) {
            String[] c = l.split("\t", -1);
            if (c.length < 6 || !c[1].matches("[0-9A-F]{16}") || !KitNotes.VERSION.matcher(c[3]).matches()) continue;
            List<KitNotes.Version> game = out.computeIfAbsent(c[1], x -> new java.util.ArrayList<>());
            if (c[0].equals("version") && c[4].matches("\\d{4}-\\d{2}-\\d{2}")) game.add(new KitNotes.Version(c[3], c[4], c[5]));
            KitNotes.Note n = c[0].equals("note") ? KitNotes.note(c) : null;
            if (n != null) for (KitNotes.Version v : game) if (v.version.equals(n.version)) { v.notes.add(n); break; }
        }
        for (List<KitNotes.Version> game : out.values()) {
            game.removeIf(v -> v.notes.isEmpty());
            game.sort((x, y) -> KitNotes.compare(y.version, x.version));
        }
        return out;
    }

    /** The game's versions, newest first: those the releases' history has (fetched), else the APK's; empty when neither has the game */
    public static List<KitNotes.Version> history(Context c, String titleId) {
        Map<String, List<KitNotes.Version>> all = null;
        File f = new File(dir(c), HISTORY);
        if (f.isFile()) {
            try { all = parseHistory(new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8)); } catch (IOException e) { all = null; }
        }
        if (all == null) {
            try (InputStream in = c.getAssets().open(BAKED_HISTORY)) { all = parseHistory(text(in)); } catch (IOException e) { all = null; }
        }
        List<KitNotes.Version> out = all == null ? null : all.get(titleId);
        return out == null ? new java.util.ArrayList<>() : out;
    }

    /** The version of the kit a pack was built with (its kit record), "" when it keeps none or the kit was a kit file that is not checked */
    public static String keptVersion(File pack) {
        File f = kept(pack, RECORD);
        if (f == null) return "";
        try {
            for (String l : new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8).split("\n")) if (l.startsWith("version\t")) return l.substring(8);
        } catch (IOException e) { return ""; }
        return "";
    }

    /** This app version's manifest: the one fetched from the releases when it is for this version, else the APK's own */
    static Map<String, Kit> manifest(Context c) {
        Map<String, Kit> m = null;
        File f = new File(dir(c), FETCHED);
        if (f.isFile()) {
            try { m = parse(new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8), BuildConfig.VERSION_NAME); } catch (IOException e) { m = null; }
        }
        return m != null ? m : baked(c);
    }

    static Map<String, Kit> baked(Context c) {
        try (InputStream in = c.getAssets().open(BAKED)) {
            Map<String, Kit> m = parse(text(in), BuildConfig.VERSION_NAME);
            return m != null ? m : new HashMap<>();
        } catch (IOException e) {
            return new HashMap<>();
        }
    }

    /**
     * The game's kit in the cache: a kit file that is not checked, else the one its last build took (pinned), else the one the manifest names; null when it is
     * not there (or in a bundled APK)
     */
    public static File kit(Context c, String titleId) {
        if (!remote()) return null;
        File own = unchecked(c, titleId);
        if (own.isFile()) return own;
        Kit p = pinned(c, titleId);
        if (p != null && cached(c, p).isFile()) return cached(c, p);
        Kit k = manifest(c).get(titleId);
        File f = k == null ? null : cached(c, k);
        return f != null && f.isFile() ? f : null;
    }

    static File cached(Context c, Kit k) { return new File(dir(c), k.sha256 + ".zip"); }

    /**
     * The kit a game's build took (fetch), pinned in pin-&lt;title ID&gt;.tsv (a manifest of one row): the packer, the table readers and the pack's record use
     * that kit, whatever manifest a background check brings meanwhile. A pin of another app version counts for nothing (parse).
     */
    static void pin(Context c, Kit k) throws IOException {
        replace(new File(dir(c), "pin-" + k.titleId + ".tsv"), ("# build kits\tformat 1\tapp " + BuildConfig.VERSION_NAME + "\n" + k.titleId + "\t" + k.version + "\t" + k.file
                + "\t" + k.size + "\t" + k.sha256 + (k.build.isEmpty() ? "" : "\t" + k.build + "\t" + k.play) + "\n").getBytes(StandardCharsets.UTF_8));
    }

    static Kit pinned(Context c, String titleId) {
        File f = new File(dir(c), "pin-" + titleId + ".tsv");
        if (!f.isFile()) return null;
        try {
            Map<String, Kit> m = parse(new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8), BuildConfig.VERSION_NAME);
            return m == null ? null : m.get(titleId);
        } catch (IOException e) { return null; }
    }

    /** The game's tables as a zip with dm/games/&lt;title ID&gt;/ paths: its cached kit, or the APK's tools.zip in a bundled APK */
    public static InputStream tables(Context c, String titleId) throws IOException {
        if (!remote()) return c.getAssets().open("pack/tools.zip");
        File f = kit(c, titleId);
        if (f == null) throw new FileNotFoundException("no build kit for " + titleId + " on this phone");
        return new FileInputStream(f);
    }

    /**
     * Makes sure the game's kit is in the cache before a build (BuildService's first step): a newer manifest from the releases first (a fix; a short try, the
     * one in hand otherwise), then the kit when the cache lacks it. A failure stops the build before anything is written, as a {@link BuildListener.Failure}
     * with {@link BuildListener#NO_KIT} and words for the card.
     */
    public static File fetch(Context c, String titleId, String name, Progress p, Log log) throws IOException {
        if (!remote()) return null;
        if (unchecked(c, titleId).isFile()) { log.line("build kit: a kit file that is not checked (no code, the app's own game.tsv), picked on this phone"); return unchecked(c, titleId); }
        boolean reached = refresh(c, log);
        Kit k = manifest(c).get(titleId);
        if (k == null) throw new BuildListener.Failure("This app version has no build kit for " + name + ". Update the app, then build it again.", BuildListener.OTHER);
        File f = cached(c, k);
        if (f.isFile() && matches(f, k.sha256)) { log.line("build kit: " + k.file + " (" + k.version + ") in the cache, checked"); pin(c, k); return f; }
        if (f.isFile()) { log.line("build kit: " + k.file + " in the cache does not match its SHA-256: downloading it again"); f.delete(); }
        FELL_BACK.remove(titleId);
        Kit before = pinned(c, titleId);   // the kit the game's last build took: when a newer one (a fix) cannot be downloaded now, the build takes that one
        boolean beforeHere = before != null && !before.sha256.equals(k.sha256) && cached(c, before).isFile() && matches(cached(c, before), before.sha256);
        if (!reached) {   // say so now, not after a download's own timeout
            if (beforeHere) return olderKit(c, before, log, allowed(c) ? "there is no internet" : "downloads are not allowed");
            if (!allowed(c))
                throw new BuildListener.Failure("Building " + name + " needs its build kit (" + BuildLogBundle.size(k.size) + ") from Peanuts Native's releases on GitHub. "
                        + "Nothing is downloaded until you allow it, so nothing was started. Tap Allow build kit downloads, or use a kit file.", BuildListener.NO_KIT);
            throw new BuildListener.Failure("Building " + name + " needs its build kit (" + BuildLogBundle.size(k.size) + ") once. There is no internet now, so nothing was started. "
                    + "Connect and tap Try again, or use a kit file.", BuildListener.NO_KIT);
        }
        log.line("build kit: downloading " + k.file + ", " + k.size + " bytes");
        try {
            try { download(c, k, p); }
            catch (Mismatch e) { log.line("build kit: " + e.getMessage() + ", downloading it once more"); download(c, k, p); }
        } catch (Mismatch e) {
            log.line("build kit: " + e.getMessage());
            if (beforeHere) return olderKit(c, before, log, "it did not match its checksum");
            throw new BuildListener.Failure("The build kit for " + name + " did not match its checksum, so it was not used. Nothing was changed. Try again later.", BuildListener.NO_KIT);
        } catch (Busy e) {
            log.line("build kit: " + e.getMessage());
            if (beforeHere) return olderKit(c, before, log, "GitHub is busy");
            throw new BuildListener.Failure("GitHub is busy, so the build kit was not downloaded. Nothing was changed. Try again in a few minutes.", BuildListener.NO_KIT);
        } catch (IOException e) {
            log.line("build kit: " + e);
            if (beforeHere) return olderKit(c, before, log, offline(e) ? "there is no internet" : "it could not be downloaded");
            throw new BuildListener.Failure("Building " + name + " needs its build kit (" + BuildLogBundle.size(k.size) + ") once. "
                    + (offline(e) ? "There is no internet now" : "It could not be downloaded") + ", so nothing was started. Connect and tap Try again, or use a kit file.", BuildListener.NO_KIT);
        }
        log.line("build kit: " + k.file + " checked (SHA-256 " + k.sha256 + ")");
        pin(c, k);
        return f;
    }

    /** Games whose last fetch took the previous kit because the newer one could not be downloaded (fellBack: the build card says so) */
    private static final java.util.Set<String> FELL_BACK = java.util.concurrent.ConcurrentHashMap.newKeySet();

    private static File olderKit(Context c, Kit before, Log log, String why) {
        log.line("build kit: the newer kit was not downloaded (" + why + "): building with the previous one, " + before.file + " (" + before.version + ")");
        FELL_BACK.add(before.titleId);
        return cached(c, before);   // stays pinned: the pack records the kit it was built with, so the cover still offers the newer one
    }

    /** Whether the game's last fetch took its previous kit (the newer one could not be downloaded) */
    public static boolean fellBack(String titleId) { return FELL_BACK.contains(titleId); }

    /** What the build card adds about the kit a build took: a kit file that is not checked, or the previous kit because the newer one was not downloaded */
    public static String builtWith(Context c, String titleId) {
        return (isUnchecked(c, titleId) ? " Built with a build kit that is not checked." : "")
                + (fellBack(titleId) ? " Built with the previous build kit. The newer one could not be downloaded." : "");
    }

    /** After an app update: the kits no manifest of this version names go (packs keep what they play with, and a rebuild takes this version's kit) */
    static int prune(Context c) {
        java.util.Set<String> keep = new java.util.HashSet<>();
        for (Map<String, Kit> m : Arrays.asList(manifest(c), baked(c))) for (Kit k : m.values()) keep.add(k.sha256 + ".zip");
        File[] pins = dir(c).listFiles((d, n) -> n.startsWith("pin-") && n.endsWith(".tsv"));
        if (pins != null) for (File f : pins) {   // a build's kit stays while its pin is of this app version (pinned: another version's counts for nothing)
            Kit p = pinned(c, f.getName().substring(4, f.getName().length() - 4));
            if (p != null) keep.add(p.sha256 + ".zip"); else f.delete();
        }
        File[] l = dir(c).listFiles((d, n) -> n.matches("[0-9a-f]{64}\\.zip") && !keep.contains(n));
        int n = 0;
        if (l != null) for (File f : l) if (f.delete()) n++;
        // and part files a download or write left when its process ended mid-way (an hour old: never one that is being written)
        long old = System.currentTimeMillis() - 3600_000L;
        File[] parts = dir(c).listFiles((d, name) -> name.startsWith("part-") && name.endsWith(".part"));
        if (parts != null) for (File f : parts) if (f.lastModified() < old) f.delete();
        return n;
    }

    /** The game's kit in the cache, downloaded when it is not (no build words: KitsAhead's fixes); false when the manifest has none for it */
    static boolean ensure(Context c, String titleId, Log log) throws IOException {
        Kit k = manifest(c).get(titleId);
        if (k == null) return false;
        if (!cached(c, k).isFile()) { download(c, k, null); log.line("build kits: " + k.file + " downloaded"); }
        pin(c, k);   // a fix of the play files: the pack's play files come from this kit now (keep)
        return true;
    }

    /**
     * Kits ready ahead (KitsAhead): this version's newest manifest, then each listed game's kit the cache lacks; one that fails waits for the next check. t: where
     * it is, and why it ended
     */
    static void ahead(Context c, java.util.Collection<String> titleIds, Log log) { ahead(c, titleIds, log, new Tally()); }   // Build all (BuildService), as before

    static void ahead(Context c, java.util.Collection<String> titleIds, Log log, Tally t) {
        if (!allowed(c) || !remote()) { t.end(Tally.End.OFF); return; }
        if (!refresh(c, log)) { log.line("build kits ahead: no internet: the next check"); t.end(Tally.End.OFFLINE); return; }
        Map<String, Kit> m = manifest(c);
        t.plan(status(c, titleIds));
        int got = 0, failed = 0;
        Tally.End end = null;
        for (String id : titleIds) {
            Kit k = m.get(id);
            if (k == null || cached(c, k).isFile()) continue;
            end = t.stop || Thread.currentThread().isInterrupted() ? Tally.End.STOPPED : !allowed(c) ? Tally.End.OFF : !t.network() ? Tally.End.METERED : null;
            if (end != null) break;
            t.now = id;
            t.at(0, k.size);
            try { download(c, k, t); got++; t.got(k.size); }
            catch (IOException e) {
                if (t.stop) { end = Tally.End.STOPPED; break; }   // its part file went with it (download)
                failed++;
                t.missed();
                log.line("build kits ahead: " + k.file + ": " + e.getMessage());
                if (offline(e)) { end = Tally.End.OFFLINE; break; }   // the network went: the others wait for the next check, not a timeout each
            }
        }
        log.line("build kits ahead: " + got + " downloaded" + (failed > 0 ? ", " + failed + " not now" : "") + (end != null ? ", " + end : ""));
        t.end(end != null ? end : failed > 0 ? Tally.End.FAILED : Tally.End.ALL);
    }

    /** How many of these games' kits are on the phone, of how many the manifest has, and the bytes of each part: {have, of, haveBytes, ofBytes} */
    public static long[] status(Context c, java.util.Collection<String> titleIds) {
        Map<String, Kit> m = manifest(c);
        long[] s = new long[4];
        for (String id : titleIds) {
            Kit k = m.get(id);
            if (k == null) continue;
            s[1]++; s[3] += k.size;
            if (cached(c, k).isFile()) { s[0]++; s[2] += k.size; }
        }
        return s;
    }

    /** Every game of this version's manifest */
    public static java.util.Set<String> all(Context c) { return manifest(c).keySet(); }

    /**
     * Fetches this version's manifest from the releases (a fix replaces it there), the history and the index, and keeps each one the releases' key signed
     * (signed) that is well formed and for this app version; the one in hand otherwise. False when nothing could be reached: downloads are not allowed
     * (allowed), or there is no internet (no address, no connection, a timeout), so a download would fail too
     */
    static boolean refresh(Context c, Log log) {
        if (!remote()) return false;
        if (!allowed(c)) { log.line("build kits: downloads are not allowed (Settings › App › Build kits): nothing fetched"); return false; }
        try {
            byte[] b = fetchSigned("kits-" + BuildConfig.VERSION_NAME + ".tsv", 1 << 20);
            if (parse(new String(b, StandardCharsets.UTF_8), BuildConfig.VERSION_NAME) == null) log.line("build kits: the releases' manifest is not one for " + BuildConfig.VERSION_NAME + ": kept the one in hand");
            else replace(new File(dir(c), FETCHED), b);
        } catch (IOException e) {
            log.line("build kits: manifest not fetched (" + e.getMessage() + "): the one in hand");
            if (offline(e)) return false;
        }
        // and the games' build kit history beside it (What's new): one file for every game, the same for everyone
        try {
            byte[] b = fetchSigned("kits-history.tsv", 4 << 20);
            if (parseHistory(new String(b, StandardCharsets.UTF_8)) == null) log.line("build kits: the releases' history is not one: kept the one in hand");
            else replace(new File(dir(c), HISTORY), b);
        } catch (IOException e) {
            log.line("build kits: history not fetched (" + e.getMessage() + ")");
        }
        // and this version's game index (a fix that adds a game version: Profile.all from the next start)
        try {
            byte[] b = fetchSigned("kits-index-" + BuildConfig.VERSION_NAME + ".tsv", 4 << 20);
            String text = new String(b, StandardCharsets.UTF_8);
            if (!text.startsWith("# build kit index") || !Arrays.asList(text.split("\n")[0].split("\t")).contains("app " + BuildConfig.VERSION_NAME))
                log.line("build kits: the releases' index is not one for " + BuildConfig.VERSION_NAME + ": kept the one in hand");
            else replace(new File(dir(c), INDEX), b);
        } catch (IOException e) {
            log.line("build kits: index not fetched (" + e.getMessage() + ")");
        }
        return true;
    }

    /** A file of the kits release and its signature beside it (name.sig): its bytes when the releases' key signed them, an IOException otherwise */
    static byte[] fetchSigned(String name, int max) throws IOException {
        byte[] b = get(name, max), sig = get(name + ".sig", 1 << 10);
        if (!signed(b, sig, BuildConfig.NX_KITS_KEY)) throw new IOException(name + " is not signed with the releases' key");
        return b;
    }

    /** A file of the kits release of this many bytes; its checksum is the caller's to check (ModKits.take) */
    static byte[] fetch(String name, int size) throws IOException {
        HttpsURLConnection conn = open(BASE + name, CONNECT_MS, READ_MS, false);
        try (InputStream in = conn.getInputStream()) {
            byte[] b = readAll(in, size);
            if (b == null) throw new IOException(name + " is larger than its list says");
            return b;
        } finally { conn.disconnect(); }
    }

    private static byte[] get(String name, int max) throws IOException {
        HttpsURLConnection conn = open(BASE + name + "?t=" + System.currentTimeMillis(), MANIFEST_MS, MANIFEST_MS, true);   // its own cache key each time: never an old copy from a cache on the way
        try (InputStream in = conn.getInputStream()) {
            byte[] b = readAll(in, max);
            if (b == null) throw new IOException(name + " is larger than " + max + " bytes");
            return b;
        } finally { conn.disconnect(); }
    }

    /**
     * Whether key signed text: the releases' public key (X.509, base64: BuildConfig.NX_KITS_KEY, from peanuts/kits/signing-key.pub), ECDSA P-256 over
     * SHA-256, the signature in DER as openssl writes it (kits.py sign). No key, no signature: false
     */
    static boolean signed(byte[] text, byte[] sig, String key) {
        if (text == null || sig == null || key == null || key.isEmpty()) return false;
        try {
            Signature s = Signature.getInstance("SHA256withECDSA");
            s.initVerify(KeyFactory.getInstance("EC").generatePublic(new X509EncodedKeySpec(java.util.Base64.getDecoder().decode(key))));
            s.update(text);
            return s.verify(sig);
        } catch (GeneralSecurityException | IllegalArgumentException e) { return false; }
    }

    private static final class Mismatch extends IOException { Mismatch(String m) { super(m); } }
    private static final class Busy extends IOException { Busy(String m) { super(m); } }

    private static void download(Context c, Kit k, Progress p) throws IOException {
        if (!allowed(c)) throw new IOException("downloads of build kits are not allowed");
        File part = partOf(dir(c), k.sha256);   // its own: a build and the kits-ahead job may download the same kit at once
        HttpsURLConnection conn = open(BASE + k.file, CONNECT_MS, READ_MS, false);
        try (InputStream in = conn.getInputStream(); OutputStream out = new FileOutputStream(part)) {
            String sha = copy(in, out, k.size, p);
            if (!sha.equals(k.sha256)) throw new Mismatch(k.file + " has SHA-256 " + sha + ", the manifest says " + k.sha256);
        } catch (IOException e) {
            part.delete();
            throw e;
        } finally {
            conn.disconnect();
        }
        Files.move(part.toPath(), cached(c, k).toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
    }

    /** An https GET on the kits' hosts only; 403 and 429 are GitHub's rate limits */
    private static HttpsURLConnection open(String url, int connectMs, int readMs, boolean fresh) throws IOException {
        HttpsURLConnection conn = (HttpsURLConnection) new URL(url).openConnection();
        conn.setRequestProperty("User-Agent", "PeanutsNative-kits");
        if (fresh) { conn.setRequestProperty("Cache-Control", "no-cache"); conn.setUseCaches(false); }
        conn.setConnectTimeout(connectMs);
        conn.setReadTimeout(readMs);
        conn.setInstanceFollowRedirects(true);   // https to https only
        int code = conn.getResponseCode();
        String host = conn.getURL().getHost().toLowerCase(Locale.ROOT);
        if (!HOSTS.contains(host)) { conn.disconnect(); throw new IOException("a download from " + host + ", not the releases"); }
        if (code == 403 || code == 429) { conn.disconnect(); throw new Busy("GitHub answered HTTP " + code); }
        if (code != 200) { conn.disconnect(); throw new IOException("GitHub answered HTTP " + code); }
        return conn;
    }

    private static boolean offline(IOException e) {
        for (Throwable t = e; t != null; t = t.getCause())
            if (t instanceof UnknownHostException || t instanceof ConnectException || t instanceof SocketTimeoutException) return true;
        return false;
    }

    /** Copies at most size bytes (more is an error) and returns their SHA-256 */
    static String copy(InputStream in, OutputStream out, long size, Progress p) throws IOException {
        MessageDigest md;
        try { md = MessageDigest.getInstance("SHA-256"); } catch (NoSuchAlgorithmException e) { throw new IOException("no SHA-256", e); }
        byte[] b = new byte[1 << 16];
        long n = 0, shown = 0;
        for (int k; (k = in.read(b)) > 0; ) {
            if (p != null && p.stopped()) throw new IOException("stopped");
            if ((n += k) > size) throw new Mismatch("more bytes than the manifest's " + size);
            out.write(b, 0, k);
            md.update(b, 0, k);
            if (p != null && n - shown >= (64 << 10)) { shown = n; p.at(n, size); }
        }
        if (p != null) p.at(n, size);
        StringBuilder h = new StringBuilder();
        for (byte x : md.digest()) h.append(String.format(Locale.ROOT, "%02x", x));
        return h.toString();
    }

    /** A kit file the player picked that no manifest names, taken because it holds no code (importFile): builds of the game use it until it is removed */
    static File unchecked(Context c, String titleId) { return new File(dir(c), "unchecked-" + titleId + ".zip"); }

    public static boolean isUnchecked(Context c, String titleId) { return remote() && unchecked(c, titleId).isFile(); }

    public static int uncheckedCount(Context c) {
        File[] l = dir(c).listFiles((d, n) -> n.startsWith("unchecked-") && n.endsWith(".zip"));
        return l == null ? 0 : l.length;
    }

    /** Stops using every kit file that is not checked; the next builds take the releases' kits */
    public static int removeUnchecked(Context c) {
        File[] l = dir(c).listFiles((d, n) -> n.startsWith("unchecked-") && n.endsWith(".zip"));
        int n = 0;
        if (l != null) for (File f : l) if (f.delete()) n++;
        return n;
    }

    /** What importFile took: the game, and whether a trusted manifest named the file */
    public static final class Taken {
        public final String titleId; public final boolean checked;
        public final ModKits.Kit mod;   // the mod kit it is; null: a build kit
        Taken(String titleId, boolean checked) { this(titleId, checked, null); }
        Taken(String titleId, boolean checked, ModKits.Kit mod) { this.titleId = titleId; this.checked = checked; this.mod = mod; }
    }

    /**
     * Use a kit file: taken as checked when its SHA-256 is one the app trusts (the APK's manifest or the last one fetched over https). A file no manifest
     * names is taken only when it holds no code and changes nothing but the game's tables (uncheckedProblem): a kit carries patches.py, which the packer
     * runs in the app's own process, and game.tsv, whose rows become the game's environment.
     */
    public static Taken importFile(Context c, InputStream in) throws IOException {
        return importFile(c, in, null);
    }

    /** apkFiles: the APK's own game.tsv and profiles files of a game, by kit path (null: read them from the APK) */
    static Taken importFile(Context c, InputStream in, java.util.function.Function<String, Map<String, byte[]>> apkFiles) throws IOException {
        File part = partOf(dir(c), "import");
        String sha;
        try (OutputStream out = new FileOutputStream(part)) { sha = copy(in, out, MAX_KIT, null); }
        catch (IOException e) { part.delete(); throw new IOException("This file is not a kit this app knows, so it was not used.", e); }
        ModKits.Kit mod;
        try { mod = part.length() > ModKits.MAX_KIT ? null : ModKits.importBytes(c, Files.readAllBytes(part.toPath())); }
        catch (IOException e) { part.delete(); throw e; }
        if (mod != null) { part.delete(); return new Taken(mod.titleId, true, mod); }
        if (!remote()) { part.delete(); throw new IOException("This file is not a mod kit this app knows, so it was not used. Download it from the Peanuts Native releases page, or connect once so the app can check newer kits."); }
        Kit match = null;
        for (Map<String, Kit> m : Arrays.asList(manifest(c), baked(c)))
            for (Kit k : m.values()) if (k.sha256.equals(sha) && match == null) match = k;
        if (match != null) {
            Files.move(part.toPath(), cached(c, match).toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
            unchecked(c, match.titleId).delete();   // a checked kit of the game: the releases' kits again
            return new Taken(match.titleId, true);
        }
        String[] id = new String[1];
        String problem;
        try { problem = uncheckedProblem(c, part, id, apkFiles); }
        catch (IOException | IllegalArgumentException e) { problem = "it is not a build kit"; }   // IllegalArgumentException: an entry name that is not UTF-8 (ZipInputStream)
        if (problem != null) {
            part.delete();
            throw new IOException("This file does not match a build kit this app knows, so it was not used: " + problem + ". Download the kit from the Peanuts Native "
                    + "releases page, or connect once so the app can check newer kits.");
        }
        Files.move(part.toPath(), unchecked(c, id[0]).toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        return new Taken(id[0], false);
    }

    /**
     * Why a kit file no manifest names cannot be used, or null: it must be a kit of a game this app version has (kit.tsv's format 1 and title ID), hold
     * only that game's folder and play files, no Python at all, and the app's own game.tsv and play files byte for byte; only the tables may differ
     */
    static String uncheckedProblem(Context c, File f, String[] titleId, java.util.function.Function<String, Map<String, byte[]>> apkFiles) throws IOException {
        Map<String, byte[]> files = new HashMap<>();
        try (ZipInputStream z = new ZipInputStream(new FileInputStream(f))) {
            // a kit file no manifest names may be a zip bomb: its unpacked bytes are counted, not trusted, and only the files compared below are held
            long left = MAX_UNPACKED;
            byte[] b = new byte[1 << 16];
            for (ZipEntry e; (e = z.getNextEntry()) != null; ) {
                if (e.isDirectory()) continue;
                String n = e.getName();
                if (n.equals("kit.tsv") || n.endsWith("/game.tsv") || n.startsWith("profiles/")) {
                    byte[] data = readAll(z, Math.min(left, MAX_HELD));
                    if (data == null) return "its " + n.substring(n.lastIndexOf('/') + 1) + " is too large";
                    left -= data.length;
                    files.put(n, data);
                } else {   // a table: only its name counts here
                    for (int k; (k = z.read(b)) > 0; ) if ((left -= k) < 0) return "it unpacks to more than " + (MAX_UNPACKED >> 20) + " MB";
                    files.put(n, new byte[0]);
                }
            }
        }
        byte[] tsv = files.get("kit.tsv");
        if (tsv == null) return "it is not a build kit";
        Map<String, String> head = new HashMap<>();
        for (String l : new String(tsv, StandardCharsets.UTF_8).split("\n")) { int t = l.indexOf('\t'); if (t > 0 && !l.startsWith("file\t")) head.put(l.substring(0, t), l.substring(t + 1)); }
        String id = head.getOrDefault("title_id", "");
        if (!"1".equals(head.get("format")) || !id.matches("[0-9A-F]{16}")) return "it is not a build kit of a format this app knows";
        if (!manifest(c).containsKey(id) && !baked(c).containsKey(id)) return "this app version has no game " + id;
        String dirPrefix = "dm/games/" + id + "/", playPrefix = "profiles/" + id + ".";
        for (String n : files.keySet()) {
            if (n.endsWith(".py")) return "it holds code (" + n + ")";
            if (!n.equals("kit.tsv") && !n.startsWith(dirPrefix) && !n.startsWith(playPrefix)) return "it holds a file of another game (" + n + ")";
            if (n.contains("..")) return "it holds a file outside its folder (" + n + ")";
        }
        Map<String, byte[]> own = apkFiles != null ? apkFiles.apply(id) : apkFiles(c, id);
        for (Map.Entry<String, byte[]> e : own.entrySet()) {
            boolean play = e.getKey().startsWith(playPrefix);   // a play file the kit leaves out: the APK's is played (keep)
            if (!(play && !files.containsKey(e.getKey())) && !Arrays.equals(e.getValue(), files.get(e.getKey())))
                return "its " + e.getKey().substring(e.getKey().lastIndexOf('/') + 1) + " is not the app's own";
        }
        for (String n : files.keySet()) if (n.startsWith(playPrefix) && !own.containsKey(n)) return "it adds " + n.substring(n.lastIndexOf('/') + 1);
        titleId[0] = id;
        return null;
    }

    /** The APK's own game.tsv (in tools.zip) and play files (assets/profiles) of a game, by the paths a kit has them */
    static Map<String, byte[]> apkFiles(Context c, String id) throws IOException {
        Map<String, byte[]> out = new HashMap<>();
        try (ZipInputStream z = new ZipInputStream(c.getAssets().open("pack/tools.zip"))) {
            for (ZipEntry e; (e = z.getNextEntry()) != null; ) if (e.getName().equals("dm/games/" + id + "/game.tsv")) { out.put(e.getName(), readAll(z)); break; }
        }
        for (String x : new String[] {"profile.bin", "seed", "programs"}) {
            try (InputStream in = c.getAssets().open("profiles/" + id + "." + x)) { out.put("profiles/" + id + "." + x, readAll(in)); }
            catch (FileNotFoundException e) { /* the game has none */ }
        }
        if (!out.containsKey("dm/games/" + id + "/game.tsv")) throw new IOException("no game.tsv of " + id + " in this APK");
        return out;
    }

    /**
     * Places the game's kit for the packer (PackService, before the job's first tool): its dm/games/&lt;title ID&gt;/ over the unpacked tools' folder of the game,
     * which in a remote APK holds only its game.tsv (and patches.py), so every tool finds the profile where it looks today, and no build ID is claimed twice.
     * Code comes only with the APK: a kit that holds any .py is refused, and the folder's own patches.py (the APK's tools.zip) stays.
     */
    public static void place(Context c, File repo, String titleId) throws IOException {
        if (!remote()) return;
        File kit = kit(c, titleId);
        if (kit == null) throw new IOException("The build kit for this game is not on this phone. Build the game again, so it is downloaded.");
        String prefix = "dm/games/" + titleId + "/";
        File dest = new File(repo, prefix), tmp = new File(repo, "dm/games/" + titleId + ".kit");
        deleteTree(tmp);
        String top = tmp.getCanonicalPath() + File.separator;
        try (ZipInputStream z = new ZipInputStream(new FileInputStream(kit))) {
            byte[] b = new byte[1 << 16];
            for (ZipEntry e; (e = z.getNextEntry()) != null; ) {
                if (e.isDirectory() || !e.getName().startsWith(prefix)) continue;
                if (e.getName().endsWith(".py")) { deleteTree(tmp); throw new IOException("build kit: " + kit.getName() + " holds code (" + e.getName() + "), which only the app brings"); }
                File f = new File(tmp, e.getName().substring(prefix.length()));
                if (!f.getCanonicalPath().startsWith(top)) throw new IOException("build kit: an entry outside its folder: " + e.getName());
                File parent = f.getParentFile();
                if (!parent.isDirectory() && !parent.mkdirs()) throw new IOException("cannot make " + parent);
                try (OutputStream out = new FileOutputStream(f)) { for (int k; (k = z.read(b)) > 0; ) out.write(b, 0, k); }
            }
        }
        if (!new File(tmp, "game.tsv").isFile()) { deleteTree(tmp); throw new IOException("build kit: " + kit.getName() + " holds no game.tsv of " + titleId); }
        File[] code = dest.listFiles((dir, n) -> n.endsWith(".py"));   // the APK's patches.py
        if (code != null) for (File f : code) Files.copy(f.toPath(), new File(tmp, f.getName()).toPath(), StandardCopyOption.REPLACE_EXISTING);
        deleteTree(dest);
        if (!tmp.renameTo(dest)) throw new IOException("cannot rename " + tmp + " to " + dest);
    }

    /**
     * What a remote build keeps in its pack, &lt;pack&gt;/kit/ (GenericProfile plays with it, so play needs no kit and no network): the game's pairs
     * (ProfilePairs), its profile.bin, seed and programs as the kit has them, and kit.tsv, which kit it was (title ID, version, SHA-256, the build and play digests)
     */
    public static final String PACK_KIT = "kit";
    public static final String PAIRS = "pairs.bin", PROFILE = "profile.bin", SEED = "seed.bin", PROGRAMS = "programs.bin", RECORD = "kit.tsv";

    /** After a build, and after a fix of the play files: the game's kit's play files into the pack */
    public static void keep(Context c, String titleId, File pack) throws IOException {
        if (!remote() || pack == null) return;
        Kit pin = pinned(c, titleId), k = pin != null && cached(c, pin).isFile() ? pin : manifest(c).get(titleId);   // the kit the build took (kit()), not a newer one a check brought
        File kit = kit(c, titleId);
        if (k == null || kit == null) return;
        boolean own = isUnchecked(c, titleId);
        File d = new File(pack, PACK_KIT);
        if (!d.isDirectory() && !d.mkdirs()) throw new IOException("cannot make " + d);
        try (FileInputStream in = new FileInputStream(kit)) { write(new File(d, PAIRS), ProfilePairs.fromZip(in.getChannel(), 0, kit.length(), titleId)); }
        String[][] play = {{"profiles/" + titleId + ".profile.bin", PROFILE}, {"profiles/" + titleId + ".seed", SEED}, {"profiles/" + titleId + ".programs", PROGRAMS}};
        Map<String, byte[]> got = new HashMap<>();
        try (ZipInputStream z = new ZipInputStream(new FileInputStream(kit))) {
            for (ZipEntry e; (e = z.getNextEntry()) != null; )
                for (String[] p : play) if (e.getName().equals(p[0])) got.put(p[1], readAll(z));
        }
        for (String[] p : play) {
            File f = new File(d, p[1]);
            if (got.containsKey(p[1])) write(f, got.get(p[1])); else f.delete();
        }
        write(new File(d, RECORD), ("title_id\t" + titleId + "\nversion\t" + (own ? "" : k.version) + "\nsha256\t" + (own ? "unchecked" : k.sha256)
                + "\nbuild\t" + (own ? "" : k.build) + "\nplay\t" + (own ? "" : k.play) + "\n" + (own ? "unchecked\t1\n" : "")).getBytes(StandardCharsets.UTF_8));
    }

    /** A file the pack keeps, or null: the kit's own when this build kept it */
    public static File kept(File pack, String name) {
        File f = pack == null ? null : new File(new File(pack, PACK_KIT), name);
        return f != null && f.isFile() ? f : null;
    }

    public static final String FIX_PLAY = "play", FIX_BUILD = "build";

    /**
     * Whether the manifest in hand has a newer kit for the game than the one its pack was built with: {@link #FIX_BUILD} when what a build reads changed (the
     * cover asks to rebuild), {@link #FIX_PLAY} when only the play files did (applied without a rebuild), null when none or the pack keeps no record
     */
    public static String fix(Context c, String titleId, File pack) {
        if (!remote()) return null;
        File f = kept(pack, RECORD);
        Kit k = f == null ? null : manifest(c).get(titleId);
        if (k == null) return null;
        Map<String, String> was = new HashMap<>();
        try {
            for (String l : new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8).split("\n")) {
                int t = l.indexOf('\t');
                if (t > 0) was.put(l.substring(0, t), l.substring(t + 1));
            }
        } catch (IOException e) { return null; }
        if (isUnchecked(c, titleId) || k.sha256.equals(was.get("sha256")) || KitNotes.compare(k.version, was.get("version")) <= 0 && !was.containsKey("unchecked")) return null;
        return !k.build.isEmpty() && k.build.equals(was.get("build")) ? FIX_PLAY : FIX_BUILD;
    }

    /** The version of the game's kit in this app version's manifest, "" when it has none */
    public static String version(Context c, String titleId) { Kit k = manifest(c).get(titleId); return k == null ? "" : k.version; }

    /** The file of the game's kit on the releases page (the build card: which one to bring to a phone without internet), null when the manifest has none */
    public static String fileName(Context c, String titleId) { Kit k = remote() ? manifest(c).get(titleId) : null; return k == null ? null : k.file; }

    private static void write(File f, byte[] b) throws IOException { replace(f, b); }

    /** A part file of its own in d (made when missing): two writers of the same file never share one, so neither can cut the other's bytes */
    static File partOf(File d, String what) throws IOException {
        if (!d.isDirectory() && !d.mkdirs() && !d.isDirectory()) throw new IOException("cannot make " + d);
        return File.createTempFile("part-" + what + ".", ".part", d);   // (its prefix needs three characters at least)
    }

    /** f's bytes replaced at once: written to a part file of its own beside it, then renamed over it (a reader sees the old file or the new one) */
    static void replace(File f, byte[] b) throws IOException {
        File part = partOf(f.getParentFile(), f.getName());
        try {
            Files.write(part.toPath(), b);
            Files.move(part.toPath(), f.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        } finally {
            Files.deleteIfExists(part.toPath());
        }
    }

    /** Whether a file's SHA-256 is sha (a kit in the cache before a build uses it: a cut or damaged file is downloaded again) */
    static boolean matches(File f, String sha) {
        try (InputStream in = new FileInputStream(f)) { return copy(in, new java.io.OutputStream() { @Override public void write(int x) {} @Override public void write(byte[] x, int o, int n) {} }, Long.MAX_VALUE, null).equals(sha); }
        catch (IOException e) { return false; }
    }

    private static byte[] readAll(InputStream in) throws IOException { return readAll(in, Long.MAX_VALUE); }

    /** The stream's bytes, or null when there are more than max */
    private static byte[] readAll(InputStream in, long max) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] b = new byte[1 << 16];
        for (int k; (k = in.read(b)) > 0; ) {
            if (out.size() + (long) k > max) return null;
            out.write(b, 0, k);
        }
        return out.toByteArray();
    }

    private static void deleteTree(File f) {
        File[] l = f.listFiles();
        if (l != null) for (File x : l) deleteTree(x);
        f.delete();
    }

    private static String text(InputStream in) throws IOException {
        StringBuilder s = new StringBuilder();
        BufferedReader r = new BufferedReader(new InputStreamReader(in, StandardCharsets.UTF_8));
        for (String l; (l = r.readLine()) != null; ) s.append(l).append('\n');
        return s.toString();
    }
}
