// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx igawa6

package dev.peanuts.build;

import android.content.Context;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.zip.ZipFile;

/**
 * On-device storage and profile-index overlay for installed `.pnk` kits (`files/peanuts/pnk/<TITLE_ID>/`).
 * Pure Java (`File` + `InputStream`) in the core methods so JVM unit tests run without Android framework stubs.
 */
public final class PnkStore {
    private PnkStore() {}

    public static final long MAX_PNK_BYTES = 64L << 20;
    private static final String INSTALLED_META = ".installed.json";
    private static final int MIN_INDEX_COLUMNS = 57;
    private static final int CODE_COLUMN = 48;

    public static final class InstalledKit {
        public final String titleId;
        public final String id;
        public final String name;
        public final String version;
        public final String tier;
        public final int tierLevel;
        public final String signatureState;
        public final int engineBaseline;
        public final String compatStatus;
        public final String profileBinPath;
        public final long installedAtMs;

        public InstalledKit(
                String titleId,
                String id,
                String name,
                String version,
                String tier,
                int tierLevel,
                String signatureState,
                int engineBaseline,
                String compatStatus,
                String profileBinPath,
                long installedAtMs) {
            this.titleId = titleId;
            this.id = id;
            this.name = name;
            this.version = version;
            this.tier = tier;
            this.tierLevel = tierLevel;
            this.signatureState = signatureState;
            this.engineBaseline = engineBaseline;
            this.compatStatus = compatStatus;
            this.profileBinPath = profileBinPath;
            this.installedAtMs = installedAtMs;
        }
    }

    /** Returns `true` when `titleId` is 16 hexadecimal characters. */
    public static boolean isValidTitleId(String titleId) {
        if (titleId == null || titleId.length() != 16) return false;
        for (int i = 0; i < 16; i++) {
            char c = titleId.charAt(i);
            boolean hex = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
            if (!hex) return false;
        }
        return true;
    }

    /** Validates `titleId` and returns its uppercase 16-hex-digit canonical form. */
    public static String requireTitleId(String titleId) {
        if (!isValidTitleId(titleId)) {
            throw new IllegalArgumentException("Invalid title ID: " + titleId);
        }
        return titleId.toUpperCase(Locale.ROOT);
    }

    /** Rejects raw `.bin` / `.profile.bin` files so kit imports strictly accept `.pnk` archives. */
    public static boolean isRejectedRawProfileName(String displayName) {
        if (displayName == null) return false;
        return displayName.trim().toLowerCase(Locale.ROOT).endsWith(".bin");
    }

    /** Returns `true` when the display name ends with `.pnk`. */
    public static boolean isPnkFileName(String displayName) {
        if (displayName == null) return false;
        return displayName.trim().toLowerCase(Locale.ROOT).endsWith(".pnk");
    }

    /**
     * Copies `in` to `destFile` bounded by `maxBytes`, staging through a temporary sibling file
     * and cleaning up any partial or oversized artifact on failure.
     */
    public static File stageStream(InputStream in, File destFile, long maxBytes) throws IOException {
        Objects.requireNonNull(in, "in");
        Objects.requireNonNull(destFile, "destFile");
        if (maxBytes <= 0) {
            throw new IllegalArgumentException("maxBytes must be positive: " + maxBytes);
        }
        File parent = destFile.getParentFile();
        if (parent != null) {
            Files.createDirectories(parent.toPath());
        }
        File tmp = File.createTempFile("pnk-stage-", ".tmp", parent);
        boolean moved = false;
        try {
            long total = 0;
            byte[] buf = new byte[1 << 16];
            try (OutputStream out = new FileOutputStream(tmp)) {
                int n;
                while ((n = in.read(buf)) > 0) {
                    total += n;
                    if (total > maxBytes) {
                        throw new IOException("Kit file exceeds " + (maxBytes >> 20) + " MB limit.");
                    }
                    out.write(buf, 0, n);
                }
            }
            if (total == 0) {
                throw new IOException("Kit file is empty.");
            }
            moveReplacing(tmp, destFile);
            moved = true;
            return destFile;
        } catch (IOException | RuntimeException e) {
            deleteQuietly(destFile);
            throw e;
        } finally {
            if (!moved) {
                deleteQuietly(tmp);
            }
        }
    }

    /** Returns `<pnkRoot>/<TITLE_ID>` after validating `titleId` and confining the canonical path to `pnkRoot`. */
    public static File kitDir(File pnkRoot, String titleId) {
        Objects.requireNonNull(pnkRoot, "pnkRoot");
        String id = requireTitleId(titleId);
        File dir = new File(pnkRoot, id);
        try {
            String rootCanon = pnkRoot.getCanonicalPath();
            String dirCanon = dir.getCanonicalPath();
            String prefix = rootCanon.endsWith(File.separator) ? rootCanon : rootCanon + File.separator;
            if (!dirCanon.startsWith(prefix)) {
                throw new IllegalArgumentException("Kit directory escapes pnkRoot: " + dirCanon);
            }
        } catch (IOException e) {
            throw new IllegalArgumentException("Cannot resolve kit directory for " + id, e);
        }
        return dir;
    }

