package dev.peanuts.app;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.Typeface;

import dev.peanuts.touch.Colors;

/**
 * The on-screen controls' look, flat and bold: full fills without a white ring, a soft shadow that lifts them off a bright picture, bold labels, − and +
 * drawn as bars. A pressed button turns white with a dark label and sinks a little; the D-pad's pressed direction gets a white dot under its arrow; a
 * stick's knob has light from above and turns white while held. Each control's fill comes from Colors (NONE: the dark default, more see-through than a
 * colour), its label white or dark by contrast. Opacity makes the fills more see-through; labels, arrows and the faint edge stay clear down to 40 %.
 */
final class ControlsPainter {
    private static final int DARK_INK = Color.rgb(20, 20, 24);
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG), edge = new Paint(Paint.ANTI_ALIAS_FLAG), ink = new Paint(Paint.ANTI_ALIAS_FLAG),
            bar = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final Path path = new Path();
    private final float dp;
    float opacity = 0.7f;

    ControlsPainter(float dp) {
        this.dp = dp;
        edge.setStyle(Paint.Style.STROKE);
        edge.setStrokeWidth(dp);
        ink.setTextAlign(Paint.Align.CENTER);
        ink.setTypeface(Typeface.DEFAULT_BOLD);
        bar.setStyle(Paint.Style.STROKE);
        bar.setStrokeCap(Paint.Cap.ROUND);
        bar.setStrokeJoin(Paint.Join.ROUND);
    }

    // The default dark fill is see-through (56 % at the default opacity of 70 %), a colour stronger (88 %); labels and arrows fade only below 40 %
    private float fillA(int rgb) { return Math.min(1, (rgb == Colors.NONE ? 0.8f : 1.25f) * opacity); }
    private float clear() { return Math.min(1, opacity / 0.4f); }
    private static int argb(float a, int rgb) { return Color.argb(Math.round(255 * Math.max(0, Math.min(1, a))), rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255); }

    /** A fill with its shadow and the faint edge */
    private void base(int rgb, boolean held) {
        fill.setShader(null);
        fill.setColor(held ? argb(0.93f * clear(), 0xFFFFFF) : argb(fillA(rgb), rgb == Colors.NONE ? Colors.DARK : rgb));
        fill.setShadowLayer(2.5f * dp, 0, 1.5f * dp, argb(0.42f * Math.min(1, opacity / 0.7f), 0));
        edge.setColor(argb(0.22f * clear(), 0xFFFFFF));
    }

    private int inkFor(int rgb, boolean held) { return held || Colors.darkInk(rgb) ? argb(0.95f * clear(), DARK_INK) : argb(0.95f * clear(), 0xFFFFFF); }

    /** A round button, or a shoulder's pill (2r wide, 1.24r high); rgb its fill (Colors.fill) */
    void button(Canvas c, float x, float y, float r, String label, boolean shoulder, boolean held, int rgb) {
        if (held) r *= 0.94f;   // a pressed button sinks a little
        base(rgb, held);
        float th;
        if (shoulder) {
            float hh = r * 0.62f;
            rect.set(x - r, y - hh, x + r, y + hh);
            c.drawRoundRect(rect, hh, hh, fill);
            c.drawRoundRect(rect, hh, hh, edge);
            th = 2 * hh * 0.5f;
        } else {
            c.drawCircle(x, y, r, fill);
            c.drawCircle(x, y, r, edge);
            th = r * (label.length() > 1 ? 0.56f : 0.82f);
        }
        int col = inkFor(rgb, held);
        if (label.equals("−") || label.equals("+")) {   // drawn, not a font glyph, so it stays sharp when small
            float l = (shoulder ? r * 0.62f : r) * 0.40f;
            bar.setColor(col);
            bar.setStrokeWidth(Math.max(2.6f, 0.16f * r));
            c.drawLine(x - l, y, x + l, y, bar);
            if (label.equals("+")) c.drawLine(x, y - l, x, y + l, bar);
            return;
        }
        ink.setColor(col);
        ink.setTextSize(th);
        c.drawText(label, x, y - (ink.descent() + ink.ascent()) / 2, ink);
    }

    /** The D-pad: a disc with four bold arrows; held: up, right, down, left as pressed now (a diagonal lights two) */
    void dpad(Canvas c, float x, float y, float r, boolean[] held, int rgb) {
        base(rgb, false);
        c.drawCircle(x, y, r, fill);
        c.drawCircle(x, y, r, edge);
        float s = r * 0.17f, m = r * 0.58f;
        bar.setStrokeWidth(Math.max(2.6f, r * 0.1f));
        fill.setShadowLayer(0, 0, 0, 0);
        for (int k = 0; k < 4; k++) {
            if (held[k]) {   // a white dot under the pressed direction's arrow
                float[] o = rot(0, -m, k);
                fill.setColor(argb(0.93f * clear(), 0xFFFFFF));
                c.drawCircle(x + o[0], y + o[1], r * 0.24f, fill);
            }
            float[] a = rot(-s, -m + s * 0.5f, k), b = rot(0, -m - s * 0.5f, k), d = rot(s, -m + s * 0.5f, k);
            path.reset();
            path.moveTo(x + a[0], y + a[1]); path.lineTo(x + b[0], y + b[1]); path.lineTo(x + d[0], y + d[1]);
            bar.setColor(held[k] ? argb(0.95f * clear(), DARK_INK) : inkFor(rgb, false));
            c.drawPath(path, bar);
        }
    }

    /** A quarter turn clockwise k times (up, right, down, left) */
    private static float[] rot(float px, float py, int k) {
        for (int t = 0; t < k; t++) { float q = px; px = -py; py = q; }
        return new float[] {px, py};
    }

    /** A stick: its base and a large knob with light from above, moved by (sx, sy) of -1..1 (up positive), white while held */
    void stick(Canvas c, float x, float y, float r, float sx, float sy, int rgb) {
        boolean held = sx != 0 || sy != 0;
        base(rgb, false);
        fill.setColor(argb(fillA(rgb) * 0.7f, rgb == Colors.NONE ? Colors.DARK : rgb));
        c.drawCircle(x, y, r, fill);
        c.drawCircle(x, y, r, edge);
        float kr = r * 0.52f, kx = x + sx * r * 0.5f, ky = y - sy * r * 0.5f, a = 0.95f * clear();
        int top, bottom;
        if (held) { top = 0xFFFFFF; bottom = 0xCFCFD6; }
        else if (rgb == Colors.NONE) { top = 0x55555E; bottom = 0x232329; }
        else { top = mix(rgb, 0xFFFFFF, 0.25f); bottom = mix(rgb, 0, 0.15f); }
        fill.setShader(new RadialGradient(kx, ky - kr * 0.36f, kr * 1.4f, argb(a, top), argb(a, bottom), Shader.TileMode.CLAMP));
        c.drawCircle(kx, ky, kr, fill);
        fill.setShader(null);
        fill.setShadowLayer(0, 0, 0, 0);
        c.drawCircle(kx, ky, kr, edge);
    }

    private static int mix(int a, int b, float t) {
        int r = Math.round((a >> 16 & 255) * (1 - t) + (b >> 16 & 255) * t), g = Math.round((a >> 8 & 255) * (1 - t) + (b >> 8 & 255) * t),
                bl = Math.round((a & 255) * (1 - t) + (b & 255) * t);
        return r << 16 | g << 8 | bl;
    }

    /** Home (a house) or Capture (a rounded square with a dot): a round button of the same look, the sign drawn in its label's colour */
    void icon(Canvas c, float x, float y, float r, boolean home, boolean held, int rgb) {
        if (held) r *= 0.94f;
        base(rgb, held);
        c.drawCircle(x, y, r, fill);
        c.drawCircle(x, y, r, edge);
        int col = inkFor(rgb, held);
        bar.setColor(col);
        bar.setStrokeWidth(Math.max(2f, 0.12f * r));
        float k = r * 0.46f;
        if (home) {
            path.reset();
            path.moveTo(x - k, y - k * 0.05f); path.lineTo(x, y - k); path.lineTo(x + k, y - k * 0.05f);   // the roof
            path.moveTo(x - k * 0.7f, y - k * 0.3f); path.lineTo(x - k * 0.7f, y + k * 0.8f); path.lineTo(x + k * 0.7f, y + k * 0.8f); path.lineTo(x + k * 0.7f, y - k * 0.3f);
            c.drawPath(path, bar);
        } else {
            rect.set(x - k, y - k, x + k, y + k);
            c.drawRoundRect(rect, k * 0.35f, k * 0.35f, bar);
            fill.setShader(null);
            fill.clearShadowLayer();
            fill.setColor(col);
            c.drawCircle(x, y, k * 0.42f, fill);
        }
    }

    /** The show / hide button: the same look, quieter; on: the controls are shown (a pad outline), off: hidden (struck through) */
    void toggle(Canvas c, float x, float y, float r, boolean on) {
        float t = on ? 1f : 0.7f;
        fill.setShader(null);
        fill.setShadowLayer(0, 0, 0, 0);
        fill.setColor(argb(0.38f * t, Colors.DARK));
        c.drawCircle(x, y, r, fill);
        edge.setColor(argb(0.22f * t, 0xFFFFFF));
        c.drawCircle(x, y, r, edge);
        bar.setColor(argb(0.75f * t, 0xFFFFFF));
        bar.setStrokeWidth(Math.max(1.5f, 1.4f * dp));
        rect.set(x - r * 0.55f, y - r * 0.28f, x + r * 0.55f, y + r * 0.32f);
        c.drawRoundRect(rect, r * 0.28f, r * 0.28f, bar);
        if (!on) c.drawLine(x - r * 0.6f, y + r * 0.6f, x + r * 0.6f, y - r * 0.6f, bar);
    }
}
