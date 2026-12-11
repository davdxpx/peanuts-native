package dev.peanuts.app;

import android.app.Activity;
import android.content.ContentValues;
import android.graphics.Bitmap;
import android.graphics.Rect;
import android.net.Uri;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.provider.MediaStore;
import android.view.PixelCopy;
import android.view.SurfaceView;
import android.widget.Toast;

import java.io.OutputStream;

/**
 * The on-screen Capture button: a picture of the game as it is on screen (PixelCopy of the game's surface, the picture's rectangle only, no controls), saved
 * as a PNG to Pictures/Peanuts through MediaStore (no permission needed), then "Picture saved". One at a time.
 */
final class GameCapture {
    private GameCapture() {}

    private static boolean busy;

    /** picture: the game's picture in the view's pixels; the surface's buffer may be another size (a fixed size on a TV), so it is scaled to the buffer */
    static void take(Activity a, SurfaceView surface, Rect picture, String name) {
        Rect frame = surface.getHolder().getSurfaceFrame();
        if (busy || surface.getWidth() <= 0 || surface.getHeight() <= 0 || frame.isEmpty() || !surface.getHolder().getSurface().isValid()) return;
        float sx = frame.width() / (float) surface.getWidth(), sy = frame.height() / (float) surface.getHeight();
        Rect src = new Rect(Math.round(picture.left * sx), Math.round(picture.top * sy), Math.round(picture.right * sx), Math.round(picture.bottom * sy));
        if (!src.intersect(0, 0, frame.width(), frame.height()) || src.width() <= 0 || src.height() <= 0) return;
        busy = true;
        Bitmap bmp = Bitmap.createBitmap(src.width(), src.height(), Bitmap.Config.ARGB_8888);
        Handler ui = new Handler(Looper.getMainLooper());
        try {
            PixelCopy.request(surface, src, bmp, result -> {
                if (result != PixelCopy.SUCCESS) { busy = false; bmp.recycle(); Native.note("capture: PixelCopy failed (" + result + ")"); done(a, false); return; }
                new Thread(() -> {   // the PNG off the main thread
                    boolean ok = save(a, bmp, name);
                    bmp.recycle();
                    ui.post(() -> { busy = false; done(a, ok); });
                }, "capture").start();
            }, ui);
        } catch (IllegalArgumentException e) {   // the surface went away between the check and the copy
            busy = false; bmp.recycle();
            Native.note("capture: not taken: " + e);
            done(a, false);
        }
    }

    private static boolean save(Activity a, Bitmap bmp, String name) {
        ContentValues v = new ContentValues();
        v.put(MediaStore.Images.Media.DISPLAY_NAME, name + ".png");
        v.put(MediaStore.Images.Media.MIME_TYPE, "image/png");
        v.put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/Peanuts");
        v.put(MediaStore.Images.Media.IS_PENDING, 1);
        Uri uri = null;
        try {
            uri = a.getContentResolver().insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, v);
            if (uri == null) throw new java.io.IOException("no MediaStore entry");
            try (OutputStream out = a.getContentResolver().openOutputStream(uri)) {
                if (out == null || !bmp.compress(Bitmap.CompressFormat.PNG, 100, out)) throw new java.io.IOException("not written");
            }
            v.clear();
            v.put(MediaStore.Images.Media.IS_PENDING, 0);
            a.getContentResolver().update(uri, v, null, null);
            Native.note("capture: saved Pictures/Peanuts/" + name + ".png");
            return true;
        } catch (java.io.IOException | RuntimeException e) {
            Native.note("capture: not saved: " + e);
            if (uri != null) a.getContentResolver().delete(uri, null, null);   // the half-written entry we made
            return false;
        }
    }

    private static void done(Activity a, boolean ok) {
        dev.peanuts.ui.Toasts.makeText(a, ok ? "Picture saved" : "The picture was not saved. Try again.", Toast.LENGTH_SHORT).show();   // the theme's note, as every screen
    }
}