    /** Atomically records `.installed.json` metadata inside `<pnkRoot>/<TITLE_ID>/`. */
    public static InstalledKit recordInstall(
            File pnkRoot,
            PnkImporter.ProbeResult probe,
            PnkImporter.InstallResult result) throws IOException {
        Objects.requireNonNull(pnkRoot, "pnkRoot");
        Objects.requireNonNull(probe, "probe");
        Objects.requireNonNull(result, "result");
        String id = requireTitleId(result.titleId != null ? result.titleId : probe.titleId);
        File dir = kitDir(pnkRoot, id);
        Files.createDirectories(dir.toPath());
        long now = System.currentTimeMillis();

        JSONObject obj = new JSONObject();
        try {
            obj.put("title_id", id);
            obj.put("id", result.id != null ? result.id : probe.id);
            obj.put("name", probe.name != null ? probe.name : id);
            obj.put("version", result.version != null ? result.version : probe.version);
            obj.put("tier", result.tier.wireName);
            obj.put("tier_level", result.tier.level);
            obj.put("signature_state", probe.signatureState);
            obj.put("engine_baseline", result.engineBaseline);
            obj.put("compat_status", probe.compatStatus != null ? probe.compatStatus : JSONObject.NULL);
            obj.put("profile_bin_path", result.profileBinPath != null ? result.profileBinPath : JSONObject.NULL);
            obj.put("installed_at_ms", now);
        } catch (JSONException e) {
            throw new IOException("Failed to serialize kit metadata", e);
        }

        File metaFile = new File(dir, INSTALLED_META);
        File tmp = File.createTempFile(".installed-", ".tmp", dir);
        boolean moved = false;
        try {
            Files.write(tmp.toPath(), obj.toString().getBytes(StandardCharsets.UTF_8));
            moveReplacing(tmp, metaFile);
            moved = true;
        } finally {
            if (!moved) {
                deleteQuietly(tmp);
            }
        }

        return new InstalledKit(
                id,
                result.id != null ? result.id : probe.id,
                probe.name != null ? probe.name : id,
                result.version != null ? result.version : probe.version,
                result.tier.wireName,
                result.tier.level,
                probe.signatureState,
                result.engineBaseline,
                probe.compatStatus,
                result.profileBinPath,
                now);
    }

    /** Reads `.installed.json` for `titleId`, returning `null` if absent, invalid, or corrupt. */
    public static InstalledKit installedMeta(File pnkRoot, String titleId) {
        if (pnkRoot == null || !isValidTitleId(titleId)) return null;
        String id = requireTitleId(titleId);
        File dir;
        try {
            dir = kitDir(pnkRoot, id);
        } catch (IllegalArgumentException e) {
            return null;
        }
        File metaFile = new File(dir, INSTALLED_META);
        if (!metaFile.isFile()) return null;
        try {
            String raw = new String(Files.readAllBytes(metaFile.toPath()), StandardCharsets.UTF_8);
            JSONObject obj = new JSONObject(raw);
            String recordedId = optNullable(obj, "title_id");
            if (recordedId == null || !id.equalsIgnoreCase(recordedId)) return null;
            String kitId = optNullable(obj, "id");
            String name = optNullable(obj, "name");
            String version = optNullable(obj, "version");
            String tier = optNullable(obj, "tier");
            if (kitId == null || version == null || tier == null) return null;
            return new InstalledKit(
                    id,
                    kitId,
                    name != null ? name : id,
                    version,
                    tier,
                    obj.optInt("tier_level", 2),
                    obj.optString("signature_state", "unsigned"),
                    obj.optInt("engine_baseline", 0),
                    optNullable(obj, "compat_status"),
                    optNullable(obj, "profile_bin_path"),
                    obj.optLong("installed_at_ms", 0L));
        } catch (Exception e) {
            return null;
        }
    }

    /** Lists all valid installed `.pnk` kits under `pnkRoot`, sorted by uppercase title ID. */
    public static List<InstalledKit> listInstalled(File pnkRoot) {
        if (pnkRoot == null || !pnkRoot.isDirectory()) return Collections.emptyList();
        File[] children = pnkRoot.listFiles(File::isDirectory);
        if (children == null || children.length == 0) return Collections.emptyList();
        List<InstalledKit> out = new ArrayList<>();
        for (File child : children) {
            if (!isValidTitleId(child.getName())) continue;
            InstalledKit kit = installedMeta(pnkRoot, child.getName());
            if (kit != null) out.add(kit);
        }
        out.sort(Comparator.comparing(k -> k.titleId));
        return Collections.unmodifiableList(out);
    }

    /**
     * Resolves the installed compiled `profile.bin` inside `<pnkRoot>/<TITLE_ID>/` when `installedMeta` is valid
     * and the file exists and is readable inside that directory.
     */
    public static File profileBinOf(File pnkRoot, String titleId) {
        if (pnkRoot == null || !isValidTitleId(titleId)) return null;
        InstalledKit meta = installedMeta(pnkRoot, titleId);
        if (meta == null) return null;
        File dir = kitDir(pnkRoot, meta.titleId);
        if (meta.profileBinPath != null && !meta.profileBinPath.isEmpty()) {
            File f = new File(meta.profileBinPath);
            if (!f.isAbsolute()) {
                f = new File(dir, meta.profileBinPath);
            }
            if (isReadableInside(dir, f)) return f;
        }
        File nested = new File(dir, "profile/profile.bin");
        if (isReadableInside(dir, nested)) return nested;
        File flat = new File(dir, "profile.bin");
        if (isReadableInside(dir, flat)) return flat;
        return null;
    }

    /** Removes `<pnkRoot>/<TITLE_ID>` and all contents. */
    public static boolean remove(File pnkRoot, String titleId) {
        if (pnkRoot == null || !isValidTitleId(titleId)) return false;
        File dir = kitDir(pnkRoot, titleId);
        if (!dir.exists()) return false;
        deleteQuietly(dir);
        return !dir.exists();
    }

    /**
     * Whether `file` is a compiled profile rather than a kit: the host's profile.bin (DM_PROFILE_MAGIC 0x504e5052 "PNPR", stored little-endian: "RPNP",
     * engine/peanuts/profile/profile_rt.h) or a kit's compiled one (pnk-profile's "PNKPROF\x01"). Such a file is refused at import: only a .pnk is taken
     */
    public static boolean isRawProfileMagic(File file) {
        if (file == null || !file.isFile() || file.length() < 4) return false;
        byte[] head = new byte[8];
        int off = 0;
        try (InputStream in = new FileInputStream(file)) {
            for (int r; off < head.length && (r = in.read(head, off, head.length - off)) > 0; ) off += r;
        } catch (IOException | RuntimeException e) {
            return false;
        }
        String s = new String(head, 0, off, StandardCharsets.ISO_8859_1);
        return s.startsWith("RPNP") || s.equals("PNKPROF\u0001");
    }

