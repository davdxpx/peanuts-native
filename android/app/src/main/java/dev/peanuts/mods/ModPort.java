package dev.peanuts.mods;

import java.io.BufferedReader;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.regex.Pattern;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/**
 * A port of a mod made for another version of a game (most often its 32-bit version, whose code cannot run here) onto the version this app plays: a recipe
 * from the game's profile, {@code dm/games/<title ID>/mod_ports/<name>.tsv}, says which files of the mod go where and which stay out. The mod's code never
 * comes along; what is ported are its files, laid out so the game this app plays reads them. Nothing of the mod is in the recipe: only paths, and the
 * conversion runs on the player's own copy of the mod at the install. Plain Java (no android.*), like {@link ModImporter}, which runs it.
 * <p>
 * A recipe is tab-separated rows, '#' starts a comment:
 * <ul>
 * <li>{@code name <text>}: the installed mod's name</li>
 * <li>{@code match <path>}: a file or folder the mod must have (every match row must hold) for the recipe to be its</li>
 * <li>{@code drop <pattern>}: files no move takes that stay out ({@code *} within one path part, {@code **} across parts)</li>
 * <li>{@code move <from> <to>}: a file to a new path, or with a trailing '/' a folder's files to a new folder. A source may go to several places; once
 *     moved it is not also kept at its own path. A source the mod does not have is skipped (a recipe names everything a mod may ship)</li>
 * <li>{@code text <archive> <msbt> <label> <text>}: a label of the game's own text, in its own SARC archive at that path ({@code *} for the language
 *     folder: each archive the mod ships there), set to text, where {@code {mod <msbt> <label>}} is a text of the mod's archive at the same path and
 *     {@code {game <msbt> <label>}} one of the game's (as it was before the port changed anything). A row whose text names something neither has is
 *     skipped. The mod's own archive does not replace the game's: a mod for another version ships that version's archives, and the game's own
 *     carry this version's texts</li>
 * <li>{@code texture <archive> <inner archive> <texture> <mod texture>}: a texture in a BNTX file of an archive inside the game's own archive takes
 *     the texture of the mod's archive at the same path ({@link Bntx#copyTexture}: same size, its own format, in the game's texture's space)</li>
 * <li>{@code gamefile <game path> <to>}: a file of the game's own RomFS (its path there) at a path of the port, as a mod made for another version took
 *     one of the game's files by its own code (a track that plays another track's music)</li>
 * </ul>
 * Paths are relative to the mod's root, the folder that holds its {@code romfs/} and {@code exefs/}. Every other file of the mod keeps its path.
 * <p>
 * A recipe comes as a mod kit ({@code dev.peanuts.build.ModKits}, peanuts/docs/BUILD-KITS.md "Mod kits"): the APK brings each port's newest, and a newer one can
 * come from the kits release. So a recipe never decides what is code: a port writes files of the game's RomFS only ({@link #data}), whatever its rows say.
 */
public final class ModPort {
    /**
     * What a recipe can ask of this app (a kit names the level it needs; an older app keeps its earlier kit). ROWS are the row kinds each level brought, the
     * first level's first; a new row kind, or a row that needs something new of the game's host, is one level more (peanuts/scripts/modkits.py reads ROWS)
     */
    static final String[] ROWS = {"name match drop move text texture gamefile"};
    public static final int LEVEL = ROWS.length;

    public final String file, name;
    /** The kit it comes from (ModKits): its version and the kit's SHA-256; empty for a recipe read by itself */
    public String version = "", sha256 = "";
    private final List<String> match = new ArrayList<>();
    private final List<Pattern> drop = new ArrayList<>();
    private final List<String[]> move = new ArrayList<>();
    private final List<String[]> edit = new ArrayList<>();   // text and texture rows: {kind, archive, ...}
    private final List<String[]> gamefile = new ArrayList<>();

    /** The game's own RomFS files (the port reads the archives it edits from them) */
    public interface GameFiles { byte[] read(String romfsPath) throws IOException; }

    private ModPort(String file, String name) { this.file = file; this.name = name; }

