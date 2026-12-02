package dev.peanuts.ui;

import android.app.Activity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.util.Collection;

import dev.peanuts.PeanutsPrefs;
import dev.peanuts.build.BuildLogBundle;
import dev.peanuts.build.KitNotes;
import dev.peanuts.build.Kits;
import dev.peanuts.build.KitsAhead;
import dev.peanuts.build.ModKits;

/**
 * Settings › App › Updates › Build kits (peanuts/docs/BUILD-KITS.md): which kits the phone keeps ready ahead (KitsAhead), whether that may use mobile data,
 * a check now, and Use a kit file… for a phone without internet. Only an APK that downloads kits (Kits.remote) has the row.
 */
final class KitsUi {
    private KitsUi() {}

    private static final String[] MODES = {"mine", "all", "build"};
    private static final String[] LABELS = {"For my games", "For all games", "Only when I build"};

    static View row(Activity a) {
        PUi.Setting r = new PUi.Setting(a, "", "Build kits", null).chevron(a);
        r.value(line(a));
        r.view.setOnClickListener(Haptics.on(Haptics.Word.TICK, v -> sheet(a, () -> r.value(line(a)))));
        return r.view;
    }

    /** The row's value: the choice, and where it downloads */
    private static String line(Activity a) {
        if (!Kits.allowed(a)) return "Off, nothing is downloaded";
        String m = PeanutsPrefs.kitsAhead(a);
        if (m.equals("build")) return "Each game's kit when you build it";
        return LABELS[m.equals("all") ? 1 : 0] + (PeanutsPrefs.kitsMobile(a) ? ", on Wi-Fi or mobile data" : ", on Wi-Fi");
    }

    /**
     * The game sheet's row (GameSheet): which build kit the game builds with and, when its pack was built with an older one, that a newer one is there;
     * a tap shows What's new. null in a bundled APK and for a game with no kit
     */
    static View sheetRow(Activity a, String titleId, String name, java.io.File pack) {
        if (!Kits.remote()) return null;
        String now = Kits.version(a, titleId);
        if (now.isEmpty()) return null;
        String built = Kits.keptVersion(pack);
        java.util.List<KitNotes.Version> h = Kits.history(a, titleId);
        String date = h.isEmpty() || !h.get(0).version.equals(now) ? null : day(h.get(0).date);
        String value = !built.isEmpty() && KitNotes.compare(built, now) < 0 ? "Built with " + built + ". Version " + now + " is ready, rebuild to use it."
                : Kits.isUnchecked(a, titleId) ? "Not checked, your own file" : now + (date == null ? "" : ", " + date) + (h.isEmpty() ? "" : ". What's new");
        PUi.Setting r = new PUi.Setting(a, "", "Build kit", null).value(value);
        if (!h.isEmpty()) { r.chevron(a); r.view.setOnClickListener(Haptics.on(Haptics.Word.TICK, v -> history(a, titleId, name, built))); }
        Icons.tile((TextView) r.view.getChildAt(0), "kit");
        return r.view;
    }

