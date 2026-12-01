// PEANUTS begin: a Peanuts file as a whole (mod kits), so every hunk of it is marked.
// A port's installed mod changed to another version of its kit (PortInstall), driven by peanuts/tests/test_mod_kits.py: args[0] holds mod/ (a mod's download), game/
// (the game's files), v1.tsv and v2.tsv (two versions of its recipe). What an update leaves must be what a fresh install of that version is, going back the same;
// a stop before the decision leaves the version before, a stop at any step after it ends in the new one; an update that cannot be made changes nothing
package dev.peanuts.mods;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.List;
import java.util.TreeMap;

public final class PortInstallJvmTest {
    private static void check(boolean ok, String what) { if (!ok) throw new AssertionError(what); }

    static final String ID = "0100152000022000";
    static File work, download, game;
    static ModPort.GameFiles files = path -> { File f = new File(game, path); return f.isFile() ? Files.readAllBytes(f.toPath()) : null; };

    static ModPort port(String version) throws IOException {
        ModPort p = ModPort.parse("pack.tsv", new String(Files.readAllBytes(new File(work, "v" + version.charAt(0) + ".tsv").toPath()), StandardCharsets.UTF_8));
        p.version = version;
        p.sha256 = "sha-" + version;
        return p;
    }

    static File install(String name, String version) {
        File root = new File(work, name);
        ModImporter.Result r = ModImporter.importFrom(download, root, ID, null, null, java.util.Collections.singletonList(port0(version)), files, null);
        check(r.ok, "installed: " + r.error);
        return new File(root, r.modName);
    }

    /** The download as an app without ports added it: its folders as they are, a code mod, turned off */
    static File raw(String name) throws IOException {
        File m = new File(work, name);
        copy(download, m);
        ModStore.Mod mod = new ModStore.Mod(m);
        mod.name = "Pack as it is"; mod.version = ""; mod.enabled = false; mod.kind = ModStore.KIND_CODE;
        ModStore.save(mod);
        return m;
    }

    static ModPort port0(String v) { try { return port(v); } catch (IOException e) { throw new AssertionError(e); } }

    /** What the game sees of the mod: every file but .port/ and the manifest, by path */
    static TreeMap<String, String> seen(File mod) throws IOException {
        TreeMap<String, String> out = new TreeMap<>();
        for (java.util.Map.Entry<String, File> e : ModPort.files(mod).entrySet())
            if (!e.getKey().startsWith(".port/") && !e.getKey().equals("mod.json")) out.put(e.getKey(), new String(Files.readAllBytes(e.getValue().toPath()), StandardCharsets.ISO_8859_1));
        return out;
    }

    static TreeMap<String, String> all(File mod) throws IOException {
        TreeMap<String, String> out = new TreeMap<>();
        for (java.util.Map.Entry<String, File> e : ModPort.files(mod).entrySet())
            if (!e.getKey().equals(".port/lock")) out.put(e.getKey(), new String(Files.readAllBytes(e.getValue().toPath()), StandardCharsets.ISO_8859_1));
        return out;
    }

    static void copy(File from, File to) throws IOException {
        for (java.util.Map.Entry<String, File> e : ModPort.files(from).entrySet()) {
            File t = new File(to, e.getKey());
            Files.createDirectories(t.getParentFile().toPath());
            Files.copy(e.getValue().toPath(), t.toPath(), StandardCopyOption.REPLACE_EXISTING);
        }
    }

    static String version(File mod) { return ModStore.read(mod).version; }

    static String refused(File mod, ModPort p, ModPort.GameFiles g) throws IOException {
        TreeMap<String, String> before = all(mod);
        try { PortInstall.update(mod, p, g, null); } catch (IOException e) {
            check(all(mod).equals(before), "an update that cannot be made changes nothing: " + e.getMessage());
            return e.getMessage();
        }
        throw new AssertionError("not refused");
    }