    /** A recipe's text; IOException names the row a recipe cannot have (the profile's own file: a test keeps every shipped recipe readable) */
    public static ModPort parse(String file, String text) throws IOException {
        String name = null;
        List<String[]> rows = new ArrayList<>();
        int n = 0;
        for (String line : text.split("\n", -1)) {
            n++;
            int hash = line.indexOf('#');
            String l = (hash >= 0 ? line.substring(0, hash) : line).replace("\r", "");
            if (l.trim().isEmpty()) continue;
            String[] c = l.split("\t", -1);
            for (int i = 0; i < c.length; i++) c[i] = c[i].trim();
            int want = c[0].matches("move|gamefile") ? 3 : c[0].matches("text|texture") ? 5 : 2;
            // a text row's text may be empty: the label then shows nothing
            if (!(" " + String.join(" ", ROWS) + " ").contains(" " + c[0] + " ") || c.length != want || c[1].isEmpty() || (!c[0].equals("text") && c[want - 1].isEmpty()) || c[1].contains(".."))
                throw new IOException(file + ":" + n + ": not a recipe row: " + line.trim());
            String to = c[0].matches("move|gamefile") ? c[2] : c[0].matches("text|texture") ? c[1] : null;
            if (to != null && !data(to)) throw new IOException(file + ":" + n + ": " + to + ": a port writes files of the game's RomFS only, never code");
            if (c[0].equals("name")) name = c[1]; else rows.add(c);
        }
        if (name == null) throw new IOException(file + ": no name row");
        ModPort p = new ModPort(file, name);
        for (String[] c : rows) {
            if (c[0].equals("match")) p.match.add(c[1]);
            else if (c[0].equals("drop")) p.drop.add(glob(c[1]));
            else if (c[0].equals("move")) p.move.add(new String[] {c[1], c[2]});
            else if (c[0].equals("gamefile")) p.gamefile.add(new String[] {c[1], c[2]});
            else p.edit.add(c);
        }
        if (p.match.isEmpty()) throw new IOException(file + ": no match row");
        return p;
    }

    /**
     * Whether a path may be one a port writes: a file of the game's RomFS, never code (Skyline's plugins are in romfs/, and a .nro is one wherever it is).
     * A mod's own files are held to it too ({@link #plan}), so a recipe that forgets to drop the mod's code does not bring it along
     */
    static boolean data(String rel) {
        if (!rel.startsWith("romfs/") || rel.indexOf('\\') >= 0) return false;
        for (String part : (rel.endsWith("/") ? rel.substring(0, rel.length() - 1) : rel).split("/", -1)) if (part.isEmpty() || part.equals(".") || part.equals("..")) return false;
        String low = rel.toLowerCase(Locale.ROOT);
        return !low.startsWith("romfs/skyline/") && !low.matches(".*\\.(nro|nso|npdm|nsp|so|py|ips|elf|dll)");
    }

    /** The port's name in its game's profile and its kits: its recipe's file name without .tsv */
    public String id() { return file.endsWith(".tsv") ? file.substring(0, file.length() - 4) : file; }

    /** The recipes of a game in a zip that has them at dm/games/&lt;title ID&gt;/mod_ports/ (a mod kit) */
    public static List<ModPort> load(InputStream toolsZip, String titleId) throws IOException {
        String dir = "dm/games/" + titleId.toUpperCase(Locale.ROOT) + "/mod_ports/";
        List<ModPort> out = new ArrayList<>();
        try (ZipInputStream z = new ZipInputStream(toolsZip)) {
            for (ZipEntry e; (e = z.getNextEntry()) != null; ) {
                String n = e.getName();
                if (e.isDirectory() || !n.startsWith(dir) || !n.endsWith(".tsv") || n.indexOf('/', dir.length()) >= 0) continue;
                BufferedReader r = new BufferedReader(new InputStreamReader(z, StandardCharsets.UTF_8));
                StringBuilder b = new StringBuilder();
                for (String line; (line = r.readLine()) != null; ) b.append(line).append('\n');
                out.add(parse(n.substring(dir.length()), b.toString()));
            }
        }
        return out;
    }

    /** The first recipe whose every match row the mod has; null: none is this mod's */
    public static ModPort find(List<ModPort> ports, File root) {
        if (ports == null || root == null) return null;
        java.util.Set<String> has = files(root).keySet();
        for (ModPort p : ports) if (p.matches(has)) return p;
        return null;
    }