    /** What's new in the build kit: the game's versions, newest first, the one its pack was built with marked in use. Three show, the older ones on a tap */
    static void history(Activity a, String titleId, String name, String inUse) {
        java.util.List<KitNotes.Version> h = Kits.history(a, titleId);
        String now = Kits.version(a, titleId);
        LinearLayout wrap = new LinearLayout(a);
        wrap.setOrientation(LinearLayout.VERTICAL);
        PUi.add(wrap, PUi.body(a, name), 0);
        LinearLayout older = new LinearLayout(a);
        older.setOrientation(LinearLayout.VERTICAL);
        int n = 0;
        for (KitNotes.Version v : h) {
            String d = day(v.date);
            View e = version(a, v.version + (v.version.equals(inUse) ? ", in use" : v.version.equals(now) && !inUse.isEmpty() && KitNotes.compare(inUse, now) < 0 ? ", ready" : ""),
                    (d == null ? "" : d + ", ") + "since " + v.app, v.notes, false);
            PUi.add(n++ < SHOWN ? wrap : older, e, 10);
        }
        if (n > SHOWN) {
            android.widget.Button more = PUi.button(a, n == SHOWN + 1 ? "Show the older version" : "Show " + (n - SHOWN) + " older versions", PUi.Kind.QUIET, null);
            more.setOnClickListener(Haptics.on(Haptics.Word.TICK, v -> {
                more.setVisibility(View.GONE);
                older.setVisibility(View.VISIBLE);
                older.requestFocus();   // a controller goes on reading where the button was
            }));
            PUi.add(wrap, more, 4, PUi.wrap());
            older.setVisibility(View.GONE);
            older.setFocusable(true);
            wrap.addView(older, PUi.fill());
        }
        if (h.isEmpty()) PUi.add(wrap, PUi.body(a, "No history for this game's build kit yet."), 10);
        PUi.sheet(a, "What's new in the build kit", wrap).setPositiveButton("Close", null).show();
    }

    private static final int SHOWN = 3;

    /**
     * A version as What's new shows it, of a build kit or a mod kit: its number and the line below it (null: without), where it comes from, then each kind's heading
     * with its sentences, and who made it, once below the sentences of the same people
     */
    static LinearLayout version(Activity a, String title, String below, java.util.List<KitNotes.Note> notes, boolean mod) {
        LinearLayout e = new LinearLayout(a);
        e.setOrientation(LinearLayout.VERTICAL);
        e.setBackground(PUi.round(PUi.col(a, dev.nxnative.android.R.color.bn_tint), PUi.dp(a, 16), 0, 0));
        e.setPadding(PUi.dp(a, 16), PUi.dp(a, 12), PUi.dp(a, 16), PUi.dp(a, 12));
        if (title != null) e.addView(PUi.text(a, title, 15, dev.nxnative.android.R.color.bn_text, 700), PUi.wrap());
        if (below != null) e.addView(PUi.small(a, below), PUi.wrap());
        java.util.List<KitNotes.Note> told = new java.util.ArrayList<>();
        for (KitNotes.Note n : notes) if (n.kind.equals(KitNotes.ABOUT)) PUi.add(e, PUi.text(a, n.text, 15, dev.nxnative.android.R.color.bn_text_2, 400), 3); else told.add(n);
        String kind = "";
        for (int i = 0; i < told.size(); i++) {
            KitNotes.Note n = told.get(i);
            String head = heading(n.kind, mod);
            if (!n.kind.equals(kind) && !head.isEmpty()) PUi.add(e, PUi.text(a, head, 13, dev.nxnative.android.R.color.bn_accent, 700), 8);
            kind = n.kind;
            PUi.add(e, PUi.body(a, n.text), head.isEmpty() ? 8 : 3);
            String by = KitNotes.by(n.authors);
            if (!by.isEmpty() && (i + 1 == told.size() || !told.get(i + 1).authors.equals(n.authors))) PUi.add(e, PUi.small(a, by), 3);
        }
        return e;
    }

    /** A kind's heading; "" for a kind this app does not know: its sentences stand without one */
    private static String heading(String kind, boolean mod) {
        switch (kind) {
            case KitNotes.NEW: return "New";
            case KitNotes.GAME: return "Game version";
            case KitNotes.FIXED: return "Fixed";
            case KitNotes.CHANGED: return "Changed";
            case KitNotes.SHADERS: return "Shaders";
            case KitNotes.NOT: return mod ? "Not in it" : "No longer in it";
            default: return "";
        }
    }

    /** "2026-11-30" as "30 November" (this year) or "30 November 2025" */
    static String day(String iso) {
        try {
            java.time.LocalDate d = java.time.LocalDate.parse(iso);
            String f = d.getYear() == java.time.LocalDate.now().getYear() ? "d MMMM" : "d MMMM yyyy";
            return d.format(java.time.format.DateTimeFormatter.ofPattern(f, java.util.Locale.ENGLISH));
        } catch (RuntimeException e) { return null; }
    }

