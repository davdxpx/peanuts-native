package dev.nxnative.android;

import android.app.Activity;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.SeekBar;
import android.widget.TextView;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

import dev.peanuts.touch.Colors;
import dev.peanuts.touch.ControllerSettings;
import dev.peanuts.touch.ControlsDoc;
import dev.peanuts.touch.GameLayouts;
import dev.peanuts.ui.Icons;
import dev.peanuts.ui.PUi;

/**
 * Settings › Controls › On-screen controller, for all games: a preview of the layout a game gets on this screen (TouchControls.withoutHost, laid out for the
 * game's landscape window and drawn smaller; a touch lights the control), then the rows. Layout: Edit layout (TouchEditor, the editor without a game: the
 * layout for all games), Games with their own layout (each one's pref "layout@<title ID>", GameLayouts; opening one resets it), Buttons shown, and the
 * editor's Snap to grid and Grid size. Share: Export and Import of the layout for all games (a .pnc file, or a RetroArch overlay). Show: Auto / On / Off and
 * the show / hide button. Look: Size, Opacity, Fit to screen, Spacing and offset (for landscape and portrait), Colors (TouchColors) and Skin (TouchSkins). Feel: Vibrate on
 * press, the sticks. Every row is kept at once in the touch_controls prefs, for every game (commit: a game's process reads them); the defaults are
 * ControllerSettings'. The in-game quick menu keeps Show, Opacity, Size and Edit layout (TouchControls.controlRows).
 */
public final class TouchPage extends Activity {
    private static final int SLIDER_STEP = 5;
    private static final int EXPORT = 1, IMPORT = 2;
    private static final long MAX_FILE = 1 << 20;   // a layout file is a few KB; anything this big is not one
    private static final String[][] SHIFT_WORDS = {{"Spacing across", "Closer", "Wider"}, {"Spacing up and down", "Closer", "Wider"},
            {"Offset across", "Left", "Right"}, {"Offset up and down", "Up", "Down"}};

    private TouchControls preview;
    private PUi.Setting shownRow, gamesRow, colorsRow, skinRow;
    private String titleId;   // one game's page (its game page's Controls): its own settings, else null for every game
    private final java.util.List<Runnable> sliders = new java.util.ArrayList<>();   // each slider reads its pref again (back on the page, after Import)

    static void open(Activity a) { a.startActivity(new Intent(a, TouchPage.class)); }
    /** The page for one game: what is set here is that game's own (pref "<key>@<title ID>"); what is not stays as for every game */
    static void open(Activity a, String titleId, String name) { a.startActivity(new Intent(a, TouchPage.class).putExtra("title_id", titleId).putExtra("name", name)); }

    private SharedPreferences prefs() { return Prefs.open(this, "touch_controls"); }

