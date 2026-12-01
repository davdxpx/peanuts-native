package dev.peanuts.build;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.util.Log;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

import dev.peanuts.PeanutsPrefs;

/**
 * Build kits ready ahead (Settings › App › Build kits): a daily check, on Wi-Fi unless Use mobile data is on, downloads the kits the phone lacks, so a build
 * starts at once and works without internet. "For my games" takes the library's games (the newest scan's, kept in files/peanuts/kits/library.txt), "For all
 * games" every game of the manifest, "Only when I build" none. A scan that finds a new game asks for one check now.
 */
public final class KitsAhead extends JobService {
    private static final String TAG = "PeanutsKits";
    static final int DAILY = 0x6b697401, NOW = 0x6b697402;
    private volatile Thread worker;

    /** The daily check as the setting says (an app start, a scan, a change of the setting); a pending daily check keeps its time */
    public static void schedule(Context c) {
        JobScheduler js = c.getSystemService(JobScheduler.class);
        if (js == null) return;
        if (!Kits.allowed(c) || PeanutsPrefs.kitsAhead(c).equals("build")) { js.cancel(DAILY); js.cancel(NOW); return; }   // nothing before the player allows downloads
        JobInfo pending = js.getPendingJob(DAILY);
        int net = network(c);
        if (pending != null && pending.getNetworkType() == net) return;
        js.schedule(job(c, DAILY).setPeriodic(24 * 3600_000L).build());
    }

    /** One check as soon as the network allows (a new game in the library, Check now) */
    public static void now(Context c) {
        JobScheduler js = c.getSystemService(JobScheduler.class);
        if (js == null || !Kits.allowed(c) || PeanutsPrefs.kitsAhead(c).equals("build")) return;
        js.schedule(job(c, NOW).build());
    }

    private static int network(Context c) { return PeanutsPrefs.kitsMobile(c) ? JobInfo.NETWORK_TYPE_ANY : JobInfo.NETWORK_TYPE_UNMETERED; }

    private static JobInfo.Builder job(Context c, int id) {
        return new JobInfo.Builder(id, new ComponentName(c, KitsAhead.class)).setRequiredNetworkType(network(c));
    }

    private static boolean fixesChecked, pruned;   // once per process: the manifest at the app's start, the kits of an earlier version

    /**
     * The newest scan's games (Library): kept for the check, and a game not seen before asks for a check now. packs: the built games' pack folders. Once
     * per process, when a game is built, this version's newest manifest is fetched (one small file): a fix of only the play files is applied at once (its
     * kit downloaded when the network may be used, &lt;pack&gt;/kit/ replaced); a fix of what a build reads shows on the cover at the next scan (Library).
     */
    public static void library(Context c, List<String> titleIds, Map<String, File> packs) {
        if (Kits.remote() && !pruned) {
            pruned = true;
            Context app = c.getApplicationContext();
            new Thread(() -> {
                try { int n = Kits.prune(app); if (n > 0) Log.i(TAG, "build kits: " + n + " of an earlier app version removed"); }
                catch (RuntimeException e) { Log.w(TAG, "build kits: prune: " + e); }
            }, "kits-prune").start();
        }
        if (Kits.allowed(c) && !fixesChecked && !packs.isEmpty() && !PeanutsPrefs.kitsAhead(c).equals("build")) {   // Only when I build: no check at the start
            fixesChecked = true;
            Context app = c.getApplicationContext();
            new Thread(() -> {
                try { fixes(app, packs); } catch (RuntimeException e) { Log.w(TAG, "build kits: fixes not checked: " + e); }   // background work never ends the app
            }, "kits-fixes").start();
        }
        library(c, titleIds);
    }

    static void fixes(Context c, Map<String, File> packs) {
        Kits.Log log = s -> Log.i(TAG, s);
        Kits.refresh(c, log);
        boolean mayDownload = mayDownload(c);
        for (Map.Entry<String, File> e : packs.entrySet()) {
            String fix = Kits.fix(c, e.getKey(), e.getValue());
            if (fix == null) continue;
            log.line("build kits: a fix for " + e.getKey() + " (" + fix + ")");
            if (!Kits.FIX_PLAY.equals(fix) || !mayDownload) continue;
            try {
                if (Kits.ensure(c, e.getKey(), log)) Kits.keep(c, e.getKey(), e.getValue());
            } catch (IOException x) { log.line("build kits: the fix for " + e.getKey() + " waits: " + x.getMessage()); }
        }
    }

    /** Whether a check the player did not ask for may download now: on Wi-Fi, or with Use mobile data */
    public static boolean mayDownload(Context c) {
        android.net.ConnectivityManager cm = c.getSystemService(android.net.ConnectivityManager.class);
        try { return PeanutsPrefs.kitsMobile(c) || cm == null || !cm.isActiveNetworkMetered(); }
        catch (SecurityException e) { return false; }   // no ACCESS_NETWORK_STATE (an APK without it): the daily check on Wi-Fi does it
    }

    static void library(Context c, List<String> titleIds) {
        if (!Kits.remote()) { schedule(c); return; }   // mod kits: the daily check alone (schedule: when the player allowed downloads)
        File f = new File(Kits.dir(c), "library.txt");
        Set<String> before = new LinkedHashSet<>(read(f));
        Set<String> now = new LinkedHashSet<>(titleIds);
        if (!now.equals(before)) {
            try {
                File d = f.getParentFile();
                if (!d.isDirectory() && !d.mkdirs()) throw new IOException("cannot make " + d);
                Files.write(f.toPath(), String.join("\n", now).getBytes(StandardCharsets.UTF_8));
            } catch (IOException e) { Log.w(TAG, "library: " + e); }
        }
        schedule(c);
        if (!before.containsAll(now)) now(c);
    }

    /** The games whose kits this phone keeps, as the setting says */
    public static Collection<String> wanted(Context c) {
        switch (PeanutsPrefs.kitsAhead(c)) {
            case "all": return Kits.all(c);
            case "build": return new ArrayList<>();
            default: return read(new File(Kits.dir(c), "library.txt"));
        }
    }

    private static List<String> read(File f) {
        try { return new ArrayList<>(Arrays.asList(new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8).split("\n"))); }
        catch (IOException e) { return new ArrayList<>(); }
    }

    @Override public boolean onStartJob(JobParameters p) {
        worker = new Thread(() -> {
            try { ModKits.refresh(this, s -> Log.i(TAG, s)); Kits.ahead(this, wanted(this), s -> Log.i(TAG, s)); }
            catch (RuntimeException e) { Log.w(TAG, "build kits ahead: " + e); }
            jobFinished(p, false);
        }, "kits-ahead");
        worker.start();
        return true;
    }

    @Override public boolean onStopJob(JobParameters p) {
        Thread t = worker;
        if (t != null) t.interrupt();
        return true;   // the network went or Android needs the time: again later
    }
}