    public static void main(String[] a) throws IOException {
        work = new File(a[0]);
        download = new File(work, "mod");
        game = new File(work, "game");
        File v1 = install("a", "1.0.0"), v2 = install("b", "2.0.0");
        check(version(v1).equals("1.0.0") && PortInstall.receipt(v1).version.equals("1.0.0") && PortInstall.receipt(v1).before.isEmpty(), "the install says which version it is");
        check(!new File(v1, ".port/src/exefs").exists() && !ModPort.files(v1).keySet().toString().contains(".nro"), "the mod's code is nowhere, not among the kept files either");
        check(new File(v1, ".port/src/romfs/UI/cmn/menu.sarc").isFile(), "the mod's own archive is kept");
        TreeMap<String, String> one = seen(v1), two = seen(v2);
        check(!one.equals(two) && one.containsKey("romfs/Course/B/a.bin") && two.containsKey("romfs/Course/A/a.bin"), "two versions that differ");

        // up, back, and up again: each is what a fresh install of that version is
        PortInstall.update(v1, port("2.0.0"), files, null);
        check(seen(v1).equals(two), "updated: " + seen(v1).keySet() + " vs " + two.keySet());
        check(version(v1).equals("2.0.0") && PortInstall.receipt(v1).before.equals("1.0.0") && PortInstall.receipt(v1).sha256.equals("sha-2.0.0"), "the version after an update");
        check(ModStore.read(v1).enabled && ModStore.KIND_FILES.equals(ModStore.read(v1).kind), "its switch and kind stay");
        PortInstall.update(v1, port("1.0.0"), files, null);
        check(seen(v1).equals(one), "gone back: " + seen(v1).keySet() + " vs " + one.keySet());
        check(version(v1).equals("1.0.0") && PortInstall.receipt(v1).before.equals("2.0.0"), "the version after going back");
        PortInstall.update(v1, port("2.0.0"), files, null);
        check(seen(v1).equals(two), "updated again");
        check(!new File(v1, ".port/next").exists() && !new File(v1, ".port/hold").exists() && !PortInstall.pending(v1), "nothing is left beside it");

        // a stop before the decision: the version before, whole, and the next look takes the leftovers
        File c = install("c", "1.0.0");
        TreeMap<String, String> was = all(c);
        int[] reads = {0};
        try { PortInstall.update(c, port("2.0.0"), path -> { if (reads[0]++ > 0) throw new IOException("the storage is full"); return files.read(path); }, null); throw new AssertionError("stopped"); }
        catch (IOException e) { check(e.getMessage().equals("the storage is full"), "the cause: " + e.getMessage()); }
        check(all(c).equals(was) && version(c).equals("1.0.0"), "an update that stopped midway left the version before");
        PortInstall.update(c, port("2.0.0"), files, null);
        check(seen(c).equals(two), "and it can be made after");

        // a stop at any step after the decision ends in the new version: each step's state is made by hand and settled
        File ready = install("d", "1.0.0");
        PortInstall.prepare(ready, PortInstall.receipt(ready), new ArrayList<>(), port("2.0.0"), files, null);
        check(PortInstall.pending(ready) && seen(ready).equals(one), "decided, nothing moved yet");
        List<String[]> ops = new ArrayList<>();
        for (String l : new String(Files.readAllBytes(new File(ready, ".port/journal.tsv").toPath()), StandardCharsets.UTF_8).split("\n")) if (!l.equals("end")) ops.add(l.split("\t", -1));
        int first = 0;
        for (String[] o : ops) if (o[0].equals("1")) first++;
        check(first > 3 && ops.size() - first > 5, "the recipes move enough: " + first + " of " + ops.size());
        for (int stop = 0; stop <= ops.size(); stop++) {
            File s = new File(work, "stop" + stop);
            copy(ready, s);
            for (int i = 0; i < stop; i++) {
                if (i == first) new File(s, ".port/journal.tsv").renameTo(new File(s, ".port/journal2.tsv"));
                String[] o = ops.get(i);
                File from = new File(s, o[1]), to = o[2].isEmpty() ? null : new File(s, o[2]);
                if (to == null) { Files.delete(from.toPath()); continue; }
                Files.createDirectories(to.getParentFile().toPath());
                Files.move(from.toPath(), to.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
            check(PortInstall.settle(s) && !PortInstall.pending(s), "settled after a stop at step " + stop);
            check(seen(s).equals(two) && version(s).equals("2.0.0") && PortInstall.receipt(s).version.equals("2.0.0"), "the new version after a stop at step " + stop);
            check(!PortInstall.settle(s), "nothing left to settle");
            PortInstall.update(s, port("1.0.0"), files, null);   // and it still goes back
            check(seen(s).equals(one), "back after a stop at step " + stop);
            ModStore.deleteQuietly(s);
        }
        // a journal that was cut while it was written decided nothing
        File cut = new File(work, "cut");
        copy(ready, cut);
        String j = new String(Files.readAllBytes(new File(cut, ".port/journal.tsv").toPath()), StandardCharsets.UTF_8);
        Files.write(new File(cut, ".port/journal.tsv").toPath(), j.substring(0, j.length() / 2).getBytes(StandardCharsets.UTF_8));
        check(PortInstall.settle(cut) && !PortInstall.pending(cut) && seen(cut).equals(one) && version(cut).equals("1.0.0"), "a cut journal decides nothing");

        // a game that was started meanwhile reads the mod where it is: nothing changes under it
        File run = install("run", "1.0.0");
        TreeMap<String, String> still = all(run);
        try { PortInstall.update(run, port("2.0.0"), files, () -> true); throw new AssertionError("changed under a game"); }
        catch (IOException x) { check(x.getMessage().startsWith("A game was started") && all(run).equals(still) && !PortInstall.pending(run), "a game runs: " + x.getMessage()); }

        // the shaders of files that were not installed before are to be looked for again (ModShaders); with the same files what was made stays
        File lib = new File(run, "shaders/v-9/dmsh_vk.lib");
        Files.createDirectories(lib.getParentFile().toPath());
        Files.write(lib.toPath(), new byte[] {1});
        ModPort same = port("1.0.0");
        same.version = "1.0.1";
        PortInstall.update(run, same, files, () -> false);
        check(lib.isFile() && version(run).equals("1.0.1"), "the same files: the mod's shaders stay");
        PortInstall.update(run, port("2.0.0"), files, null);
        check(!lib.exists() && seen(run).equals(two), "new files: the mod's shaders are made again");

        // a mod that was added as it is (by an app without ports): converted where it lies it is what an install with the port is, kept files and all, and updates from there
        TreeMap<String, String> kept = new TreeMap<>(all(install("fresh", "1.0.0")));
        File raw = raw("raw");
        check(ModStore.read(raw).hasCode() && PortInstall.receipt(raw) == null, "a code mod");
        TreeMap<String, String> asAdded = all(raw);
        try { PortInstall.convert(raw, ID, port("1.0.0"), path -> { throw new IOException("the storage is full"); }, null); throw new AssertionError("stopped"); }
        catch (IOException x) { check(all(raw).equals(asAdded) && ModStore.read(raw).hasCode(), "a conversion that stopped midway left the mod as it was: " + x.getMessage()); }
        try { PortInstall.convert(raw, ID, ModPort.parse("pack.tsv", "name\tX\nmatch\tromfs/Course/Nine\n"), files, null); throw new AssertionError("another mod"); }
        catch (IOException x) { check(all(raw).equals(asAdded), "another release of the mod: " + x.getMessage()); }
        PortInstall.convert(raw, ID, port("1.0.0"), files, () -> false);
        check(seen(raw).equals(one) && !new File(raw, "exefs").exists(), "converted: " + seen(raw).keySet() + " vs " + one.keySet());
        check(!ModStore.read(raw).hasCode() && version(raw).equals("1.0.0") && ModStore.read(raw).name.equals("Pack as it is") && !ModStore.read(raw).enabled, "a files mod, with its name and switch");
        TreeMap<String, String> now = all(raw);
        for (String f : new String[] {"mod.json", ".port/lock"}) { now.remove(f); kept.remove(f); }
        check(now.equals(kept), "with the record and the kept files of an install: " + now.keySet() + " vs " + kept.keySet());
        check(PortInstall.receipt(raw).before.isEmpty(), "there is no way back to a mod whose code cannot run");
        PortInstall.update(raw, port("2.0.0"), files, null);
        check(seen(raw).equals(two), "and it updates");
        try { PortInstall.convert(raw, ID, port("1.0.0"), files, null); throw new AssertionError("twice"); } catch (IOException x) { check(x.getMessage().startsWith("This mod is converted already"), x.getMessage()); }
        for (int stop = 0; stop < 40; stop += 3) {   // stopped on the way after the decision: whole all the same
            File s = raw("rawstop" + stop);
            List<String[]> moves = new ArrayList<>();
            PortInstall.Receipt r = new PortInstall.Receipt();
            r.titleId = ID; r.port = "pack";
            List<String> code = new ArrayList<>();
            for (String f : ModPort.files(s).keySet()) if (f.startsWith("romfs/") || f.startsWith("exefs/")) { r.has.add(f); if (ModPort.data(f)) r.files.put(f, f); else code.add(f); }
            Files.createDirectories(new File(s, ".port").toPath());
            PortInstall.prepare(s, r, code, port("1.0.0"), files, null);
            for (String l : new String(Files.readAllBytes(new File(s, ".port/journal.tsv").toPath()), StandardCharsets.UTF_8).split("\n")) if (l.startsWith("1\t")) moves.add(l.split("\t", -1));
            for (int i = 0; i < Math.min(stop, moves.size()); i++) {
                Files.createDirectories(new File(s, moves.get(i)[2]).getParentFile().toPath());
                Files.move(new File(s, moves.get(i)[1]).toPath(), new File(s, moves.get(i)[2]).toPath());
            }
            check(PortInstall.settle(s) && seen(s).equals(one) && !ModStore.read(s).hasCode(), "a conversion stopped at step " + stop);
        }

        // added again, the new one takes the old one's place: its switch, its place in the order, its name
        File list = new File(work, "list");
        ModImporter.Result x1 = ModImporter.importFrom(download, list, ID, null, null, java.util.Collections.singletonList(port("1.0.0")), files, null);
        File games = ModStore.gameDir(list, ID), old = new File(games, x1.modName), beside = new File(games, "Other");
        copy(raw("other"), beside);
        ModStore.deleteQuietly(new File(old, ".port"));   // as a port before mod kits left it
        ModStore.setOrder(list, ID, java.util.Arrays.asList(x1.modName, "Other"));
        ModStore.setEnabled(list, ID, x1.modName, false);
        ModImporter.Result x2 = ModImporter.importFrom(download, list, ID, null, null, java.util.Collections.singletonList(port("2.0.0")), files, null);
        check(!x2.modName.equals(x1.modName), "beside it: " + x2.modName);
        check(ModStore.takePlace(list, ID, x2.modName, x1.modName, "Pack", null).equals("Pack"), "its name");
        List<ModStore.Mod> l = ModStore.list(list, ID);
        check(l.size() == 2 && l.get(0).name.equals("Pack") && !l.get(0).enabled && l.get(0).version.equals("2.0.0") && l.get(1).dir.getName().equals("Other") && seen(l.get(0).dir).equals(two), "its place and its switch");
        check(games.list().length == 2, "nothing of the old one is left");

        // what cannot be updated says why and stays as it is
        File e = install("e", "1.0.0");
        check(refused(e, port("2.0.0"), null).startsWith("Build the game first"), "no game files");
        ModPort other = ModPort.parse("other.tsv", "name\tX\nmatch\tromfs/Course\n");
        check(refused(e, other, files).startsWith("This mod was added before"), "another port's");
        ModPort release = ModPort.parse("pack.tsv", "name\tX\nmatch\tromfs/Course/Nine\n");
        check(refused(e, release, files).startsWith("This version is for another release"), "another release of the mod");
        check(refused(e, ModPort.parse("pack.tsv", "name\tX\nmatch\tromfs/Course\ndrop\t**\n"), files).startsWith("This version would leave nothing"), "a version that installs nothing");
        new File(e, "romfs/Course/B/a.bin").delete();
        check(refused(e, port("2.0.0"), files).startsWith("A file of the mod is missing"), "a file the player took away");
        ModStore.deleteQuietly(new File(e, ".port"));
        check(PortInstall.receipt(e) == null && refused(e, port("2.0.0"), files).startsWith("This mod was added before"), "a mod from before mod kits");

        // a recipe never brings code along, whatever its rows say
        for (String bad : new String[] {"move\tromfs/a\texefs/main", "move\tromfs/a\tromfs/skyline/plugins/x", "move\tromfs/a\tromfs/x.nro", "gamefile\tx\t../x", "move\tromfs/a\tromfs/../../x", "gamefile\tx\tromfs\\..\\x",
                "text\texefs/x\tm\tl\tt", "move\tromfs/a\t/sdcard/x", "move\tromfs/a\tromfs//x"}) {
            boolean no = false;
            try { ModPort.parse("t.tsv", "name\tX\nmatch\ty\n" + bad + "\n"); } catch (IOException x) { no = true; }
            check(no, "refused: " + bad);
        }
        ModPort lazy = ModPort.parse("t.tsv", "name\tX\nmatch\tromfs\nmove\tromfs/Course/\tromfs/Tracks/\n");   // no drop rows at all
        for (String t : lazy.plan(ModPort.files(download).keySet()).keySet()) check(ModPort.data(t), "no code in a plan: " + t);
        System.out.println("ok");
    }
}
// PEANUTS end