    /** Whether a mod with these files (paths relative to its root) is this port's: it has every match row's file or folder */
    boolean matches(java.util.Set<String> has) {
        for (String m : match) {
            String dir = m.endsWith("/") ? m : m + "/";
            boolean found = has.contains(m);
            for (java.util.Iterator<String> i = has.iterator(); !found && i.hasNext(); ) found = i.next().startsWith(dir);
            if (!found) return false;
        }
        return true;
    }

    /** A mod's files by their paths relative to its root */
    static java.util.TreeMap<String, File> files(File root) {
        java.util.TreeMap<String, File> files = new java.util.TreeMap<>();
        list(root, "", files);
        return files;
    }

    /** What the ported mod holds: its path → the mod's file it comes from, in a stable order. The mod's own folder is only read */
    public Map<String, File> plan(File root) {
        Map<String, File> files = files(root), out = new LinkedHashMap<>();
        for (Map.Entry<String, String> e : plan(files.keySet()).entrySet()) out.put(e.getKey(), files.get(e.getValue()));
        return out;
    }

    /** The same by names alone: the ported mod's path → the mod's path it comes from. Code is never among them ({@link #data}) */
    Map<String, String> plan(java.util.Collection<String> files) {
        Map<String, String> out = new LinkedHashMap<>();
        java.util.Set<String> moved = new java.util.HashSet<>();
        for (String[] m : move) {
            boolean folder = m[0].endsWith("/");
            for (String rel : files) {
                if (folder ? !rel.startsWith(m[0]) : !rel.equals(m[0])) continue;
                String to = folder ? m[1] + rel.substring(m[0].length()) : m[1];
                moved.add(rel);
                if (data(to)) out.put(to, rel);
            }
        }
        for (String rel : files) if (!moved.contains(rel) && !dropped(rel) && data(rel)) out.putIfAbsent(rel, rel);
        return out;
    }

    private static final Pattern REF = Pattern.compile("\\{(mod|game) ([^ }]+) ([^ }]+)\\}");

    /**
     * The game's own archives the text and texture rows change, changed: their path in the mod → their bytes, which the install writes over whatever
     * the plan put there. Empty without such rows or the game's files (game null): the port's other files still install, the game's archives stay its own.
     */
    public Map<String, byte[]> edits(File root, GameFiles game) throws IOException { return edits(files(root), game); }

    /** The same with the mod's files where they are now (an installed port keeps some beside its own, {@link PortInstall}) */
    Map<String, byte[]> edits(Map<String, File> files, GameFiles game) throws IOException {
        Map<String, byte[]> out = new LinkedHashMap<>();
        if (game == null || edit.isEmpty()) return out;
        for (String path : files.keySet()) {
            List<String[]> rows = new ArrayList<>();
            for (String[] r : edit) if (glob(r[1]).matcher(path).matches()) rows.add(r);
            if (rows.isEmpty() || !path.startsWith("romfs/")) continue;
            byte[] own = game.read(path.substring("romfs/".length()));
            if (own == null) continue;
            Sarc mine = Sarc.read(own), theirs = Sarc.read(java.nio.file.Files.readAllBytes(files.get(path).toPath()));
            Map<String, Msbt> edited = new LinkedHashMap<>(), before = new java.util.HashMap<>(), mod = new java.util.HashMap<>();
            Map<String, Sarc> inner = new LinkedHashMap<>(), innerMod = new java.util.HashMap<>();
            java.util.Set<String> innerEdited = new java.util.LinkedHashSet<>();
            for (String[] row : rows) {
                if (row[0].equals("texture")) {
                    if (texture(inner(mine, row[2], inner), inner(theirs, row[2], innerMod), row[3], row[4])) innerEdited.add(row[2]);
                    continue;
                }
                String[] r = {row[1], row[2], row[3], row[4]};
                Msbt target = msbt(mine, r[1], edited);
                if (target == null) continue;
                java.io.ByteArrayOutputStream v = new java.io.ByteArrayOutputStream();
                java.util.regex.Matcher m = REF.matcher(r[3]);
                int at = 0;
                boolean ok = true;
                while (ok && m.find()) {
                    byte[] lit = target.encode(r[3].substring(at, m.start()));
                    v.write(lit, 0, lit.length);
                    Msbt src = m.group(1).equals("mod") ? msbt(theirs, m.group(2), mod) : msbt(Sarc.read(own), m.group(2), before);
                    byte[] t = src == null ? null : src.get(m.group(3));
                    if (t == null) ok = false; else v.write(t, 0, t.length);
                    at = m.end();
                }
                if (!ok) continue;
                byte[] lit = target.encode(r[3].substring(at));
                v.write(lit, 0, lit.length);
                target.set(r[2], v.toByteArray());
            }
            if (edited.isEmpty() && innerEdited.isEmpty()) continue;
            for (Map.Entry<String, Msbt> e : edited.entrySet()) mine.get(e.getKey()).data = e.getValue().write();
            for (String n : innerEdited) { Sarc.Entry e = mine.get(n); e.data = yaz0Like(e.data, inner.get(n).write()); }
            out.put(path, yaz0Like(own, mine.write()));
        }
        return out;
    }