    /** Settings › App › Updates › Mod kits, in an APK that brings its build kits: downloads of newer mod kits, a check now, and Use a kit file… */
    static View modRow(Activity a) {
        PUi.Setting r = new PUi.Setting(a, "", "Mod kits", null).chevron(a);
        Runnable line = () -> r.value(Kits.allowed(a) ? "Newer ones are downloaded on Wi-Fi" : "Off, nothing is downloaded");
        line.run();
        r.view.setOnClickListener(Haptics.on(Haptics.Word.TICK, v -> modSheet(a, line)));
        return r.view;
    }

    private static void modSheet(Activity a, Runnable changed) {
        LinearLayout wrap = new LinearLayout(a);
        wrap.setOrientation(LinearLayout.VERTICAL);
        PUi.add(wrap, PUi.body(a, "A mod kit converts a whole mod, such as CTGP Deluxe, for your version of the game. The app brings mod kits. Newer versions are downloaded "
                + "only when you allow it, and an installed mod changes only when you update it in the game's Mods & Cheats."), 0);
        android.widget.Switch allow = new android.widget.Switch(a);
        allow.setText(PUi.joined("Download mod kits", "From Peanuts Native's releases on GitHub. Off, nothing is downloaded"));
        allow.setChecked(Kits.allowed(a));
        allow.setMinHeight(PUi.dp(a, 48));
        PUi.add(wrap, allow, 8);
        TextView state = PUi.body(a, "");
        state.setVisibility(View.GONE);
        PUi.add(wrap, state, 8);
        PUi.Setting check = new PUi.Setting(a, "", "Check now", null).chevron(a);
        Runnable show = () -> { boolean on = Kits.allowed(a); check.view.setEnabled(on); check.view.setAlpha(on ? 1f : 0.4f); };
        Runnable look = () -> {
            state.setText("Checking.");
            state.setVisibility(View.VISIBLE);
            android.content.Context app = a.getApplicationContext();
            new Thread(() -> {
                int before = ModKits.count(app);
                boolean ok = ModKits.refresh(app, s -> android.util.Log.i("peanuts", s));
                boolean more = ModKits.count(app) > before;
                a.runOnUiThread(() -> state.setText(!ok ? "The list of mod kits could not be downloaded. The mod kits on this device stay as they are."
                        : more ? "Checked. There is a newer mod kit. The game's Mods & Cheats shows it." : "Checked. There is no newer mod kit."));
            }, "mod-kits").start();
        };
        check.view.setOnClickListener(Haptics.on(Haptics.Word.TICK, v -> look.run()));
        show.run();
        allow.setOnCheckedChangeListener((x, on) -> {
            Haptics.play(x, Haptics.Word.CLICK);
            boolean now = Kits.allow(a, on);
            KitsAhead.schedule(a);   // off: cancels the checks
            if (now) look.run(); else state.setVisibility(View.GONE);
            show.run(); changed.run();
        });
        Icons.tile((TextView) check.view.getChildAt(0), "update");
        PUi.add(wrap, check.view, 8);
        PUi.Setting file = new PUi.Setting(a, "", "Use a kit file…", Haptics.on(Haptics.Word.TICK, v -> KitImportUi.pick(a, null)))
                .value("A mod kit downloaded on another device").chevron(a);
        Icons.tile((TextView) file.view.getChildAt(0), "folder");
        PUi.add(wrap, file.view, 4);
        PUi.sheet(a, "Mod kits", wrap).setPositiveButton("Done", null).show();
    }