    /**
     * Returns `true` when `file` starts with ZIP local-header magic (`PK\\x03\\x04`) and contains
     * a `kit.toml` entry in its archive directory stream. Inspects entry headers only.
     */
    public static boolean isPnkArchive(File file) {
        if (file == null || !file.isFile() || file.length() < 4) return false;
        byte[] head = new byte[4];
        try (InputStream in = new FileInputStream(file)) {
            int off = 0;
            while (off < 4) {
                int r = in.read(head, off, 4 - off);
                if (r < 0) return false;
                off += r;
            }
        } catch (IOException | RuntimeException e) {
            return false;
        }
        if (head[0] != 0x50 || head[1] != 0x4B || head[2] != 0x03 || head[3] != 0x04) {
            return false;
        }
        try (ZipFile zip = new ZipFile(file)) {
            return zip.getEntry("kit.toml") != null;
        } catch (IOException | RuntimeException e) {
            return false;
        }
    }

    /**
     * Extracts `Profile.parse()` column 4 (`builds`) from `<kitDir>/profile/game.tsv` or `<kitDir>/game.tsv`,
     * matching `app/build.gradle`'s `<ver> [@<disp>] <mod>=<id>...` semicolon-separated format.
     */
    public static String buildsColumnOf(File kitDir) {
        if (kitDir == null || !kitDir.isDirectory()) return "";
        File gameTsv = firstReadableInside(kitDir, new File(kitDir, "profile/game.tsv"), new File(kitDir, "game.tsv"));
        if (gameTsv == null) return "";
        try {
            String text = new String(Files.readAllBytes(gameTsv.toPath()), StandardCharsets.UTF_8);
            List<String> rows = new ArrayList<>();
            Pattern digits = Pattern.compile("\\d+");
            for (String rawLine : text.split("\n", -1)) {
                String line = rawLine.endsWith("\r") ? rawLine.substring(0, rawLine.length() - 1) : rawLine;
                String trimmed = line.trim();
                if (trimmed.isEmpty() || trimmed.startsWith("#")) continue;
                String[] cols = line.split("\t", -1);
                if (cols.length < 4 || !"build".equals(cols[0].trim())) continue;
                Matcher vm = digits.matcher(cols[1].trim());
                if (!vm.find()) continue;
                String verDigits = vm.group();
                StringBuilder entry = new StringBuilder(verDigits);
                String disp = cols[2].trim();
                if (disp.matches("\\d+(\\.\\d+)+")) {
                    entry.append(" @").append(sanitizeBuildToken(disp));
                }
                int mods = 0;
                for (int i = 3; i < cols.length; i++) {
                    String tok = sanitizeBuildToken(cols[i]);
                    if (!tok.isEmpty()) {
                        entry.append(' ').append(tok);
                        mods++;
                    }
                }
                if (mods > 0) {
                    rows.add(entry.toString());
                }
            }
            return String.join(";", rows);
        } catch (IOException | RuntimeException e) {
            return "";
        }
    }

    /**
     * Materializes an installed `.pnk` kit into `<repo>/games/<TITLE_ID>/` for the on-device packer.
     * Enforces zero executable code (`.py`) inside `<pnkRoot>/<TITLE_ID>`, preserves any APK-shipped `.py`
     * files already in `<repo>/games/<TITLE_ID>/`, copies allowed `.tsv`/`.bin`/`.toml` data files, and
     * replaces `<repo>/games/<TITLE_ID>/` cleanly through a confined staging directory.
     */
    public static void placeForPack(File pnkRoot, File repo, String titleId) throws IOException {
        placeForPack(pnkRoot, repo, titleId, null);
    }

    /**
     * Materializes an installed `.pnk` kit into `<repo>/games/<TITLE_ID>/` for the requested `buildSelector`
     * (display version, numeric dump version mapped via `game.tsv`, or `main` build ID / >=16-hex prefix).
     * Resolves `.pnk` v1 `shaders/` layouts from `kit.toml` (`base`, `base+<dir>`, `standalone:<dir>`).
     */
    public static void placeForPack(File pnkRoot, File repo, String titleId, String buildSelector) throws IOException {
        Objects.requireNonNull(pnkRoot, "pnkRoot");
        Objects.requireNonNull(repo, "repo");
        String id = requireTitleId(titleId);
        InstalledKit meta = installedMeta(pnkRoot, id);
        if (meta == null) {
            throw new IOException("No installed .pnk kit metadata found for " + id);
        }
        File kit = kitDir(pnkRoot, id);
        if (!kit.isDirectory()) {
            throw new IOException("Installed .pnk kit directory is missing for " + id);
        }
        rejectPythonFiles(kit, kit);

        File gamesRoot = new File(repo, "games");
        Files.createDirectories(gamesRoot.toPath());
        File dest = confinedChild(gamesRoot, id);
        File tmp = confinedChild(gamesRoot, id + ".pnk.tmp");
        File backup = confinedChild(gamesRoot, id + ".pnk.bak");
        deleteQuietly(tmp);
        deleteQuietly(backup);

        File srcGameTsv = firstReadableInside(kit, new File(kit, "profile/game.tsv"), new File(kit, "game.tsv"));
        Map<String, BuildEntry> kitBuilds = parseKitBuilds(kit);
        GameTsvMeta gameMeta = srcGameTsv != null ? parseGameTsvMeta(srcGameTsv) : null;
        List<File> shaderDirs = resolveShaderDirs(kit, kitBuilds, gameMeta, buildSelector);

        Files.createDirectories(tmp.toPath());

        boolean moved = false;
        try {
            if (dest.isDirectory()) {
                copyExistingBaseDir(dest, tmp);
            }

            File outGameTsv = confinedChild(tmp, "game.tsv");
            if (srcGameTsv != null) {
                copyGameTsvEnsuringModules(srcGameTsv, outGameTsv);
            } else if (!outGameTsv.isFile()) {
                writeSynthesizedGameTsv(outGameTsv, meta);
            }

            copyAllowedPackDir(kit, new File(kit, "tables"), tmp);
            for (File shaderDir : shaderDirs) {
                copyAllowedPackDir(kit, shaderDir, tmp);
            }
            copyAllowedPackDir(kit, new File(kit, "seeds"), tmp);
            copyAllowedPackDir(kit, new File(kit, "profile"), tmp);

            if (dest.exists()) {
                moveReplacing(dest, backup);
            }
            try {
                moveReplacing(tmp, dest);
                moved = true;
            } catch (IOException e) {
                if (backup.exists() && !dest.exists()) {
                    try {
                        moveReplacing(backup, dest);
                    } catch (IOException ignored) {
                    }
                }
                throw e;
            }
            deleteQuietly(backup);
        } finally {
            if (!moved) {
                deleteQuietly(tmp);
            }
        }
    }