    /** The game page's On-screen controller row: whether the game has settings or a layout of its own */
    static String gameLabel(Activity a, String titleId) {
        java.util.Map<String, ?> all = Prefs.open(a, "touch_controls").getAll();
        boolean settings = !ControllerSettings.owned(all.keySet(), titleId).isEmpty(), layout = all.containsKey(GameLayouts.key(titleId));
        return settings && layout ? "Its own settings and layout" : settings ? "Its own settings" : layout ? "Its own layout" : "As for all games";
    }
    /** Where a row writes: the game's own pref on a game's page, else every game's */
    private String k(String key) { return ControllerSettings.gameKey(key, titleId); }
    /** Where a row reads: the game's own pref when it has one, else every game's */
    private String r(String key) { return ControllerSettings.own(prefs().getAll().keySet(), key, titleId); }

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        FrameLayout frame = new FrameLayout(this);
        frame.setBackgroundColor(PUi.col(this, R.color.bn_bg));
        frame.addView(new BananaBackgroundView(this), new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(frame);
        LinearLayout content = PUi.page(this, frame, 900);
        titleId = getIntent().getStringExtra("title_id");
        String name = getIntent().getStringExtra("name");
        content.addView(titleId == null ? PUi.header(this, PUi.back(this, v -> finish()), "On-screen controller", "For all games", null)
                : PUi.header(this, PUi.back(this, v -> finish()), "On-screen controller", name != null ? name + ": its own settings" : "This game's own settings", null));
        preview = TouchControls.withoutHost(this);
        if (titleId != null) preview.setGame(titleId);
        preview.onLaidOut = () -> preview.post(() -> shownRow.value(ControllerSettings.shownLabel(preview.laidOut())));   // after the layout pass it runs in
        preview.onTap = () -> { if (!oldLayoutWaits()) TouchEditor.open(this, titleId); };   // full screen: edit, or Try the controls there
        View box = previewBox(this, preview);
        PUi.add(content, box, 8, (LinearLayout.LayoutParams) box.getLayoutParams());   // its own params: centred
        PUi.add(content, PUi.small(this, "Tap the preview to edit and try the controls full screen."), 6);

        LinearLayout layout = card(content, "Layout");
        layout.addView(row("touch-controls", "Edit layout", titleId == null ? "For all games. A game's own layout is edited on its game page or in the game." : "This game's own layout. Its first change starts from the layout for all games.",
                v -> { if (!oldLayoutWaits()) TouchEditor.open(this, titleId); }).chevron(this).view);
        if (titleId == null) {
            gamesRow = row("game", "Games with their own layout", null, v -> games()).chevron(this);
            layout.addView(gamesRow.view);
        }
        shownRow = row("buttons", "Buttons shown", null, v -> { if (!oldLayoutWaits()) preview.buttons(() -> {}); }).chevron(this);
        layout.addView(shownRow.view);
        if (titleId == null) {   // the editor's grid, for every game
            layout.addView(toggle("view-covers", "Snap to grid", "A moved control lands on the grid", "grid", ControllerSettings.GRID).view);
            PUi.Setting grid = row("display", "Grid size", prefs().getInt("grid_size", ControllerSettings.GRID_DP) + " dp", null).chevron(this);
            grid.view.setOnClickListener(v -> {
                int[] sizes = ControllerSettings.GRID_SIZES;
                String[] names = new String[sizes.length];
                int at = 0, now = prefs().getInt("grid_size", ControllerSettings.GRID_DP);
                for (int k = 0; k < sizes.length; k++) { names[k] = sizes[k] + " dp"; if (sizes[k] == now) at = k; }
                new dev.peanuts.ui.Sheet(this).setTitle("Grid size").setSingleChoiceItems(names, at, (d, w) -> {
                    prefs().edit().putInt("grid_size", sizes[w]).commit();
                    grid.value(names[w]);
                    d.dismiss();
                }).setNegativeButton("Cancel", null).show();
            });
            layout.addView(grid.view);

            LinearLayout share = card(content, "Share");   // the file holds the layout for all games
            share.addView(row("share", "Export layout", "The layout for all games with its colors, size and opacity, as a .pnc file", v -> startActivityForResult(
                    new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/octet-stream")   // not JSON: the name keeps .pnc
                            .putExtra(Intent.EXTRA_TITLE, TouchColors.layout(this).name + ".pnc"), EXPORT)).view);
            share.addView(row("download", "Import layout", "A .pnc file, or a RetroArch overlay (.cfg) taken over as this screen's layout", v -> startActivityForResult(
                    new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), IMPORT)).view);
        }