    /** The gamefile rows' files, written under dest one at a time (music: MBs each); a file the game does not have is skipped. Nothing without game files.
     *  Their paths */
    public java.util.Set<String> gamefiles(GameFiles game, File dest) throws IOException {
        java.util.Set<String> out = new java.util.LinkedHashSet<>();
        if (game == null) return out;
        for (String[] g : gamefile) {
            byte[] b = game.read(g[0]);
            if (b == null) continue;
            File t = new File(dest, g[1]);
            java.nio.file.Files.createDirectories(t.getParentFile().toPath());
            java.nio.file.Files.write(t.toPath(), b);
            out.add(g[1]);
        }
        return out;
    }

    /** b, Yaz0-wrapped (stored) when like was a Yaz0 stream */
    private static byte[] yaz0Like(byte[] like, byte[] b) {
        return like.length > 4 && like[0] == 'Y' && like[1] == 'a' && like[2] == 'z' && like[3] == '0' ? Sarc.yaz0Stored(b) : b;
    }

    /** An archive inside an archive, read once per cache; null when there is no such file or it is no archive */
    private static Sarc inner(Sarc s, String name, Map<String, Sarc> cache) {
        if (cache.containsKey(name)) return cache.get(name);
        Sarc.Entry e = s.get(name);
        Sarc in;
        try { in = e == null ? null : Sarc.read(e.data); } catch (IOException x) { in = null; }
        cache.put(name, in);
        return in;
    }

    /** The BNTX file in mine that has the texture called name takes theirs' texture called from (in whichever of its BNTX files has it) */
    private static boolean texture(Sarc mine, Sarc theirs, String name, String from) throws IOException {
        if (mine == null || theirs == null) return false;
        for (Sarc.Entry t : mine.files) {
            if (Bntx.find(Sarc.yaz0(t.data), name) < 0) continue;
            for (Sarc.Entry f : theirs.files) {
                byte[] src = Sarc.yaz0(f.data);
                if (Bntx.find(src, from) < 0) continue;
                byte[] dst = Sarc.yaz0(t.data).clone();
                if (!Bntx.copyTexture(dst, name, src, from)) return false;
                t.data = yaz0Like(t.data, dst);
                return true;
            }
        }
        return false;
    }

    /** An archive's message file, read once per cache; null when the archive has no such file */
    private static Msbt msbt(Sarc s, String name, Map<String, Msbt> cache) throws IOException {
        Msbt m = cache.get(name);
        if (m != null) return m;
        Sarc.Entry e = s.get(name);
        if (e == null) return null;
        m = Msbt.read(e.data);
        cache.put(name, m);
        return m;
    }

    private boolean dropped(String rel) {
        for (Pattern p : drop) if (p.matcher(rel).matches()) return true;
        return false;
    }

    private static void list(File dir, String prefix, Map<String, File> out) {
        File[] kids = dir.listFiles();
        if (kids == null) return;
        for (File k : kids) {
            if (k.isDirectory()) list(k, prefix + k.getName() + "/", out);
            else out.put(prefix + k.getName(), k);
        }
    }

    private static Pattern glob(String g) {
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < g.length(); i++) {
            char ch = g.charAt(i);
            if (ch == '*' && i + 1 < g.length() && g.charAt(i + 1) == '*') { b.append(".*"); i++; }
            else if (ch == '*') b.append("[^/]*");
            else b.append(Pattern.quote(String.valueOf(ch)));
        }
        return Pattern.compile(b.toString());
    }
}