    /** Deletes a file or directory tree quietly without throwing. */
    public static void deleteQuietly(File file) {
        if (file == null || !file.exists()) return;
        File[] children = file.listFiles();
        if (children != null) {
            for (File child : children) {
                deleteQuietly(child);
            }
        }
        file.delete();
    }

    /**
     * Appends synthetic `Profile.parse()` rows for installed `.pnk` kits not already present in `apkTable`,
     * matching the exact column width of `apkTable` (or at least 57 columns) with empty `CODE_COLUMN` (48).
     */
    public static String overlayIndex(File pnkRoot, String apkTable) {
        if (pnkRoot == null) return apkTable;
        List<InstalledKit> installed = listInstalled(pnkRoot);
        if (installed.isEmpty()) return apkTable;

        String base = apkTable == null ? "" : apkTable;
        Set<String> existing = new HashSet<>();
        int width = MIN_INDEX_COLUMNS;
        if (!base.isEmpty()) {
            for (String line : base.split("\n", -1)) {
                if (line.isEmpty()) continue;
                String[] cols = line.split("\t", -1);
                if (cols.length >= 5 && isValidTitleId(cols[0])) {
                    existing.add(cols[0].toUpperCase(Locale.ROOT));
                    width = Math.max(width, cols.length);
                }
            }
        }

        StringBuilder out = new StringBuilder(base);
        for (InstalledKit kit : installed) {
            if (!existing.add(kit.titleId)) continue;
            String[] row = new String[width];
            Arrays.fill(row, "");
            row[0] = kit.titleId;
            row[1] = sanitizeField(kit.name, kit.titleId);
            row[2] = "0";
            row[4] = buildsColumnOf(kitDir(pnkRoot, kit.titleId));
            row[6] = "playable".equalsIgnoreCase(kit.compatStatus) ? "playable" : "bring-up";
            if (CODE_COLUMN < width) {
                row[CODE_COLUMN] = "";
            }
            if (out.length() > 0 && out.charAt(out.length() - 1) != '\n') {
                out.append('\n');
            }
            out.append(String.join("\t", row));
        }
        return out.toString();
    }

    /** The kit id of the fixes kit: fixes across games and drivers, one compat.tsv, official only (peanuts-docs/development/pnk-kits.md "Fix table") */
    public static final String FIXES_ID = "fixes";

    /** The fix tables the game process loads (DM_COMPAT_KITS, rt-gpu-hal pn_compat_load_kits), and the lines its log gets about the ones it does not */
    public static final class Compat {
        /** "<kit id>@<version>=<the kit's compat folder>", the game's kit first, then the fixes kit */
        public final List<String> load = new ArrayList<>();
        /** [nxlaunch] lines: a kit's table that is not loaded, and why */
        public final List<String> notes = new ArrayList<>();

        /** DM_COMPAT_KITS's value, "" for none */
        public String env() { return String.join(";", load); }
    }

    /**
     * The compat/compat.tsv of the game's installed kit and of the fixes kit. Only a signed kit's table is loaded, as a build kit's patch tables are
     * (BUILD-KITS.md "Trust"): the game's kit with a verified signature (tier 0 or 1), the fixes kit official (tier 0); any other is left out with a line.
     */
    public static Compat compat(File pnkRoot, String titleId) {
        Compat out = new Compat();
        InstalledKit game = isValidTitleId(titleId) ? installedMeta(pnkRoot, titleId) : null;
        if (game != null) addCompat(out, pnkRoot, game, 1);
        for (InstalledKit k : listInstalled(pnkRoot)) {
            if (!isFixesKit(k) || (game != null && k.titleId.equals(game.titleId))) continue;
            addCompat(out, pnkRoot, k, 0);
            break;
        }
        return out;
    }

    public static boolean isFixesKit(InstalledKit k) {
        return k != null && (FIXES_ID.equals(k.id) || k.id.endsWith("/" + FIXES_ID));
    }

    private static void addCompat(Compat out, File pnkRoot, InstalledKit k, int maxTier) {
        File dir = new File(kitDir(pnkRoot, k.titleId), "compat");
        if (!isReadableInside(dir, new File(dir, "compat.tsv"))) return;
        String from = k.id + "@" + k.version;
        if (!from.matches("[^=;\\s]+") || dir.getAbsolutePath().contains(";")) {
            out.notes.add("[nxlaunch] compat " + from.replaceAll("\\s", "_") + ": its kit id or folder cannot be named in DM_COMPAT_KITS; its fix table is not loaded");
            return;
        }
        if (!"verified".equals(k.signatureState) || k.tierLevel > maxTier) {
            out.notes.add("[nxlaunch] compat " + from + ": not loaded, only a signed kit's fix table is (this kit: " + k.tier + ", signature " + k.signatureState
                    + (maxTier == 0 ? "; the fixes kit must be official" : "") + ")");
            return;
        }
        out.load.add(from + "=" + dir.getAbsolutePath());
    }

    // ---- Context helper overloads ----

    public static File dir(Context c) {
        return new File(c.getFilesDir(), "peanuts/pnk");
    }

    public static File stagingDir(Context c) {
        return new File(c.getCacheDir(), "pnk-stage");
    }