        LinearLayout show = card(content, "Show");
        PUi.Setting mode = row("eye", "Show", modeLabel(TouchControls.mode(this, titleId)), null).chevron(this);
        mode.view.setOnClickListener(v -> new dev.peanuts.ui.Sheet(this).setTitle("Show")
                .setSingleChoiceItems(TouchControls.MODE_NAMES, TouchControls.mode(this, titleId), (d, w) -> { prefs().edit().putInt(k("mode"), w).commit(); mode.value(modeLabel(w)); d.dismiss(); })
                .setNegativeButton("Cancel", null).show());
        show.addView(mode.view);
        PUi.Setting after = row("clock", "Hide after no touch", afterLabel(prefs().getInt(r("hide_after"), ControllerSettings.HIDE_AFTER)), null).chevron(this);
        after.view.setOnClickListener(v -> {
            int[] secs = dev.peanuts.touch.AutoHide.AFTER;
            String[] names = new String[secs.length];
            int at = 0, now = prefs().getInt(r("hide_after"), ControllerSettings.HIDE_AFTER);
            for (int k = 0; k < secs.length; k++) { names[k] = secs[k] == 0 ? "Off" : secs[k] + " s"; if (secs[k] == now) at = k; }
            new dev.peanuts.ui.Sheet(this).setTitle("Hide after no touch").setSingleChoiceItems(names, at, (d, w) -> {
                prefs().edit().putInt(k("hide_after"), secs[w]).commit();
                after.value(afterLabel(secs[w]));
                d.dismiss();
            }).setNegativeButton("Cancel", null).show();
        });
        show.addView(after.view);
        PUi.Setting button = toggle("eye", "Show / hide button", "The small button at the top centre that hides the controls", "button", ControllerSettings.BUTTON);
        button.toggle.setOnCheckedChangeListener((b, on) -> { prefs().edit().putBoolean(k("button"), on).commit(); Icons.tile(tile(button), on ? "eye" : "eye-off"); preview.reload(); });
        Icons.tile(tile(button), button.toggle.isChecked() ? "eye" : "eye-off");
        show.addView(button.view);

        LinearLayout look = card(content, "Look");
        look.addView(slider("scale", "Size", "scale", ControllerSettings.SIZE, 60, 150));
        look.addView(slider("layers", "Opacity", "opacity", ControllerSettings.OPACITY, 10, 100));
        look.addView(toggle("aspect", "Fit to screen", "Shrinks the controls on a short screen", "fit", ControllerSettings.FIT).view);
        if (titleId == null) {   // the spacing and the colours are for every game
            look.addView(row("aim", "Spacing and offset", "Landscape and portrait", v -> spacing()).chevron(this).view);
            colorsRow = row("prism", "Colors", null, v -> TouchColors.open(this)).chevron(this);
            look.addView(colorsRow.view);
        }
        skinRow = row("picture", "Skin", null, v -> TouchSkins.open(this, titleId, name)).chevron(this);   // for all games, or this game's own
        look.addView(skinRow.view);

        LinearLayout feel = card(content, "Feel");
        feel.addView(toggle("haptics", "Vibrate on press", null, "haptics", ControllerSettings.HAPTICS).view);
        feel.addView(toggle("beside", "Touch beside the buttons", "Goes to the game's touch screen", "beside", ControllerSettings.BESIDE).view);
        feel.addView(stickRow(false));
        feel.addView(stickRow(true));
        feel.addView(slider("motion", "Swipe sensitivity", "swipe", ControllerSettings.SWIPE, 25, 300));

        if (titleId != null) {   // a game's page: its own settings go, every game's stay
            LinearLayout reset = card(content, "This game");
            reset.addView(row("undo", "Use the settings for all games", "Removes what is set here for this game; its own layout stays", v -> PUi.confirmDanger(this, "Use the settings for all games?",
                    "Everything set on this page for this game goes, and it uses the settings for all games again. Its own layout stays (Edit layout, Reset).", "Use them", () -> {
                        SharedPreferences.Editor e = prefs().edit();
                        for (String own : ControllerSettings.owned(prefs().getAll().keySet(), titleId)) e.remove(own);
                        e.commit();
                        recreate();
                    })).chevron(this).view);
            PadFocus.watch(getWindow());
            return;
        }

