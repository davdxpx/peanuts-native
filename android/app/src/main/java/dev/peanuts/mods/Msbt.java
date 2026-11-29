package dev.peanuts.mods;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * An MSBT message file (a game's text by label, UTF-16), read and written back with only its texts changed: every other section stays byte for byte.
 * A text is kept as its raw UTF-16 code units, the game's control tags (0x0E ...) included, without the closing 0. Plain Java, for {@link ModPort}.
 */
public final class Msbt {
    private final ByteOrder order;
    private final byte[] head;
    private final List<String> magic = new ArrayList<>();
    private final List<byte[]> body = new ArrayList<>();
    private final Map<String, Integer> labels = new HashMap<>();
    private final List<byte[]> texts = new ArrayList<>();
    private int txt = -1;

    private Msbt(ByteOrder order, byte[] head) { this.order = order; this.head = head; }

    public static Msbt read(byte[] b) throws IOException {
        if (b.length < 0x20 || !new String(b, 0, 8, StandardCharsets.US_ASCII).equals("MsgStdBn")) throw new IOException("not an MSBT file");
        ByteOrder order = (b[8] & 0xff) == 0xFF ? ByteOrder.LITTLE_ENDIAN : ByteOrder.BIG_ENDIAN;
        if (b[0xC] != 1) throw new IOException("MSBT: not UTF-16 text");
        ByteBuffer x = ByteBuffer.wrap(b).order(order);
        Msbt m = new Msbt(order, java.util.Arrays.copyOf(b, 0x20));
        int n = x.getShort(0xE) & 0xffff, p = 0x20;
        for (int s = 0; s < n; s++) {
            String mg = new String(b, p, 4, StandardCharsets.US_ASCII);
            int size = x.getInt(p + 4);
            if (size < 0 || p + 16 + size > b.length) throw new IOException("MSBT: a section outside the file");
            byte[] bd = java.util.Arrays.copyOfRange(b, p + 16, p + 16 + size);
            m.magic.add(mg);
            m.body.add(bd);
            ByteBuffer y = ByteBuffer.wrap(bd).order(order);
            if (mg.equals("LBL1")) {
                int groups = y.getInt(0);
                for (int g = 0; g < groups; g++) {
                    int count = y.getInt(4 + g * 8), o = y.getInt(8 + g * 8);
                    for (int k = 0; k < count; k++) {
                        int len = bd[o] & 0xff;
                        m.labels.put(new String(bd, o + 1, len, StandardCharsets.UTF_8), y.getInt(o + 1 + len));
                        o += 5 + len;
                    }
                }
            } else if (mg.equals("TXT2")) {
                m.txt = s;
                int count = y.getInt(0);
                for (int i = 0; i < count; i++) {
                    int a = y.getInt(4 + i * 4), e = i + 1 < count ? y.getInt(8 + i * 4) : size;
                    if (e - a >= 2 && bd[e - 1] == 0 && bd[e - 2] == 0) e -= 2;   // without its closing 0
                    m.texts.add(java.util.Arrays.copyOfRange(bd, a, e));
                }
            }
            p = (p + 16 + size + 15) & ~15;
        }
        if (m.txt < 0) throw new IOException("MSBT: no TXT2 section");
        return m;
    }

    /** The text of a label as raw UTF-16 (tags included), null when the file has no such label */
    public byte[] get(String label) {
        Integer i = labels.get(label);
        return i == null || i >= texts.size() ? null : texts.get(i);
    }

    /** Sets a label's text (raw UTF-16 in this file's byte order, without the closing 0); false when the file has no such label */
    public boolean set(String label, byte[] raw) {
        Integer i = labels.get(label);
        if (i == null || i >= texts.size()) return false;
        texts.set(i, raw);
        return true;
    }

    /** Plain text as raw UTF-16 in this file's byte order */
    public byte[] encode(String s) { return s.getBytes(order == ByteOrder.LITTLE_ENDIAN ? StandardCharsets.UTF_16LE : StandardCharsets.UTF_16BE); }

    public byte[] write() {
        ByteArrayOutputStream t = new ByteArrayOutputStream();
        int n = texts.size(), off = 4 + 4 * n;
        ByteBuffer idx = ByteBuffer.allocate(off).order(order).putInt(n);
        for (byte[] s : texts) { idx.putInt(off); off += s.length + 2; }
        t.write(idx.array(), 0, idx.capacity());
        for (byte[] s : texts) { t.write(s, 0, s.length); t.write(0); t.write(0); }
        body.set(txt, t.toByteArray());
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        o.write(head, 0, head.length);
        for (int s = 0; s < body.size(); s++) {
            byte[] bd = body.get(s);
            ByteBuffer h = ByteBuffer.allocate(16).order(order);
            h.put(magic.get(s).getBytes(StandardCharsets.US_ASCII)).putInt(bd.length);
            o.write(h.array(), 0, 16);
            o.write(bd, 0, bd.length);
            while (o.size() % 16 != 0) o.write(0xAB);
        }
        byte[] out = o.toByteArray();
        ByteBuffer.wrap(out).order(order).putInt(0x12, out.length);
        return out;
    }
}