    public static File kitDir(Context c, String titleId) {
        return kitDir(dir(c), titleId);
    }

    public static InstalledKit recordInstall(
            Context c,
            PnkImporter.ProbeResult probe,
            PnkImporter.InstallResult result) throws IOException {
        return recordInstall(dir(c), probe, result);
    }

    public static InstalledKit installedMeta(Context c, String titleId) {
        return installedMeta(dir(c), titleId);
    }

    public static List<InstalledKit> listInstalled(Context c) {
        return listInstalled(dir(c));
    }

    public static File profileBinOf(Context c, String titleId) {
        return profileBinOf(dir(c), titleId);
    }

    public static boolean remove(Context c, String titleId) {
        return remove(dir(c), titleId);
    }

    public static Compat compat(Context c, String titleId) {
        return compat(dir(c), titleId);
    }

    public static void placeForPack(Context c, File repo, String titleId) throws IOException {
        placeForPack(dir(c), repo, titleId, null);
    }

    public static void placeForPack(Context c, File repo, String titleId, String buildSelector) throws IOException {
        placeForPack(dir(c), repo, titleId, buildSelector);
    }

    // ---- Internal helpers ----

    private static final String DEFAULT_PACK_MODULES =
            "main rtld sdk subsdk0 subsdk1 subsdk2 subsdk3 subsdk4 subsdk5 subsdk6 subsdk7 subsdk8 subsdk9";

    private static File confinedChild(File root, String name) throws IOException {
        File child = new File(root, name);
        String rootCanon = root.getCanonicalPath();
        String childCanon = child.getCanonicalPath();
        String prefix = rootCanon.endsWith(File.separator) ? rootCanon : rootCanon + File.separator;
        if (!childCanon.startsWith(prefix)) {
            throw new IOException("Path escapes target directory: " + name);
        }
        return child;
    }

    private static File firstReadableInside(File dir, File... candidates) {
        for (File candidate : candidates) {
            if (isReadableInside(dir, candidate)) return candidate;
        }
        return null;
    }

    private static void rejectPythonFiles(File root, File node) throws IOException {
        File[] children = node.listFiles();
        if (children == null) return;
        String rootCanon = root.getCanonicalPath();
        String prefix = rootCanon.endsWith(File.separator) ? rootCanon : rootCanon + File.separator;
        for (File child : children) {
            String childCanon = child.getCanonicalPath();
            if (!childCanon.startsWith(prefix)) {
                throw new IOException("Kit path escapes kit directory: " + child.getName());
            }
            if (child.isDirectory()) {
                rejectPythonFiles(root, child);
            } else if (child.getName().toLowerCase(Locale.ROOT).endsWith(".py")) {
                throw new IOException("Installed kit holds unsupported script file: " + child.getName());
            }
        }
    }

