package dev.peanuts.ui;

import android.app.Activity;
import android.app.ActivityManager;
import android.app.AlertDialog;
import android.os.Bundle;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ProgressBar;

import dev.nxnative.android.R;

import java.io.File;

/**
 * Android's Clear storage for this app (the manifest's manageSpaceActivity: Settings › Apps › Peanuts Native › Storage shows Manage space in its place).
 * Clearing the app's data takes the saves, their backups and the builds in the app's storage with it (AppStorage.root), which players did after an update
 * to get past a setup that did not go on, and lost their saves. This page says what goes, with the sizes, before anything is deleted; Delete all is
 * Android's own clear (ActivityManager.clearApplicationUserData), Cancel the default.
 */
public final class ClearDataPage extends Activity {
    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        File ext = getExternalFilesDir(null), root = ext != null ? ext : getFilesDir();   // AppStorage.root
        AlertDialog counting = counting();
        new Thread(() -> {
            long saves = size(new File(root, "saves")) + size(new File(getFilesDir(), "save"));   // the first versions' private saves (GameActivity.saveDir)
            long backups = size(new File(root, "save-backups"));
            long builds = size(new File(root, "packs"));
            runOnUiThread(() -> {
                if (isFinishing() || isDestroyed()) return;   // Cancel or Back while it counted, or a page made anew that counts again
                counting.dismiss();
                ask(saves, backups, builds);
            });
        }, "peanuts-clear-size").start();
    }

    /** Many saves or builds take seconds to count: the page says so, with Cancel, rather than staying empty */
    private AlertDialog counting() {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        PUi.add(box, PUi.body(this, "Counting what this app holds."), 0);
        ProgressBar bar = Strip.card(this);
        bar.setIndeterminate(true);
        PUi.add(box, bar, 14);
        AlertDialog d = PUi.sheet(this, "Delete the app's data?", box).setNegativeButton("Cancel", (x, w) -> finish()).create();
        d.setOnCancelListener(x -> finish());
        d.show();
        return d;
    }

    /** What a clear deletes, in words; Delete all clears it, anything else leaves it */
    private void ask(long saves, long backups, long builds) {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        PUi.add(box, PUi.body(this, "This deletes what only this app holds, and it cannot be undone."), 0);
        PUi.add(box, PUi.body(this, "Your saves, " + size(saves) + "."), 10);
        PUi.add(box, PUi.body(this, "Their backups, " + size(backups) + "."), 4);
        PUi.add(box, PUi.body(this, "The builds in the app's storage, " + size(builds) + ". Every game builds again."), 4);
        PUi.add(box, PUi.body(this, "Your keys, firmware, GPU drivers and settings."), 4);
        PUi.add(box, PUi.small(this, "Your game files and the folders you picked stay. A setup that does not go on after an update needs the next update of the app, not this."), 12);
        AlertDialog d = PUi.sheet(this, "Delete the app's data?", box)
                .setPositiveButton("Delete all", (x, w) -> clear())
                .setNegativeButton("Cancel", null).create();
        d.setOnDismissListener(x -> { if (!isChangingConfigurations()) finish(); });
        d.setOnShowListener(x -> {
            Button yes = d.getButton(AlertDialog.BUTTON_POSITIVE);
            if (yes != null) yes.setTextColor(PUi.col(this, R.color.bn_danger));
            Button no = d.getButton(AlertDialog.BUTTON_NEGATIVE);
            if (no != null) no.requestFocus();
        });
        d.show();
    }

    private void clear() {
        ActivityManager am = getSystemService(ActivityManager.class);
        if (am == null || !am.clearApplicationUserData()) finish();   // on success Android ends the app's processes itself
    }

    static String size(long bytes) {
        return bytes <= 0 ? "none" : dev.peanuts.build.Reimport.size(bytes);
    }

    /** A folder's bytes, every file in it */
    static long size(File f) {
        if (f.isFile()) return f.length();
        File[] kids = f.listFiles();
        long n = 0;
        if (kids != null) for (File k : kids) n += size(k);
        return n;
    }
}