    private static void sheet(Activity a, Runnable changed) {
        LinearLayout wrap = new LinearLayout(a);
        wrap.setOrientation(LinearLayout.VERTICAL);
        PUi.add(wrap, PUi.body(a, "A game's build kit holds its shader list and fixes. Kept on the phone, a build starts at once and works without internet. "
                + "Mod kits, which convert a whole mod such as CTGP Deluxe, are checked with them."), 0);
        android.widget.Switch allow = new android.widget.Switch(a);
        allow.setText(PUi.joined("Download build kits", "From Peanuts Native's releases on GitHub. Off, nothing is downloaded, and a game builds only with a kit already here or a kit file"));
        allow.setChecked(Kits.allowed(a));
        allow.setMinHeight(PUi.dp(a, 48));
        PUi.add(wrap, allow, 8);
        long[] every = Kits.status(a, Kits.all(a));
        String[] hints = {"The games in your library, kept up to date", "All " + every[1] + " games, " + BuildLogBundle.size(every[3]) + " once", "A game's kit downloads when you build it"};
        android.widget.RadioGroup g = new android.widget.RadioGroup(a);
        String cur = PeanutsPrefs.kitsAhead(a);
        for (int i = 0; i < MODES.length; i++) {
            android.widget.RadioButton rb = new android.widget.RadioButton(a);
            rb.setId(View.generateViewId());
            rb.setText(PUi.joined(LABELS[i], hints[i]));
            rb.setMinHeight(PUi.dp(a, 48));
            rb.setTag(MODES[i]);
            g.addView(rb);
            if (MODES[i].equals(cur)) rb.setChecked(true);
        }
        PUi.add(wrap, g, 8);
        android.widget.Switch mobile = new android.widget.Switch(a);
        mobile.setText("Use mobile data");
        mobile.setChecked(PeanutsPrefs.kitsMobile(a));
        mobile.setMinHeight(PUi.dp(a, 48));
        PUi.add(wrap, mobile, 8);
        TextView state = PUi.body(a, "");
        PUi.add(wrap, state, 8);
        Runnable[] after = new Runnable[1];   // the dialog's end: this sheet's line and the row's
        PUi.Setting check = new PUi.Setting(a, "", "Check now", Haptics.on(Haptics.Word.TICK, v -> { KitsAhead.now(a); download(a, after[0]); })).chevron(a);
        Runnable show = () -> {
            boolean on = Kits.allowed(a);
            Collection<String> want = KitsAhead.wanted(a);
            long[] s = Kits.status(a, want);
            state.setText(!on ? "Nothing is downloaded until you turn on Download build kits." : PeanutsPrefs.kitsAhead(a).equals("build") || s[1] == 0 ? ""
                    : s[0] == 0 ? "None of these " + s[1] + " build kits is on this phone yet." : s[0] + " of " + s[1] + " build kits on this phone, " + BuildLogBundle.size(s[2]) + ".");
            state.setVisibility(state.length() == 0 ? View.GONE : View.VISIBLE);
            for (int i = 0; i < g.getChildCount(); i++) g.getChildAt(i).setEnabled(on);
            boolean ahead = on && !PeanutsPrefs.kitsAhead(a).equals("build");   // Only when I build: nothing to download now
            mobile.setEnabled(ahead);
            check.view.setEnabled(ahead);
            check.view.setAlpha(ahead ? 1f : 0.4f);
        };
        after[0] = () -> { show.run(); changed.run(); };
        show.run();
        allow.setOnCheckedChangeListener((x, on) -> {
            Haptics.play(x, Haptics.Word.CLICK);
            if (Kits.allow(a, on)) { KitsAhead.schedule(a); KitsAhead.now(a); if (!PeanutsPrefs.kitsAhead(a).equals("build")) download(a, after[0]); }
            else KitsAhead.schedule(a);   // off: schedule cancels the checks, and a run stops before its next kit (Kits.ahead)
            show.run(); changed.run();
        });
        g.setOnCheckedChangeListener((x, id) -> {
            View v = g.findViewById(id);
            if (v == null) return;
            Haptics.play(v, Haptics.Word.CLICK);
            PeanutsPrefs.kitsAhead(a, (String) v.getTag());
            KitsAhead.schedule(a);
            KitsAhead.now(a);
            if (v.getTag().equals("build")) KitsAhead.stop(a); else download(a, after[0]);
            show.run(); changed.run();
        });
        mobile.setOnCheckedChangeListener((x, on) -> {
            Haptics.play(x, Haptics.Word.CLICK);
            PeanutsPrefs.kitsMobile(a, on);
            KitsAhead.schedule(a);
            KitsAhead.now(a);
            if (on) download(a, after[0]);   // off: a run goes on only on Wi-Fi from its next kit (KitsAhead's network)
            show.run(); changed.run();
        });
        Icons.tile((TextView) check.view.getChildAt(0), "update");
        PUi.add(wrap, check.view, 8);
        PUi.Setting file = new PUi.Setting(a, "", "Use a kit file…", Haptics.on(Haptics.Word.TICK, v -> KitImportUi.pick(a, show)))
                .value("A kit downloaded on another device, for building without internet").chevron(a);
        Icons.tile((TextView) file.view.getChildAt(0), "folder");
        PUi.add(wrap, file.view, 4);
        if (Kits.uncheckedCount(a) > 0) {
            PUi.Setting stop = new PUi.Setting(a, "", "Stop using kit files that are not checked", null).chevron(a)
                    .value(Kits.uncheckedCount(a) == 1 ? "1 game builds with one" : Kits.uncheckedCount(a) + " games build with one");
            Icons.tile((TextView) stop.view.getChildAt(0), "close");
            stop.view.setOnClickListener(Haptics.on(Haptics.Word.TICK, v -> { Kits.removeUnchecked(a); stop.view.setVisibility(View.GONE); show.run(); }));
            PUi.add(wrap, stop.view, 4);
        }
        PUi.sheet(a, "Build kits", wrap).setPositiveButton("Done", null).show();
        if (KitsAhead.running()) progress(a, after[0]);   // a download goes on: its dialog again, as it is now
    }

