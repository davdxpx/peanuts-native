package dev.peanuts.ui;

import android.app.Activity;
import android.content.Context;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.File;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.function.Consumer;

import dev.nxnative.android.R;
import dev.peanuts.build.ModKits;
import dev.peanuts.mods.ModPort;
import dev.peanuts.mods.ModStore;
import dev.peanuts.mods.PortInstall;

/**
 * A converted mod's mod kit on Mods &amp; Cheats (peanuts/docs/BUILD-KITS.md, "Mod kits"): the row under the mod (dev.peanuts.settings.ModsSection) with the version
 * it has and whether a newer one is ready, and What's new behind it with Update and Go back. Nothing changes without one of the two.
 */
public final class ModKitUi {
    private ModKitUi() {}

    /** What the row and What's new say of one mod */
    private static final class State {
        String port, version, old;      // old: the version adding it once more would give, of a mod that was added before mod kits; null: it has a record
        ModKits.Kit update, back, newer;   // a newer version this app runs; the version it had before; a newer one that needs a newer app. null: none
        long stamp; int changes;
    }

    private static final Map<String, State> STATES = new HashMap<>();   // a section is drawn again five times a second while a mod is installed: the record is read when it changed

    private static State state(Context c, String titleId, ModStore.Mod m) {
        long stamp = new File(m.dir, ".port/port.tsv").lastModified();
        State s = STATES.get(m.dir.getPath());
        if (s != null && s.stamp == stamp && s.changes == ModKits.changes) return s;
        s = new State();
        s.stamp = stamp;
        s.changes = ModKits.changes;
        String id = titleId.toUpperCase(Locale.ROOT);
        PortInstall.Receipt r = PortInstall.receipt(m.dir);
        if (r != null && r.titleId.equals(id)) {
            s.port = r.port;
            s.version = r.version;
            ModKits.Kit n = ModKits.newest(c, id, r.port, false);
            if (n != null && ModKits.compare(n.version, r.version) > 0) s.update = n;
            if (ModKits.compare(r.before, r.version) < 0) s.back = ModKits.find(c, id, r.port, r.before);
            s.newer = ModKits.needsApp(c, id, r.port);
        } else if (r == null && !m.hasCode()) {
            for (ModPort p : ModKits.ports(c, id, x -> android.util.Log.w("peanuts", x))) if (p.name.equals(m.name)) { s.port = p.id(); s.old = p.version; }
        }
        STATES.put(m.dir.getPath(), s);
        return s;
    }

    /** The section's own row, titled Mod kit: its value, and what a tap does (null: nothing) */
    public interface Row { View make(CharSequence value, View.OnClickListener tap); }

    /** The row under a converted mod; null: the mod has no mod kit. enabled: nothing is installed or deleted now; change: the player picked another version */
    public static View row(Activity a, Row row, String titleId, ModStore.Mod m, boolean enabled, Consumer<ModKits.Kit> change) {
        State s = state(a, titleId, m);
        if (s.port == null) return null;
        String id = titleId.toUpperCase(Locale.ROOT);
        if (s.old != null) return row.make("Added before mod kits. Add the mod once more to get version " + s.old + " and its updates.", null);
        View.OnClickListener tap = Haptics.on(Haptics.Word.TICK, v -> whatsNew(a, id, m.name, s, change));
        String date = KitsUi.day(ModKits.date(a, id, s.port, s.version)), now = s.version + (date == null ? "" : ", " + date);
        View r;
        if (s.update != null) {
            String line = "";
            for (ModKits.Note n : ModKits.notes(a, id, s.port)) if (n.version.equals(s.update.version) && !n.kind.equals(ModKits.ABOUT)) { line = " " + n.text; break; }
            r = row.make(s.update.version + " is ready." + line, tap);
            TextView chip = PUi.chip(a, "Update");
            chip.setSingleLine(true);
            chip.setBackground(PUi.round(PUi.col(a, R.color.bn_banana), PUi.dp(a, 999), 0, 0));
            chip.setTextColor(PUi.col(a, R.color.bn_on_banana));
            LinearLayout.LayoutParams p = PUi.wrap();
            p.rightMargin = PUi.dp(a, 6);
            if (r instanceof LinearLayout) ((LinearLayout) r).addView(chip, Math.max(0, ((LinearLayout) r).getChildCount() - 1), p);   // before the chevron
        } else r = row.make(now + (s.newer != null ? ". Version " + s.newer.version + " needs a newer Peanuts Native." : ". What's new"), tap);
        r.setEnabled(enabled);
        r.setAlpha(enabled ? 1f : 0.4f);
        return r;
    }

    /** What's new: every version's notes, newest first, the one in use marked, and the way to another version */
    private static void whatsNew(Activity a, String titleId, String name, State s, Consumer<ModKits.Kit> change) {
        LinearLayout wrap = new LinearLayout(a);
        wrap.setOrientation(LinearLayout.VERTICAL);
        LinearLayout entry = null;
        String shown = "", kind = "";
        List<ModKits.Note> notes = ModKits.notes(a, titleId, s.port);
        for (ModKits.Note n : notes) {
            if (!n.version.equals(shown)) {
                shown = n.version;
                kind = "";
                entry = new LinearLayout(a);
                entry.setOrientation(LinearLayout.VERTICAL);
                entry.setBackground(PUi.round(PUi.col(a, R.color.bn_tint), PUi.dp(a, 16), 0, 0));
                entry.setPadding(PUi.dp(a, 16), PUi.dp(a, 12), PUi.dp(a, 16), PUi.dp(a, 12));
                ModKits.Kit k = ModKits.find(a, titleId, s.port, shown);
                entry.addView(PUi.text(a, shown + (shown.equals(s.version) ? ", in use" : k != null && !k.runs() ? ", needs a newer Peanuts Native" : ""), 15, R.color.bn_text, 700), PUi.wrap());
                String d = k == null ? null : KitsUi.day(k.date);
                if (d != null) entry.addView(PUi.small(a, d), PUi.wrap());
                PUi.add(wrap, entry, 10);
            }
            if (!n.kind.equals(kind) && !n.kind.equals(ModKits.ABOUT))
                PUi.add(entry, PUi.text(a, n.kind.equals(ModKits.NEW) ? "New" : n.kind.equals(ModKits.FIXED) ? "Fixed" : "Not in it", 13, R.color.bn_accent, 700), 8);
            kind = n.kind;
            PUi.add(entry, PUi.body(a, n.text), 3);
        }
        if (notes.isEmpty()) PUi.add(wrap, PUi.body(a, "No notes for this mod kit yet."), 10);
        android.app.AlertDialog.Builder d = PUi.sheet(a, "What's new in " + name, wrap).setNegativeButton(s.update != null ? "Later" : "Close", null);
        if (s.update != null) d.setPositiveButton("Update to " + s.update.version, Feel.confirm((x, w) -> change.accept(s.update)));
        if (s.back != null) d.setNeutralButton("Go back to " + s.back.version, Feel.confirm((x, w) -> change.accept(s.back)));
        d.show();
    }
}