    private static void copyExistingBaseDir(File destDir, File tmpDir) throws IOException {
        File[] children = destDir.listFiles();
        if (children == null) return;
        for (File child : children) {
            if (!isReadableInside(destDir, child) && !child.isDirectory()) continue;
            File target = confinedChild(tmpDir, child.getName());
            if (child.isDirectory()) {
                Files.createDirectories(target.toPath());
                copyExistingBaseDir(child, target);
            } else if (child.isFile()) {
                Files.copy(child.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
        }
    }

    private static void copyAllowedPackDir(File kitRoot, File srcDir, File tmpDest) throws IOException {
        if (!srcDir.isDirectory()) return;
        String kitCanon = kitRoot.getCanonicalPath();
        String kitPrefix = kitCanon.endsWith(File.separator) ? kitCanon : kitCanon + File.separator;
        if (!srcDir.getCanonicalPath().startsWith(kitPrefix)) {
            throw new IOException("Kit subdirectory escapes kit directory: " + srcDir.getName());
        }
        File[] children = srcDir.listFiles();
        if (children == null) return;
        Arrays.sort(children, Comparator.comparing(File::getName));
        for (File child : children) {
            if (child.isDirectory()) {
                copyAllowedPackDir(kitRoot, child, tmpDest);
                continue;
            }
            String name = child.getName();
            if (INSTALLED_META.equals(name) || "game.tsv".equalsIgnoreCase(name)) continue;
            String lower = name.toLowerCase(Locale.ROOT);
            if (!(lower.endsWith(".tsv") || lower.endsWith(".bin") || lower.endsWith(".toml"))) continue;
            if (!isReadableInside(kitRoot, child)) continue;
            Files.copy(child.toPath(), confinedChild(tmpDest, name).toPath(), StandardCopyOption.REPLACE_EXISTING);
        }
    }

    private static void copyGameTsvEnsuringModules(File srcGameTsv, File destGameTsv) throws IOException {
        String text = new String(Files.readAllBytes(srcGameTsv.toPath()), StandardCharsets.UTF_8);
        boolean hasModules = false;
        StringBuilder out = new StringBuilder();
        for (String rawLine : text.split("\n", -1)) {
            String line = rawLine.endsWith("\r") ? rawLine.substring(0, rawLine.length() - 1) : rawLine;
            String trimmed = line.trim();
            if (!trimmed.isEmpty() && !trimmed.startsWith("#")) {
                String[] cols = line.split("\t", -1);
                if (cols.length >= 2 && "modules".equals(cols[0].trim()) && !cols[1].trim().isEmpty()) {
                    hasModules = true;
                }
            }
            if (out.length() > 0) out.append('\n');
            out.append(line);
        }
        if (!hasModules) {
            if (out.length() > 0 && out.charAt(out.length() - 1) != '\n') out.append('\n');
            out.append("modules\t").append(DEFAULT_PACK_MODULES).append('\n');
        } else if (out.length() == 0 || out.charAt(out.length() - 1) != '\n') {
            out.append('\n');
        }
        Files.write(destGameTsv.toPath(), out.toString().getBytes(StandardCharsets.UTF_8));
    }

    private static void writeSynthesizedGameTsv(File destGameTsv, InstalledKit meta) throws IOException {
        String status = "playable".equalsIgnoreCase(meta.compatStatus) ? "playable" : "bring-up";
        String name = sanitizeField(meta.name, meta.titleId);
        String content = "title_id\t0x" + meta.titleId + "\n"
                + "name\t" + name + "\n"
                + "status\t" + status + "\n"
                + "modules\t" + DEFAULT_PACK_MODULES + "\n";
        Files.write(destGameTsv.toPath(), content.getBytes(StandardCharsets.UTF_8));
    }

    private static String sanitizeBuildToken(String raw) {
        if (raw == null) return "";
        return raw.replace('\t', ' ').replace('\r', ' ').replace('\n', ' ').replace(';', ' ').trim();
    }

    private static void moveReplacing(File src, File dest) throws IOException {
        try {
            Files.move(src.toPath(), dest.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        } catch (AtomicMoveNotSupportedException e) {
            Files.move(src.toPath(), dest.toPath(), StandardCopyOption.REPLACE_EXISTING);
        }
    }

    private static boolean isReadableInside(File dir, File target) {
        try {
            String dirCanon = dir.getCanonicalPath();
            String fileCanon = target.getCanonicalPath();
            String prefix = dirCanon.endsWith(File.separator) ? dirCanon : dirCanon + File.separator;
            return fileCanon.startsWith(prefix) && target.isFile() && target.canRead() && target.length() > 0;
        } catch (IOException e) {
            return false;
        }
    }

    private static String sanitizeField(String raw, String fallback) {
        if (raw == null) return fallback;
        String cleaned = raw.replace('\t', ' ').replace('\r', ' ').replace('\n', ' ').trim();
        return cleaned.isEmpty() ? fallback : cleaned;
    }

    private static final char DQUOTE = 0x22;

    private static final class BuildEntry {
        String mainBuildId;
        String shaders;
    }

    private static final class GameTsvBuild {
        final String numericVer;
        final String displayVer;
        final String mainBuildId;

        GameTsvBuild(String numericVer, String displayVer, String mainBuildId) {
            this.numericVer = numericVer;
            this.displayVer = displayVer;
            this.mainBuildId = mainBuildId;
        }
    }

    private static final class GameTsvMeta {
        final List<GameTsvBuild> builds = new ArrayList<>();
        String packageVer;
    }

    private static final class TomlToken {
        final String value;
        final int next;

        TomlToken(String value, int next) {
            this.value = value;
            this.next = next;
        }
    }

    private static Map<String, BuildEntry> parseKitBuilds(File kitRoot) throws IOException {
        Map<String, BuildEntry> builds = new LinkedHashMap<>();
        File kitToml = firstReadableInside(kitRoot, new File(kitRoot, "kit.toml"));
        if (kitToml == null) return builds;

        String text = new String(Files.readAllBytes(kitToml.toPath()), StandardCharsets.UTF_8);
        if (!text.isEmpty() && text.charAt(0) == '\uFEFF') {
            text = text.substring(1);
        }
        BuildEntry current = null;
        for (String rawLine : text.split("\n", -1)) {
            String line = rawLine.endsWith("\r") ? rawLine.substring(0, rawLine.length() - 1) : rawLine;
            String stripped = stripTomlComment(line).trim();
            if (stripped.isEmpty()) continue;

            if (stripped.startsWith("[")) {
                current = null;
                if (stripped.startsWith("[[") || !stripped.endsWith("]")) continue;
                String header = stripped.substring(1, stripped.length() - 1).trim();
                List<String> segs = parseTomlDottedKey(header);
                if (segs != null && segs.size() == 2 && "builds".equals(segs.get(0)) && !segs.get(1).isEmpty()) {
                    String ver = segs.get(1);
                    current = builds.computeIfAbsent(ver, k -> new BuildEntry());
                }
                continue;
            }
            if (current == null) continue;

            TomlToken keyTok = parseTomlKeyToken(stripped, 0);
            if (keyTok == null) continue;
            int pos = skipTomlWs(stripped, keyTok.next);
            if (pos >= stripped.length() || stripped.charAt(pos) != '=') continue;
            pos = skipTomlWs(stripped, pos + 1);
            String rawVal = stripped.substring(pos).trim();

            if ("main".equals(keyTok.value)) {
                String val = parseTomlStringValue(rawVal);
                if (val != null) {
                    current.mainBuildId = val.trim();
                }
            } else if ("shaders".equals(keyTok.value)) {
                String val = parseTomlStringValue(rawVal);
                if (val != null) {
                    current.shaders = val;
                }
            }
        }
        return builds;
    }

    private static String stripTomlComment(String line) {
        boolean inDouble = false;
        boolean inSingle = false;
        for (int i = 0; i < line.length(); i++) {
            char c = line.charAt(i);
            if (inDouble) {
                if (c == '\\' && i + 1 < line.length()) {
                    i++;
                } else if (c == DQUOTE) {
                    inDouble = false;
                }
            } else if (inSingle) {
                if (c == '\'') {
                    inSingle = false;
                }
            } else {
                if (c == DQUOTE) {
                    inDouble = true;
                } else if (c == '\'') {
                    inSingle = true;
                } else if (c == '#') {
                    return line.substring(0, i);
                }
            }
        }
        return line;
    }

    private static int skipTomlWs(String s, int pos) {
        while (pos < s.length()) {
            char c = s.charAt(pos);
            if (c != ' ' && c != '\t') break;
            pos++;
        }
        return pos;
    }

    private static List<String> parseTomlDottedKey(String header) {
        List<String> segs = new ArrayList<>();
        int pos = 0;
        while (true) {
            pos = skipTomlWs(header, pos);
            TomlToken tok = parseTomlKeyToken(header, pos);
            if (tok == null) return null;
            segs.add(tok.value);
            pos = skipTomlWs(header, tok.next);
            if (pos == header.length()) return segs;
            if (header.charAt(pos) != '.') return null;
            pos++;
        }
    }

    private static TomlToken parseTomlKeyToken(String s, int start) {
        if (start >= s.length()) return null;
        char c = s.charAt(start);
        if (c == DQUOTE) {
            if (s.startsWith("\"\"\"", start)) return null;
            return parseTomlBasicString(s, start);
        }
        if (c == '\'') {
            if (s.startsWith("'''", start)) return null;
            return parseTomlLiteralString(s, start);
        }
        int pos = start;
        while (pos < s.length() && isTomlBareKeyChar(s.charAt(pos))) {
            pos++;
        }
        if (pos == start) return null;
        return new TomlToken(s.substring(start, pos), pos);
    }

    private static boolean isTomlBareKeyChar(char c) {
        return (c >= 'A' && c <= 'Z')
                || (c >= 'a' && c <= 'z')
                || (c >= '0' && c <= '9')
                || c == '_'
                || c == '-';
    }

    private static String parseTomlStringValue(String raw) {
        if (raw.isEmpty()) return null;
        TomlToken tok;
        if (raw.startsWith("\"")) {
            if (raw.startsWith("\"\"\"")) return null;
            tok = parseTomlBasicString(raw, 0);
        } else if (raw.startsWith("'")) {
            if (raw.startsWith("'''")) return null;
            tok = parseTomlLiteralString(raw, 0);
        } else {
            return null;
        }
        if (tok == null) return null;
        return skipTomlWs(raw, tok.next) == raw.length() ? tok.value : null;
    }

    private static TomlToken parseTomlBasicString(String s, int start) {
        StringBuilder sb = new StringBuilder();
        int i = start + 1;
        while (i < s.length()) {
            char c = s.charAt(i++);
            if (c == DQUOTE) {
                return new TomlToken(sb.toString(), i);
            }
            if (c == '\\') {
                if (i >= s.length()) return null;
                char e = s.charAt(i++);
                switch (e) {
                    case DQUOTE: sb.append(DQUOTE); break;
                    case '\\': sb.append('\\'); break;
                    case 'b': sb.append('\b'); break;
                    case 'f': sb.append('\f'); break;
                    case 'n': sb.append('\n'); break;
                    case 'r': sb.append('\r'); break;
                    case 't': sb.append('\t'); break;
                    case 'u':
                        if (i + 4 > s.length()) return null;
                        Integer cp4 = parseHexCodePoint(s.substring(i, i + 4));
                        if (cp4 == null) return null;
                        sb.appendCodePoint(cp4);
                        i += 4;
                        break;
                    case 'U':
                        if (i + 8 > s.length()) return null;
                        Integer cp8 = parseHexCodePoint(s.substring(i, i + 8));
                        if (cp8 == null) return null;
                        sb.appendCodePoint(cp8);
                        i += 8;
                        break;
                    default:
                        return null;
                }
            } else {
                sb.append(c);
            }
        }
        return null;
    }

    private static Integer parseHexCodePoint(String hex) {
        if (!isHexString(hex)) return null;
        try {
            int cp = Integer.parseInt(hex, 16);
            return Character.isValidCodePoint(cp) ? cp : null;
        } catch (NumberFormatException e) {
            return null;
        }
    }

    private static TomlToken parseTomlLiteralString(String s, int start) {
        int end = s.indexOf('\'', start + 1);
        if (end < 0) return null;
        return new TomlToken(s.substring(start + 1, end), end + 1);
    }

    private static GameTsvMeta parseGameTsvMeta(File gameTsv) throws IOException {
        GameTsvMeta meta = new GameTsvMeta();
        String text = new String(Files.readAllBytes(gameTsv.toPath()), StandardCharsets.UTF_8);
        for (String rawLine : text.split("\n", -1)) {
            String line = rawLine.endsWith("\r") ? rawLine.substring(0, rawLine.length() - 1) : rawLine;
            String trimmed = line.trim();
            if (trimmed.isEmpty() || trimmed.startsWith("#")) continue;
            String[] cols = line.split("\t", -1);
            String tag = cols[0].trim();
            if ("package".equals(tag) && cols.length >= 2) {
                String pkg = cols[1].trim();
                if (!pkg.isEmpty()) {
                    meta.packageVer = pkg;
                }
            } else if ("build".equals(tag) && cols.length >= 3) {
                String numVer = normalizeNumericVersion(cols[1].trim());
                if (numVer == null) continue;
                String disp = cols[2].trim();
                if (disp.isEmpty() || "-".equals(disp)) {
                    disp = null;
                }
                String mainId = null;
                for (int i = 3; i < cols.length; i++) {
                    String col = cols[i].trim();
                    if (col.isEmpty()) continue;
                    for (String tok : col.split("\\s+")) {
                        if (tok.startsWith("main=") && tok.length() > 5) {
                            mainId = tok.substring(5).trim();
                            break;
                        }
                    }
                    if (mainId != null) break;
                }
                meta.builds.add(new GameTsvBuild(numVer, disp, mainId));
            }
        }
        return meta;
    }

    private static List<File> resolveShaderDirs(
            File kitRoot,
            Map<String, BuildEntry> builds,
            GameTsvMeta gameMeta,
            String buildSelector) throws IOException {
        String sel = buildSelector == null ? "" : buildSelector.trim();
        String mode;
        if (!sel.isEmpty()) {
            BuildEntry matched = matchBuild(builds, gameMeta, sel);
            mode = matched != null ? effectiveShaderMode(matched) : "base";
        } else {
            String shared = sharedShaderMode(builds);
            if (shared != null) {
                mode = shared;
            } else if (gameMeta != null && gameMeta.packageVer != null) {
                BuildEntry byPkg = matchBuild(builds, gameMeta, gameMeta.packageVer);
                mode = byPkg != null ? effectiveShaderMode(byPkg) : "base";
            } else {
                mode = "base";
            }
        }
        return resolveShaderModeDirs(kitRoot, mode);
    }

    private static String effectiveShaderMode(BuildEntry entry) {
        return entry.shaders != null ? entry.shaders : "base";
    }

    private static String sharedShaderMode(Map<String, BuildEntry> builds) {
        if (builds.isEmpty()) return null;
        String shared = null;
        for (BuildEntry b : builds.values()) {
            String m = effectiveShaderMode(b);
            if (shared == null) {
                shared = m;
            } else if (!shared.equals(m)) {
                return null;
            }
        }
        return shared;
    }

    private static BuildEntry matchBuild(Map<String, BuildEntry> builds, GameTsvMeta gameMeta, String selector) {
        if (builds.isEmpty() || selector == null || selector.isEmpty()) return null;

        // 1) Exact [builds."<ver>"] key match.
        BuildEntry exact = builds.get(selector);
        if (exact != null) return exact;

        // 2) Match via game.tsv build row mapping numeric version to display version and/or main=<id>.
        String numSel = normalizeNumericVersion(selector);
        if (numSel != null && gameMeta != null) {
            for (GameTsvBuild gb : gameMeta.builds) {
                if (!numSel.equals(gb.numericVer)) continue;
                if (gb.displayVer != null) {
                    BuildEntry byDisp = builds.get(gb.displayVer);
                    if (byDisp != null) return byDisp;
                }
                if (gb.mainBuildId != null) {
                    BuildEntry byMain = matchByMainBuildId(builds, gb.mainBuildId);
                    if (byMain != null) return byMain;
                }
            }
        }

        // 3) Case-insensitive exact or >=16-hex prefix match on main build ID.
        return matchByMainBuildId(builds, selector);
    }

    private static BuildEntry matchByMainBuildId(Map<String, BuildEntry> builds, String candidate) {
        if (candidate == null) return null;
        String normCand = candidate.trim().toLowerCase(Locale.ROOT);
        if (!isHexString(normCand)) return null;

        for (BuildEntry b : builds.values()) {
            if (b.mainBuildId == null) continue;
            String normMain = b.mainBuildId.trim().toLowerCase(Locale.ROOT);
            if (!isHexString(normMain)) continue;
            if (normMain.equals(normCand)) return b;
        }
        for (BuildEntry b : builds.values()) {
            if (b.mainBuildId == null) continue;
            String normMain = b.mainBuildId.trim().toLowerCase(Locale.ROOT);
            if (!isHexString(normMain)) continue;
            int minLen = Math.min(normMain.length(), normCand.length());
            if (minLen >= 16 && (normMain.startsWith(normCand) || normCand.startsWith(normMain))) {
                return b;
            }
        }
        return null;
    }

    private static String normalizeNumericVersion(String raw) {
        if (raw == null || raw.isEmpty()) return null;
        int start = 0;
        char first = raw.charAt(0);
        if (first == 'v' || first == 'V') {
            start = 1;
        }
        if (start >= raw.length()) return null;
        for (int i = start; i < raw.length(); i++) {
            char c = raw.charAt(i);
            if (c < '0' || c > '9') return null;
        }
        return raw.substring(start);
    }

    private static boolean isHexString(String s) {
        if (s == null || s.isEmpty()) return false;
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            boolean hex = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
            if (!hex) return false;
        }
        return true;
    }

    private static List<File> resolveShaderModeDirs(File kitRoot, String mode) throws IOException {
        if (mode == null || mode.isEmpty()) {
            throw new IOException("Unknown shader mode: " + mode);
        }
        List<String> relDirs = new ArrayList<>(2);
        if ("base".equals(mode)) {
            relDirs.add("base");
        } else if (mode.startsWith("base+")) {
            String dir = mode.substring("base+".length());
            validateShaderSubdir(dir, mode);
            if ("base".equals(dir)) {
                throw new IOException("Invalid shader mode (base+base): " + mode);
            }
            relDirs.add("base");
            relDirs.add(dir);
        } else if (mode.startsWith("standalone:")) {
            String dir = mode.substring("standalone:".length());
            validateShaderSubdir(dir, mode);
            relDirs.add(dir);
        } else {
            throw new IOException("Unknown shader mode: " + mode);
        }

        String kitCanon = kitRoot.getCanonicalPath();
        String kitPrefix = kitCanon.endsWith(File.separator) ? kitCanon : kitCanon + File.separator;
        File shadersRoot = new File(kitRoot, "shaders");
        String shadersCanon = shadersRoot.getCanonicalPath();
        if (!shadersCanon.startsWith(kitPrefix)) {
            throw new IOException("Shaders directory escapes kit directory");
        }
        String shadersPrefix = shadersCanon.endsWith(File.separator) ? shadersCanon : shadersCanon + File.separator;

        List<File> resolved = new ArrayList<>(relDirs.size());
        for (String rel : relDirs) {
            File target = new File(shadersRoot, rel);
            String targetCanon = target.getCanonicalPath();
            if (!targetCanon.startsWith(shadersPrefix)) {
                throw new IOException("Shader directory escapes shaders root: " + rel);
            }
            resolved.add(target);
        }
        return resolved;
    }

    private static void validateShaderSubdir(String dir, String mode) throws IOException {
        if (dir == null || dir.isEmpty() || !dir.equals(dir.trim())) {
            throw new IOException("Invalid shader directory in mode: " + mode);
        }
        if (dir.indexOf('\0') >= 0 || dir.indexOf('\\') >= 0 || dir.indexOf('\r') >= 0 || dir.indexOf('\n') >= 0) {
            throw new IOException("Invalid shader directory in mode: " + mode);
        }
        if (dir.startsWith("/") || dir.endsWith("/") || dir.contains("//")) {
            throw new IOException("Invalid shader directory in mode: " + mode);
        }
        String[] segs = dir.split("/", -1);
        for (String seg : segs) {
            if (seg.isEmpty() || ".".equals(seg) || "..".equals(seg)) {
                throw new IOException("Invalid shader directory segment in mode: " + mode);
            }
        }
    }

    private static String optNullable(JSONObject obj, String key) {
        if (!obj.has(key) || obj.isNull(key)) return null;
        String v = obj.optString(key, null);
        return v == null || v.isEmpty() ? null : v;
    }
}
