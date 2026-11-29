package dev.peanuts.mods;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/**
 * A BNTX texture file (the Switch's texture container), for {@link ModPort}: one of its textures takes another file's texture of the same width,
 * height and layout, format and all, in its own place. Nothing moves in the file, so its offsets and relocation table stay as they are; the new image
 * must fit in the space the old one had. Plain Java.
 */
public final class Bntx {
    private Bntx() {}

    // BRTI fields (the texture's description): dim, tile mode, mip count, format, width, height, depth, array length, block height, image size, alignment, channels
    private static final int DIM = 0x11, TILE = 0x12, MIPS = 0x16, FORMAT = 0x1C, WIDTH = 0x24, HEIGHT = 0x28, DEPTH = 0x2C, ARRAY = 0x30, BLOCK_HEIGHT = 0x34,
            SIZE = 0x50, ALIGN = 0x54, CHANNELS = 0x58, NAME = 0x60, MIP_OFFSETS = 0x70;

    /**
     * target's texture name takes source's texture sourceName: its format, block height, size, alignment, channels and image, in target's own image space.
     * false, and target unchanged, when either has no such texture or they differ in width, height, depth, layers, mips or tile mode, or the image does
     * not fit
     */
    public static boolean copyTexture(byte[] target, String name, byte[] source, String sourceName) {
        int t = find(target, name), s = find(source, sourceName);
        if (t < 0 || s < 0) return false;
        ByteBuffer tb = le(target), sb = le(source);
        if (target[t + DIM] != source[s + DIM] || tb.getShort(t + TILE) != sb.getShort(s + TILE) || tb.getShort(t + MIPS) != 1 || sb.getShort(s + MIPS) != 1) return false;
        for (int f : new int[] {WIDTH, HEIGHT, DEPTH, ARRAY}) if (tb.getInt(t + f) != sb.getInt(s + f)) return false;
        long tData = tb.getLong((int) tb.getLong(t + MIP_OFFSETS)), sData = sb.getLong((int) sb.getLong(s + MIP_OFFSETS));
        int size = sb.getInt(s + SIZE), align = sb.getInt(s + ALIGN);
        if (size <= 0 || size > tb.getInt(t + SIZE) || sData + size > source.length || align <= 0 || tData % align != 0) return false;
        System.arraycopy(source, (int) sData, target, (int) tData, size);
        for (int f : new int[] {FORMAT, BLOCK_HEIGHT, SIZE, ALIGN, CHANNELS}) tb.putInt(t + f, sb.getInt(s + f));
        return true;
    }

    /** The offset of the BRTI of the texture called name, -1 when the file has none (or is not a BNTX file) */
    static int find(byte[] b, String name) {
        if (b.length < 0x40 || b[0] != 'B' || b[1] != 'N' || b[2] != 'T' || b[3] != 'X') return -1;
        ByteBuffer x = le(b);
        int count = x.getInt(0x24);
        long infos = x.getLong(0x28);
        for (int i = 0; i < count; i++) {
            int p = (int) x.getLong((int) infos + i * 8);
            if (p < 0 || p + 0x80 > b.length || b[p] != 'B' || b[p + 1] != 'R' || b[p + 2] != 'T' || b[p + 3] != 'I') return -1;
            int at = (int) x.getLong(p + NAME), n = x.getShort(at) & 0xffff;
            if (new String(b, at + 2, n, StandardCharsets.UTF_8).equals(name)) return p;
        }
        return -1;
    }

    private static ByteBuffer le(byte[] b) { return ByteBuffer.wrap(b).order(ByteOrder.LITTLE_ENDIAN); }
}