    /** The player's download (KitsAhead.start; the run going on when there is one), in its dialog; after (or null): when the dialog closes. Every tap that starts
     * kit downloads comes here (this sheet, SmallerApp's yes); the daily check and a library scan stay in the background */
    static void download(Activity a, Runnable after) {
        KitsAhead.start(a, false);
        progress(a, after);
    }

    private static android.app.AlertDialog shown;   // the download's dialog while it shows: one at a time

    /**
     * The download as it is: the kits on the phone of the kits wanted, their megabytes, the game whose kit downloads now. Hide leaves it running (Build kits
     * shows it again while it runs), Cancel stops it. At its end what came, or what stopped it and the way on. after: when it closes
     */
    private static void progress(Activity a, Runnable after) {
        if (shown != null && shown.isShowing() && shown.getWindow().getDecorView().isAttachedToWindow()) return;   // (not one of an activity Android made again)
        LinearLayout box = new LinearLayout(a);
        box.setOrientation(LinearLayout.VERTICAL);
        TextView head = PUi.body(a, "");
        head.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        PUi.add(box, head, 0);
        android.widget.ProgressBar bar = PUi.progress(a);
        bar.setMax(1000);
        PUi.add(box, bar, 14, PUi.fill());
        TextView amount = PUi.small(a, ""), game = PUi.small(a, "");
        PUi.add(box, amount, 8);
        PUi.add(box, game, 2);
        android.app.AlertDialog d = PUi.sheet(a, "Downloading build kits", box).setPositiveButton("Hide", null).setNegativeButton("Cancel", null).show();
        shown = d;
        android.widget.Button yes = d.getButton(android.app.AlertDialog.BUTTON_POSITIVE), no = d.getButton(android.app.AlertDialog.BUTTON_NEGATIVE);
        Runnable[] fill = new Runnable[1];
        fill[0] = () -> {
            Kits.Tally t = KitsAhead.run();
            if (a.isDestroyed() || t == null) { KitsAhead.unlisten(fill[0]); return; }
            boolean on = t.end == null;
            d.setTitle(on ? "Downloading build kits" : "Build kits");
            amount.setVisibility(on && t.of > 0 ? View.VISIBLE : View.GONE);
            game.setVisibility(on && t.now != null ? View.VISIBLE : View.GONE);
            bar.setIndeterminate(on && t.of == 0);
            bar.setProgress(t.permille());
            bar.setVisibility(on || t.end != Kits.Tally.End.OFF && t.of > 0 ? View.VISIBLE : View.GONE);
            if (on) {
                head.setText(t.stop ? "Stopping." : t.of == 0 ? "Checking which build kits are missing." : t.have + " of " + t.of + " build kits on this phone");
                amount.setText(BuildLogBundle.size(t.bytes()) + " of " + BuildLogBundle.size(t.ofBytes));
                if (t.now != null) game.setText("Downloading " + Upstream.profiles().getOrDefault(t.now, t.now));
                button(yes, "Hide", d::dismiss);
                button(no, "Cancel", t.stop ? null : () -> { KitsAhead.stop(a); fill[0].run(); });
            } else {
                long[] s = t.of > 0 ? new long[] {t.have, t.of, t.haveBytes, t.ofBytes} : Kits.status(a, KitsAhead.wanted(a));
                String here = s[0] + " of " + s[1] + " build kits are on this phone.";
                Runnable again = () -> { KitsAhead.start(a, false); fill[0].run(); };
                switch (t.end) {
                    case ALL:
                        head.setText(s[1] == 0 ? "None of your games has a build kit to download yet." : "All " + s[1] + " build kits are on this phone (" + BuildLogBundle.size(s[2]) + ").");
                        button(yes, "Done", d::dismiss); button(no, null, null);
                        break;
                    case METERED:
                        head.setText("There is no Wi-Fi, and Use mobile data is off, so the build kits wait for Wi-Fi. " + here);
                        button(yes, "Use mobile data this time", () -> { KitsAhead.start(a, true); fill[0].run(); });
                        button(no, "Wait for Wi-Fi", () -> { KitsAhead.now(a); d.dismiss(); });
                        break;
                    case OFFLINE:
                        head.setText("GitHub could not be reached, so nothing more was downloaded. Check the connection, then try again. " + here);
                        button(yes, "Try again", again); button(no, "Close", d::dismiss);
                        break;
                    case STOPPED:
                        head.setText("Stopped. " + here + " The one that was downloading was not kept.");
                        button(yes, "Go on", again); button(no, "Close", d::dismiss);
                        break;
                    case OFF:
                        head.setText("Download build kits is off, so nothing is downloaded.");
                        button(yes, "Close", d::dismiss); button(no, null, null);
                        break;
                    default:
                        head.setText((t.failed == 1 ? "1 build kit" : t.failed + " build kits") + " could not be downloaded. " + here);
                        button(yes, "Retry", again); button(no, "Close", d::dismiss);
                        break;
                }
            }
            View f = d.getCurrentFocus();
            if (f == null || !f.isShown() || !f.isEnabled()) yes.requestFocus();   // a controller keeps a button to press
        };
        KitsAhead.listen(fill[0]);
        d.setOnDismissListener(x -> { KitsAhead.unlisten(fill[0]); if (shown == d) shown = null; if (after != null) after.run(); });
        fill[0].run();
    }

    /** One of the dialog's buttons as the state wants it: its word and what it does; label null: hidden, r null: shown, not pressable */
    private static void button(android.widget.Button b, String label, Runnable r) {
        b.setVisibility(label == null ? View.GONE : View.VISIBLE);
        if (label != null) b.setText(label);
        b.setEnabled(r != null);
        b.setOnClickListener(r == null ? null : Haptics.on(Haptics.Word.TICK, v -> r.run()));
    }
}