        LinearLayout reset = card(content, "Reset");
        reset.addView(row("undo", "Reset the controls", "Size, Opacity, Fit, Vibrate and Spacing back to the defaults; the layout stays", v -> PUi.confirmDanger(this, "Reset the controls?",
                "Size, Opacity, Fit to screen, Vibrate on press and Spacing and offset go back to their defaults, for every game. The layout, Show and the grid stay.", "Reset", this::resetSettings)).chevron(this).view);
        PadFocus.watch(getWindow());
    }

    @Override protected void onResume() {
        super.onResume();
        refresh();
    }

    /** What may have changed since the rows were built (the editor, Colors, a game's quick menu, Import): read again */
    private void refresh() {
        preview.reload();
        if (gamesRow != null) gamesRow.value(gamesLabel(GameLayouts.games(prefs().getAll()).size()));   // a game may have made its own since
        if (colorsRow != null) colorsRow.value(Colors.name(TouchColors.look(this)));
        skinRow.value(TouchSkins.label(this, titleId));
        for (Runnable s : sliders) s.run();
    }

    /** Left stick / Right stick: Fixed, Floating, Hidden (and Swipe for the right one), for every game; the line under it says what the mode does */
    private View stickRow(boolean right) {
        int count = right ? 4 : 3;
        String[] names = java.util.Arrays.copyOf(TouchControls.STICK_NAMES, count);
        PUi.Setting row = row("controller", right ? "Right stick" : "Left stick", null, null).chevron(this);
        Runnable value = () -> row.value(stickLabel(StickFloat.mode(stickNow(right))));
        value.run();
        row.view.setOnClickListener(v -> new dev.peanuts.ui.Sheet(this).setTitle(right ? "Right stick" : "Left stick")
                .setSingleChoiceItems(names, StickFloat.mode(stickNow(right)), (d, w) -> {
                    if (titleId == null) TouchControls.stickMode(this, right, StickFloat.MODES[w]);
                    else prefs().edit().putString(k(right ? "stick_r" : "stick_l"), StickFloat.MODES[w]).commit();   // a game's own: over any layout's mode
                    value.run(); preview.reload(); d.dismiss();
                })
                .setNegativeButton("Cancel", null).show());
        return row.view;
    }

    /** A stick's mode as this page shows it: the game's own, else every game's */
    private String stickNow(boolean right) {
        String own = titleId == null ? null : prefs().getString(k(right ? "stick_r" : "stick_l"), null);
        return own != null ? own : TouchControls.stickMode(this, right);
    }

    /** A stick mode's value: what it does */
    private static String stickLabel(int m) {
        return m == StickFloat.FLOATING ? "Floating: it comes to your thumb near it" : m == StickFloat.HIDDEN ? "Hidden: anywhere on its half, drawn under your thumb"
                : m == StickFloat.SWIPE ? "Swipe: turns the camera as you swipe its half" : "Fixed: where it is drawn";
    }

    /** Games with their own layout's value: how many */
    private static String gamesLabel(int n) { return n == 0 ? "None" : n == 1 ? "1 game" : n + " games"; }

    /** Games with their own layout: each by name; open one to reset it, so it uses the layout for all games again */
    private void games() {
        java.util.List<String> ids = new java.util.ArrayList<>(GameLayouts.games(prefs().getAll()));
        if (ids.isEmpty()) {
            new dev.peanuts.ui.Sheet(this).setTitle("Games with their own layout")
                    .setMessage("None yet. In a game, Edit layout changes that game's own layout first.").setPositiveButton("OK", null).show();
            return;
        }
        String[] names = new String[ids.size()];
        for (int k = 0; k < names.length; k++) names[k] = dev.peanuts.build.BuildLogShare.gameName(this, ids.get(k));
        new dev.peanuts.ui.Sheet(this).setTitle("Games with their own layout")
                .setItems(names, (d, k) -> Ui.confirmDanger(this, "Reset " + names[k] + "'s layout?", "It uses the layout for all games again.", "Reset", () -> {
                    prefs().edit().remove(GameLayouts.key(ids.get(k))).commit();   // only that game's own layout
                    gamesRow.value(gamesLabel(GameLayouts.games(prefs().getAll()).size()));
                }))
                .setNegativeButton("Close", null).show();
    }

    /** Reset the controls: the Look and Feel rows back to ControllerSettings' defaults (their prefs removed), the layout untouched; the page is built again to show them */
    private void resetSettings() {
        SharedPreferences.Editor e = prefs().edit().remove("scale").remove("opacity").remove("fit").remove("haptics");
        for (String shift : ControllerSettings.SHIFTS) e.remove(ControllerSettings.shiftKey(shift, true)).remove(ControllerSettings.shiftKey(shift, false));
        e.commit();
        recreate();
    }

    /** A layout moved in groups by an earlier version moves over in the first game, where the picture's place is known: editing here would keep it for a guessed picture */
    private boolean oldLayoutWaits() {
        if (!preview.legacyPending()) return false;
        new dev.peanuts.ui.Sheet(this).setTitle("Start a game first")
                .setMessage("The controls you moved in an earlier version move over to the new layout the first time a game runs, because the picture's place is known only there. Edit the layout after that.")
                .setPositiveButton("OK", null).show();
        return true;
    }

    /** Hide after no touch's value */
    private static String afterLabel(int s) { return s <= 0 ? "Off" : "After " + s + " s. Tap the screen to bring it back"; }

    /** Show's value: what each choice does */
    private static String modeLabel(int m) {
        return m == TouchControls.MODE_AUTO ? "Auto: hides when you use a controller, back when it disconnects"
                : m == TouchControls.MODE_ON ? "On: also while you use a controller" : "Off: never shown";
    }

    /** The preview: the controls laid out for the game's window in landscape (so for the layout a game gets), drawn smaller, at most 480 dp wide */
    static View previewBox(Activity a, TouchControls preview) {
        android.graphics.Rect b = a.getWindowManager().getMaximumWindowMetrics().getBounds();
        int gameW = Math.max(b.width(), b.height()), gameH = Math.min(b.width(), b.height());
        preview.setPivotX(0);
        preview.setPivotY(0);
        FrameLayout box = new FrameLayout(a) {
            @Override protected void onMeasure(int ws, int hs) {
                int w = Math.min(MeasureSpec.getSize(ws), PUi.dp(getContext(), 480));
                float s = w / (float) gameW;
                preview.setScaleX(s);
                preview.setScaleY(s);
                super.onMeasure(MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(Math.round(gameH * s), MeasureSpec.EXACTLY));
            }
        };
        box.setContentDescription("Preview of the on-screen controller");
        box.setBackground(PUi.round(Color.BLACK, PUi.dp(a, 12), 0, 0));
        box.setClipToOutline(true);
        box.addView(preview, new FrameLayout.LayoutParams(gameW, gameH));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.gravity = android.view.Gravity.CENTER_HORIZONTAL;
        box.setLayoutParams(lp);
        return box;
    }

    // ---- Rows ----
    private LinearLayout card(LinearLayout content, String label) { return card(this, content, label); }
    static LinearLayout card(Activity a, LinearLayout content, String label) {
        PUi.add(content, PUi.section(a, label), PUi.SECTION_GAP);
        return PUi.add(content, PUi.listCard(a), 8);
    }

    private static TextView tile(PUi.Setting s) { return (TextView) s.view.getChildAt(0); }

    /** A row with its Peanuts icon, its title and the line under it */
    private PUi.Setting row(String icon, String title, String line, View.OnClickListener l) { return row(this, icon, title, line, l); }
    static PUi.Setting row(Activity a, String icon, String title, String line, View.OnClickListener l) {
        PUi.Setting s = new PUi.Setting(a, "", title, l).value(line);
        Icons.tile(tile(s), icon);
        return s;
    }

    /** A row with a switch, kept in the pref key at once; the whole row flips it */
    private PUi.Setting toggle(String icon, String title, String line, String key, boolean dflt) {
        PUi.Setting s = row(icon, title, line, null);
        s.toggle(this, prefs().getBoolean(r(key), dflt), (b, on) -> { prefs().edit().putBoolean(k(key), on).commit(); preview.reload(); });
        s.view.setOnClickListener(v -> s.toggle.toggle());
        return s;
    }

    /** A row with a slider under it, lo to hi % in steps of 5, kept in the float pref key at once (a fraction) */
    private View slider(String icon, String title, String key, float dflt, int lo, int hi) {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        PUi.Setting s = row(icon, title, null, null);
        s.view.setClickable(false);
        s.view.setFocusable(false);
        SeekBar sb = new SeekBar(this);
        sb.setMax((hi - lo) / SLIDER_STEP);
        sb.setProgress(Math.round((prefs().getFloat(r(key), dflt) * 100 - lo) / SLIDER_STEP));
        sb.setContentDescription(title);
        Runnable value = () -> s.value((lo + sb.getProgress() * SLIDER_STEP) + " %");
        value.run();
        sliders.add(() -> sb.setProgress(Math.round((prefs().getFloat(r(key), dflt) * 100 - lo) / SLIDER_STEP)));
        sb.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override public void onProgressChanged(SeekBar b, int v, boolean user) {
                value.run();
                if (!user) return;
                prefs().edit().putFloat(k(key), (lo + v * SLIDER_STEP) / 100f).commit();
                preview.reload();
            }
            @Override public void onStartTrackingTouch(SeekBar b) {}
            @Override public void onStopTrackingTouch(SeekBar b) {}
        });
        box.addView(s.view);
        int p = PUi.dp(this, 8);
        sb.setPadding(sb.getPaddingLeft() + p, sb.getPaddingTop(), sb.getPaddingRight() + p, sb.getPaddingBottom() + p);
        box.addView(sb);
        return box;
    }

    // ---- The file: the layout for all games, its colors, size and opacity ----
    @Override protected void onActivityResult(int req, int res, Intent data) {
        super.onActivityResult(req, res, data);
        Uri uri = data == null ? null : data.getData();
        if (res != RESULT_OK || uri == null) return;
        if (req == EXPORT) export(uri);
        else if (req == IMPORT) importFrom(uri);
    }

    /** Export: always our format (.pnc), the look's opacity and size from their prefs */
    private void export(Uri uri) {
        SharedPreferences p = prefs();
        String text = Colors.export(TouchColors.layout(this), p.getFloat("opacity", ControllerSettings.OPACITY), p.getFloat("scale", ControllerSettings.SIZE));
        try (OutputStream out = getContentResolver().openOutputStream(uri, "wt")) {
            if (out == null) throw new java.io.IOException("no stream");
            out.write(text.getBytes(StandardCharsets.UTF_8));
            dev.peanuts.ui.Toasts.makeText(this, "Layout and colors exported", android.widget.Toast.LENGTH_SHORT).show();   // the theme's note, as every screen
        } catch (java.io.IOException | SecurityException e) {
            android.util.Log.w("nxnative", "on-screen controls: export failed: " + e);
            failed("The file was not written", "Your layout and colors are as they were. Pick another place and try again.");
        }
    }

    /** Import: a .pnc (or a .json of an earlier version), or a RetroArch overlay; checked first, nothing changes when it fails, then kept after a question */
    private void importFrom(Uri uri) {
        ControlsDoc d;
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            if (in == null) throw new java.io.IOException("no stream");
            ByteArrayOutputStream buf = new ByteArrayOutputStream();
            byte[] b = new byte[8192];
            for (int k; (k = in.read(b)) > 0; ) {
                buf.write(b, 0, k);
                if (buf.size() > MAX_FILE) throw new IllegalArgumentException("This file is not an on-screen controller layout.");
            }
            String text = buf.toString(StandardCharsets.UTF_8.name());
            if (dev.peanuts.touch.OverlayImport.looksLike(text)) { overlay(text); return; }
            d = ControlsDoc.read(text);
        } catch (IllegalArgumentException e) {
            failed("The file was not imported", e.getMessage() + " Nothing was changed.");
            return;
        } catch (java.io.IOException | SecurityException e) {
            android.util.Log.w("nxnative", "on-screen controls: import failed: " + e);
            failed("The file was not imported", "It could not be read. Nothing was changed.");
            return;
        }
        ControlsDoc file = d;
        Ui.confirmDanger(this, "Replace your layout and colors?", "The layout for all games and the colors become the file's. Games with their own layout keep it.", "Replace", () -> {
            SharedPreferences.Editor e = prefs().edit();
            if (!Float.isNaN(file.look.opacity)) e.putFloat("opacity", file.look.opacity);
            if (!Float.isNaN(file.look.size)) e.putFloat("scale", file.look.size);
            file.look.opacity = Float.NaN; file.look.size = Float.NaN;   // kept in their own prefs
            e.putString(GameLayouts.ALL, file.write()).commit();
            refresh();
            dev.peanuts.ui.Toasts.makeText(this, "Layout and colors imported", android.widget.Toast.LENGTH_SHORT).show();
        });
    }

    /** A RetroArch overlay: its controls become this screen's in the layout for all games (the shape the preview lays out, a game's landscape window); the
     *  colours, the other screens and games with their own layout stay. Throws as ControlsDoc.read does */
    private void overlay(String text) {
        String screen = preview.screen();
        float[] wh = preview.sizeInUnits();
        if (screen == null || wh[0] <= 0) throw new IllegalArgumentException("The preview is not ready yet. Try again.");
        dev.peanuts.touch.OverlayImport.Result r = dev.peanuts.touch.OverlayImport.read(text, wh[0], wh[1]);
        ControlsDoc d = ControlsDoc.read(TouchColors.layout(this).write());
        d.screens.put(screen, r.controls);
        ControlsDoc file = ControlsDoc.read(d.write());   // checked as a file of ours is
        String left = r.skipped.isEmpty() ? "" : " Left out, as the Switch has no button for them: " + String.join(", ", r.skipped) + ".";
        Ui.confirmDanger(this, "Use the RetroArch layout?", "The layout for all games on this screen becomes the overlay's " + r.taken + " controls; the ones it does not have are hidden. "
                + "The colors, other screens and games with their own layout stay." + left, "Use it", () -> {
            prefs().edit().putString(GameLayouts.ALL, file.write()).commit();
            refresh();
            dev.peanuts.ui.Toasts.makeText(this, "RetroArch layout taken over", android.widget.Toast.LENGTH_SHORT).show();
        });
    }

    private void failed(String title, String what) { new dev.peanuts.ui.Sheet(this).setTitle(title).setMessage(what).setPositiveButton("OK", null).show(); }

    /** Spacing and offset, for landscape and portrait apart: four sliders of -20 to 20 % of the screen each, kept at once */
    private void spacing() {
        int max = ControllerSettings.SHIFT_MAX;
        String[] steps = new String[2 * max + 1];
        for (int i = -max; i <= max; i++) steps[i + max] = (i > 0 ? "+" : "") + i + " %";
        dev.peanuts.ui.Sheet.Body box = new dev.peanuts.ui.Sheet.Body(this), sliders = new dev.peanuts.ui.Sheet.Body(this);
        boolean[] land = {true};
        Runnable fill = () -> {
            sliders.removeAllViews();
            for (int k = 0; k < ControllerSettings.SHIFTS.length; k++) {
                String key = ControllerSettings.shiftKey(ControllerSettings.SHIFTS[k], land[0]);
                sliders.group(dev.peanuts.ui.Sheet.slider(this, SHIFT_WORDS[k][0], steps, Math.round(prefs().getFloat(key, 0) * 100) + max,
                        SHIFT_WORDS[k][1], SHIFT_WORDS[k][2], i -> { prefs().edit().putFloat(key, (i - max) / 100f).commit(); preview.reload(); }));
            }
        };
        box.group(dev.peanuts.ui.Sheet.tabs(this, new String[] {"Landscape", "Portrait"}, 0, i -> { land[0] = i == 0; fill.run(); }));
        box.group(sliders);
        fill.run();
        PUi.sheet(this, "Spacing and offset", box).setPositiveButton("Done", null).show();
    }
}
