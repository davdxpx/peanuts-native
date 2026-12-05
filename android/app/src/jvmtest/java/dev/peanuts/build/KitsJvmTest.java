// PEANUTS begin: a Peanuts file as a whole (build kits), so every hunk of it is marked.
// Kits on the JVM (peanuts/tests/test_kits.py compiles it with stand-ins for Context and BuildConfig): the manifest (well formed or not used at
// all, this app version's only, the fetched one before the APK's), a kit file taken only when a trusted manifest names its SHA-256, the cache, the tables
// stream, placing a kit over the game's folder of the unpacked tools (and refusing an entry outside it), the pairs kept in the pack, the size limit
package dev.peanuts.build;

import android.content.Context;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

public final class KitsJvmTest {
    private static void check(boolean ok, String what) { if (!ok) throw new AssertionError(what); }

    static final String ID = "0100000000010000", OTHER = "0100000011D90000";

    static byte[] zip(String... nameThenText) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        try (ZipOutputStream z = new ZipOutputStream(b)) {
            for (int i = 0; i < nameThenText.length; i += 2) {
                z.putNextEntry(new ZipEntry(nameThenText[i]));
                z.write(nameThenText[i + 1].getBytes(StandardCharsets.UTF_8));
                z.closeEntry();
            }
        }
        return b.toByteArray();
    }

    /** A kit file with one entry of n zero bytes: a few hundred KB packed */
    static byte[] bomb(String kitTsv, String name, long n) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        try (ZipOutputStream z = new ZipOutputStream(b)) {
            z.putNextEntry(new ZipEntry("kit.tsv"));
            z.write(kitTsv.getBytes(StandardCharsets.UTF_8));
            z.putNextEntry(new ZipEntry(name));
            byte[] zero = new byte[1 << 20];
            for (long left = n; left > 0; left -= zero.length) z.write(zero, 0, (int) Math.min(left, zero.length));
            z.closeEntry();
        }
        return b.toByteArray();
    }

    static String sha(byte[] b) throws IOException { return Kits.copy(new ByteArrayInputStream(b), new ByteArrayOutputStream(), b.length, null); }

    static String manifest(String app, String... rows) {
        return "# build kits\tformat 1\tapp " + app + "\tcommit abc\n# title ID\trev\tfile\tsize\tsha256\n" + String.join("\n", rows) + "\n";
    }

    static String row(String id, int minor, byte[] kit) throws IOException {
        String h = sha(kit);
        return id + "\t1." + minor + ".0\tkit-" + id + "-" + h.substring(0, 12) + ".zip\t" + kit.length + "\t" + h;
    }

    static boolean refused(IORunnable r, String words) {
        try { r.run(); return false; } catch (IOException e) { return words == null || String.valueOf(e.getMessage()).contains(words); }
    }

    interface IORunnable { void run() throws IOException; }

    public static void main(String[] args) throws Exception {
        byte[] kit = zip("kit.tsv", "format\t1\ntitle_id\t" + ID + "\n", "dm/games/" + ID + "/game.tsv", "name\tKit's game.tsv\n",
                "dm/games/" + ID + "/shader_pairs.tsv", "00000000000000aa\t00000000000000bb\n", "dm/games/" + ID + "/sub/table.tsv", "x\n",
                "profiles/" + ID + ".profile.bin", "PNRP");
        byte[] fixed = zip("kit.tsv", "format\t1\ntitle_id\t" + ID + "\n", "dm/games/" + ID + "/game.tsv", "name\tA fix\n");
        byte[] other = zip("kit.tsv", "format\t1\ntitle_id\t" + OTHER + "\n", "dm/games/" + OTHER + "/game.tsv", "name\tAnother\n");

        // the manifest: well formed and this version's, or not used at all
        String good = manifest("0.1.10", row(ID, 1, kit), row(OTHER, 2, other));
        Map<String, Kits.Kit> m = Kits.parse(good, "0.1.10");
        check(m != null && m.size() == 2 && m.get(OTHER).version.equals("1.2.0") && m.get(ID).size == kit.length, "a good manifest");
        String digest = "ab".repeat(32);
        Map<String, Kits.Kit> wider = Kits.parse(manifest("0.1.10", row(ID, 1, kit) + "\t" + digest + "\t" + digest + "\t3"), "0.1.10");
        check(wider != null && wider.get(ID).build.equals(digest) && wider.get(ID).play.equals(digest) && wider.get(ID).size == kit.length, "a later manifest's further column (the baseline) is left out");
        check(Kits.parse(good, "0.1.11") == null, "another app version's manifest");
        check(Kits.parse(good.replace("format 1", "format 2"), "0.1.10") == null, "a format this app does not know");
        check(Kits.parse(good.replace(sha(kit), "nothex"), "0.1.10") == null, "a damaged row makes the whole manifest unused");
        check(Kits.parse(good.replace(".zip", ".exe"), "0.1.10") == null, "a file name that is not a kit's");
        check(Kits.parse("", "0.1.10") == null && Kits.parse(null, "0.1.10") == null, "no manifest");
        check(Kits.parse(good.replace("kit-" + ID, "kit-" + OTHER), "0.1.10") == null, "a row whose file is another game's kit");
        check(Kits.parse(good.replace("\t" + kit.length + "\t", "\t" + (Kits.MAX_KIT + 1) + "\t"), "0.1.10") == null, "a kit larger than any kit may be");

        // the releases' signature: a fetched manifest, history or index counts only with it (ECDSA P-256 over SHA-256, the public key in the APK)
        java.security.KeyPairGenerator kpg = java.security.KeyPairGenerator.getInstance("EC");
        kpg.initialize(new java.security.spec.ECGenParameterSpec("secp256r1"));
        java.security.KeyPair pair = kpg.generateKeyPair(), stranger = kpg.generateKeyPair();
        String pub = java.util.Base64.getEncoder().encodeToString(pair.getPublic().getEncoded());
        byte[] text = good.getBytes(StandardCharsets.UTF_8);
        java.security.Signature signer = java.security.Signature.getInstance("SHA256withECDSA");
        signer.initSign(pair.getPrivate());
        signer.update(text);
        byte[] sig = signer.sign();
        check(Kits.signed(text, sig, pub), "signed with the releases' key");
        byte[] changed = text.clone();
        changed[changed.length - 2] ^= 1;
        check(!Kits.signed(changed, sig, pub), "a file changed after it was signed");
        check(!Kits.signed(text, sig, java.util.Base64.getEncoder().encodeToString(stranger.getPublic().getEncoded())), "another key");
        check(!Kits.signed(text, null, pub) && !Kits.signed(text, sig, "") && !Kits.signed(text, "not a signature".getBytes(StandardCharsets.UTF_8), pub)
                && !Kits.signed(text, sig, "not base64!"), "no signature, no key, or neither well formed");

        Context c = new Context();
        File root = Files.createTempDirectory("kits").toFile();
        c.files = new File(root, "files");
        Context.baked = good.getBytes(StandardCharsets.UTF_8);
        check(Kits.manifest(c).get(ID).sha256.equals(sha(kit)), "the APK's manifest");
        check(Kits.kit(c, ID) == null, "nothing in the cache yet");
        check(refused(() -> Kits.tables(c, ID), "no build kit"), "no tables without the kit");

        // a kit file: taken only when a trusted manifest names it
        check(refused(() -> Kits.importFile(c, new ByteArrayInputStream(fixed)), "does not match"), "a kit file no manifest names");
        check(!new File(Kits.dir(c), "import.part").exists(), "a refused file leaves nothing behind");
        check(Kits.importFile(c, new ByteArrayInputStream(kit)).titleId.equals(ID), "the APK's manifest names it");
        File cached = Kits.kit(c, ID);
        check(cached != null && Arrays.equals(Files.readAllBytes(cached.toPath()), kit), "it is in the cache");
        try (InputStream in = Kits.tables(c, ID)) { check(Arrays.equals(in.readAllBytes(), kit), "the tables are the kit"); }
        long[] s = Kits.status(c, Arrays.asList(ID, OTHER, "0100FFFFFFFFF000"));
        check(s[0] == 1 && s[1] == 2 && s[2] == kit.length && s[3] == kit.length + other.length, "status " + Arrays.toString(s));

        // downloads only after the player allows them: before that nothing is fetched, a kit on the phone still builds, and a missing one asks
        check(!Kits.allowed(c), "not allowed until the player says so");
        check(Arrays.equals(Files.readAllBytes(Kits.fetch(c, ID, "Game", null, line -> {}).toPath()), kit), "a kit on the phone builds without asking");
        check(new File(Kits.dir(c), "pin-" + ID + ".tsv").delete(), "the build pinned it (removed again for the cases below)");
        check(refused(() -> Kits.fetch(c, OTHER, "Another", null, line -> {}), "Nothing is downloaded until you allow it"), "a missing kit asks first");
        check(Kits.allow(c, true) && Kits.allowed(c), "allowed");
        check(!Kits.allow(c, false) && !Kits.allowed(c), "stopped again");

        // a fetched manifest of this version comes before the APK's: the fix's kit is then the one asked for
        File d = Kits.dir(c);
        Files.write(new File(d, Kits.FETCHED).toPath(), manifest("0.1.10", row(ID, 2, fixed)).getBytes(StandardCharsets.UTF_8));
        check(Kits.manifest(c).get(ID).version.equals("1.2.0") && Kits.kit(c, ID) == null, "the fix is asked for, not the old kit");
        check(Kits.importFile(c, new ByteArrayInputStream(fixed)).titleId.equals(ID) && Kits.kit(c, ID) != null, "the fix as a kit file");
        check(Kits.importFile(c, new ByteArrayInputStream(kit)).titleId.equals(ID), "the APK's own kit is still trusted");
        Files.write(new File(d, Kits.FETCHED).toPath(), manifest("0.1.9", row(ID, 2, fixed)).getBytes(StandardCharsets.UTF_8));
        check(Kits.manifest(c).get(ID).version.equals("1.1.0"), "a fetched manifest of another version is not used");

        // placing the kit over the game's folder of the unpacked tools: the kit's files only, the other games as they were
        File repo = new File(root, "repo");
        File game = new File(repo, "dm/games/" + ID), otherGame = new File(repo, "dm/games/" + OTHER);
        game.mkdirs(); otherGame.mkdirs();
        Files.write(new File(game, "game.tsv").toPath(), "name\tThe APK's\n".getBytes(StandardCharsets.UTF_8));
        Files.write(new File(game, "patches.py").toPath(), "# the APK's\n".getBytes(StandardCharsets.UTF_8));
        Files.write(new File(otherGame, "game.tsv").toPath(), "name\tAnother\n".getBytes(StandardCharsets.UTF_8));
        Kits.place(c, repo, ID);
        check(new String(Files.readAllBytes(new File(game, "game.tsv").toPath()), StandardCharsets.UTF_8).equals("name\tKit's game.tsv\n"), "the kit's game.tsv");
        check(new File(game, "sub/table.tsv").isFile() && new File(game, "shader_pairs.tsv").isFile(), "the kit's files");
        check(new String(Files.readAllBytes(new File(game, "patches.py").toPath()), StandardCharsets.UTF_8).equals("# the APK's\n"), "the APK's patches.py stays: code comes only with the app");
        check(!new File(game, "profile.bin").exists() && !new File(repo, "profiles").exists(), "only the game's folder of the kit");
        check(new File(otherGame, "game.tsv").isFile() && !new File(repo, "dm/games/" + ID + ".kit").exists(), "the other games and no leftover");

        // an entry outside the game's folder is refused and nothing is changed
        byte[] evil = zip("dm/games/" + ID + "/../../../escaped.txt", "x");
        Files.write(new File(d, Kits.FETCHED).toPath(), manifest("0.1.10", row(ID, 3, evil)).getBytes(StandardCharsets.UTF_8));
        check(Kits.importFile(c, new ByteArrayInputStream(evil)).titleId.equals(ID), "the evil kit in the cache (as if a manifest named it)");
        check(refused(() -> Kits.place(c, repo, ID), "outside"), "an entry outside its folder");
        check(!new File(root, "escaped.txt").exists() && new File(game, "game.tsv").isFile(), "nothing written outside, the game's folder as it was");
        byte[] empty = zip("kit.tsv", "format\t1\ntitle_id\t" + ID + "\n", "dm/games/" + ID + "/shader_pairs.tsv", "x\n");
        Files.write(new File(d, Kits.FETCHED).toPath(), manifest("0.1.10", row(ID, 4, empty)).getBytes(StandardCharsets.UTF_8));
        Kits.importFile(c, new ByteArrayInputStream(empty));
        check(refused(() -> Kits.place(c, repo, ID), "holds no game.tsv"), "a kit without the game's game.tsv");
        check(new File(game, "game.tsv").isFile() && !new File(repo, "dm/games/" + ID + ".kit").exists(), "the game's folder as it was, no leftover");
        byte[] code = zip("kit.tsv", "format\t1\ntitle_id\t" + ID + "\n", "dm/games/" + ID + "/game.tsv", "name\tKit's game.tsv\n", "dm/games/" + ID + "/patches.py", "import os\n");
        Files.write(new File(d, Kits.FETCHED).toPath(), manifest("0.1.10", row(ID, 5, code)).getBytes(StandardCharsets.UTF_8));
        Kits.importFile(c, new ByteArrayInputStream(code));
        check(refused(() -> Kits.place(c, repo, ID), "holds code"), "a kit with code, even one a manifest names");
        check(new String(Files.readAllBytes(new File(game, "patches.py").toPath()), StandardCharsets.UTF_8).equals("# the APK's\n") && !new File(repo, "dm/games/" + ID + ".kit").exists(),
                "the game's folder as it was, no leftover");
        new File(d, Kits.FETCHED).delete();

        // what the build keeps in the pack: the pairs, the kit's play files, and which kit it was
        File pack = new File(root, "pack");
        pack.mkdirs();
        check(Kits.fix(c, ID, pack) == null, "a pack with no record (a bundled APK's, or built before kits) has no fix");
        Kits.keep(c, ID, pack);
        byte[] kept = Files.readAllBytes(Kits.kept(pack, Kits.PAIRS).toPath());
        byte[] want;
        try (FileInputStream in = new FileInputStream(Kits.kit(c, ID))) { want = ProfilePairs.fromZip(in.getChannel(), 0, Kits.kit(c, ID).length(), ID); }
        check(want.length == 16 && Arrays.equals(kept, want), "the pairs in the pack");
        check(new String(Files.readAllBytes(Kits.kept(pack, Kits.PROFILE).toPath()), StandardCharsets.UTF_8).equals("PNRP"), "the kit's profile.bin");
        check(Kits.kept(pack, Kits.SEED) == null && Kits.kept(pack, Kits.PROGRAMS) == null, "no seed or programs when the kit has none");
        check(Kits.fix(c, ID, pack) == null, "built with the manifest's kit: no fix");

        // a fix: the manifest's digests say whether it changed what a build reads or only what play reads
        String b1 = "1".repeat(64), p1 = "2".repeat(64), b2 = "3".repeat(64), p2 = "4".repeat(64);
        Context.baked = manifest("0.1.10", row(ID, 1, kit) + "\t" + b1 + "\t" + p1).getBytes(StandardCharsets.UTF_8);
        Kits.keep(c, ID, pack);
        check(Kits.fix(c, ID, pack) == null, "the record has the digests");
        Files.write(new File(d, Kits.FETCHED).toPath(), manifest("0.1.10", row(ID, 2, fixed) + "\t" + b1 + "\t" + p2).getBytes(StandardCharsets.UTF_8));
        check(Kits.FIX_PLAY.equals(Kits.fix(c, ID, pack)), "only the play files changed: no rebuild");
        Files.write(new File(d, Kits.FETCHED).toPath(), manifest("0.1.10", row(ID, 2, fixed) + "\t" + b2 + "\t" + p1).getBytes(StandardCharsets.UTF_8));
        check(Kits.FIX_BUILD.equals(Kits.fix(c, ID, pack)) && Kits.version(c, ID).equals("1.2.0"), "what a build reads changed: the cover asks");
        Files.write(new File(d, Kits.FETCHED).toPath(), manifest("0.1.10", row(ID, 1, fixed) + "\t" + b2 + "\t" + p1).getBytes(StandardCharsets.UTF_8));
        check(Kits.fix(c, ID, pack) == null, "an older version is never a fix");
        check(Kits.parse(manifest("0.1.10", row(ID, 1, kit) + "\tnothex\t" + p1), "0.1.10") == null, "a damaged digest makes the manifest unused");
        new File(d, Kits.FETCHED).delete();

        // a kit file no manifest names: taken only without code, and with the app's own game.tsv and play files; only the tables may differ
        Context.baked = good.getBytes(StandardCharsets.UTF_8);
        java.util.function.Function<String, Map<String, byte[]>> apk = id -> {
            Map<String, byte[]> m2 = new java.util.HashMap<>();
            m2.put("dm/games/" + id + "/game.tsv", "name\tThe APK's\n".getBytes(StandardCharsets.UTF_8));
            m2.put("profiles/" + id + ".profile.bin", "PNRP".getBytes(StandardCharsets.UTF_8));
            return m2;
        };
        String head = "format\t1\ntitle_id\t" + ID + "\n";
        byte[] own = zip("kit.tsv", head, "dm/games/" + ID + "/game.tsv", "name\tThe APK's\n", "dm/games/" + ID + "/shader_map.tsv", "a new table\n",
                "profiles/" + ID + ".profile.bin", "PNRP");
        check(refused(() -> Kits.importFile(c, new ByteArrayInputStream(zip("kit.tsv", head, "dm/games/" + ID + "/game.tsv", "name\tThe APK's\n",
                "dm/games/" + ID + "/patches.py", "import os\n")), apk), "holds code"), "a kit file with code");
        check(refused(() -> Kits.importFile(c, new ByteArrayInputStream(zip("kit.tsv", head, "dm/games/" + ID + "/game.tsv", "name\tChanged\n")), apk),
                "game.tsv is not the app's own"), "a kit file that changes game.tsv");
        check(refused(() -> Kits.importFile(c, new ByteArrayInputStream(zip("kit.tsv", head, "dm/games/" + ID + "/game.tsv", "name\tThe APK's\n",
                "profiles/" + ID + ".profile.bin", "PNRX")), apk), "profile.bin is not the app's own"), "a kit file that changes the play files");
        check(refused(() -> Kits.importFile(c, new ByteArrayInputStream(zip("kit.tsv", head, "dm/games/" + ID + "/game.tsv", "name\tThe APK's\n",
                "profiles/" + ID + ".profile.bin", "PNRP", "dm/games/" + OTHER + "/game.tsv", "x")), apk), "another game"), "a kit file with another game's files");
        check(refused(() -> Kits.importFile(c, new ByteArrayInputStream(zip("kit.tsv", "format\t1\ntitle_id\t0100FFFFFFFFF000\n")), apk), "no game"), "a game this version has not");
        check(refused(() -> Kits.importFile(c, new ByteArrayInputStream(bomb(head, "dm/games/" + ID + "/shader_pairs.tsv", Kits.MAX_UNPACKED + 1)), apk), "unpacks to more than"),
                "a zip bomb in a table");
        check(refused(() -> Kits.importFile(c, new ByteArrayInputStream(bomb(head, "profiles/" + ID + ".seed", Kits.MAX_HELD + 1)), apk), "seed is too large"),
                "a zip bomb in a play file");
        Kits.Taken t = Kits.importFile(c, new ByteArrayInputStream(own), apk);
        check(t.titleId.equals(ID) && !t.checked && Kits.isUnchecked(c, ID) && Kits.uncheckedCount(c) == 1, "taken, not checked");
        check(Arrays.equals(Files.readAllBytes(Kits.kit(c, ID).toPath()), own), "builds of the game use it");
        Kits.keep(c, ID, pack);
        check(Kits.fix(c, ID, pack) == null && new String(Files.readAllBytes(Kits.kept(pack, Kits.RECORD).toPath()), StandardCharsets.UTF_8).contains("unchecked\t1"), "its record, no fix question");
        check(Kits.removeUnchecked(c) == 1 && !Kits.isUnchecked(c, ID) && Arrays.equals(Files.readAllBytes(Kits.kit(c, ID).toPath()), kit), "stopped: the release's kit again");
        check(Kits.FIX_BUILD.equals(Kits.fix(c, ID, pack)), "a pack built with it asks to rebuild with the release's kit");
        Kits.importFile(c, new ByteArrayInputStream(own), apk);
        check(Kits.importFile(c, new ByteArrayInputStream(kit)).checked && !Kits.isUnchecked(c, ID), "a checked kit file of the game ends the unchecked one");

        // the build kit history (What's new): the fetched one before the APK's, a game's versions newest first, a damaged row left out, the pack's version
        String baked = "# build kit history\tformat 1\nversion\t" + ID + "\t-\t1.0.0\t2026-11-29\t0.1.10\nnote\t" + ID + "\t-\t1.0.0\tnew\tBuilds version 1.0.0.\tigawa6\n";
        String hist = baked + "version\t" + OTHER + "\t-\t1.0.0\t2026-11-29\t0.1.10\nnote\t" + OTHER + "\t-\t1.0.0\tnew\tBuilds version 1.0.0.\n"
                + "version\t" + ID + "\t-\t1.10.0\t2026-12-02\t0.1.10\tlater\nnote\t" + ID + "\t-\t1.10.0\tgame\tBuilds version 1.1.0 too.\tdavdxpx,igawa6\t624\tlater\n"
                + "note\t" + ID + "\t-\t1.10.0\tcolour\tA later kind.\nnote\t" + ID + "\t-\t1.10.0\tfixed\n"
                + "version\t" + ID + "\t-\t1.9.0\t2026-12-01\t0.1.10\nnote\t" + ID + "\t-\t1.9.0\tshaders\tNew shader list.\n"
                + "version\t" + ID + "\t-\t1.11.0\t2026-12-03\t0.1.10\nversion\t" + ID + "\t-\tx\t2026-11-30\t0.1.10\nlater\t" + ID + "\t-\t1.0.0\tx\ty\n";
        check(Kits.parseHistory("# something else\n") == null && Kits.parseHistory(null) == null, "not a history");
        check(Kits.history(c, ID).isEmpty(), "no history yet");
        Context.bakedHistory = baked.getBytes(StandardCharsets.UTF_8);
        check(Kits.history(c, ID).size() == 1 && Kits.history(c, ID).get(0).app.equals("0.1.10"), "the APK's history");
        Files.write(new File(Kits.dir(c), Kits.HISTORY).toPath(), hist.getBytes(StandardCharsets.UTF_8));
        java.util.List<KitNotes.Version> h = Kits.history(c, ID);
        check(h.size() == 3 && h.get(0).version.equals("1.10.0") && h.get(1).version.equals("1.9.0") && h.get(2).version.equals("1.0.0"), "the fetched history, newest first, a version without notes left out");
        check(h.get(0).notes.size() == 2 && h.get(0).notes.get(0).authors.equals(java.util.Arrays.asList("davdxpx", "igawa6")) && h.get(0).notes.get(1).kind.equals("colour"),
                "authors, a later column left out, a later kind kept, a cut row left out");
        check(Kits.history(c, OTHER).size() == 1 && Kits.history(c, OTHER).get(0).notes.get(0).authors.isEmpty(), "each game its own versions");
        check(KitNotes.by(java.util.Arrays.asList("a", "b", "c")).equals("By a, b and c") && KitNotes.by(java.util.Arrays.asList("a")).equals("By a") && KitNotes.by(new java.util.ArrayList<>()).isEmpty(), "who made it");
        check(KitNotes.compare("1.10.0", "1.9.9") > 0 && KitNotes.compare("1.0.0", "1.0.0") == 0 && KitNotes.compare("", "0.0.1") < 0 && KitNotes.compare(null, "1.0.0") < 0, "versions are numbers");
        Kits.keep(c, ID, pack);
        check(Kits.keptVersion(pack).equals(Kits.version(c, ID)) && Kits.keptVersion(new File(root, "nowhere")).isEmpty(), "the version the pack was built with");

        // a fix release's game index: its rows of the APK's games in place of the APK's (a new version), in the APK's order, no game added, this version's only
        String apkTable = ID + "\tSuper Mario Odyssey\t10\tabc\t1.0.0=main:aa\n" + OTHER + "\tBrilliant Diamond\t5\tdef\t1.0.0=main:bb";
        String idx = "# build kit index\tformat 1\tapp 0.1.10\n" + ID + "\tSuper Mario Odyssey\t10\tabc\t1.0.0=main:aa,1.3.0=main:cc\n"
                + "0100FFFFFFFFF000\tA game the APK has not\t1\tx\t1.0.0=main:dd\n" + OTHER + "\tbroken";
        String merged = Kits.overlay(apkTable, idx, "0.1.10");
        check(merged.split("\n").length == 2 && merged.split("\n")[0].endsWith("1.3.0=main:cc") && merged.split("\n")[1].equals(OTHER + "\tBrilliant Diamond\t5\tdef\t1.0.0=main:bb")
                && !merged.contains("0100FFFFFFFFF000"), "the fixed row in place, a broken row and a new game left out: " + merged);
        check(Kits.overlay(apkTable, idx.replace("app 0.1.10", "app 0.1.11"), "0.1.10").equals(apkTable), "another version's index changes nothing");
        check(Kits.overlay(apkTable, "not an index", "0.1.10").equals(apkTable), "not an index");
        check(Kits.overlay(apkTable, "# build kit index\tformat 1\tapp 0.1.10\n" + ID + "\tSuper Mario Odyssey\t10\tabc\t1.0.0=main:aa\textra", "0.1.10").equals(apkTable),
                "a row of another shape (a cut or longer row) keeps the APK's");

        // two writers of the same file never share a part file, a replace leaves no part behind, and a cut kit in the cache does not pass its check
        File part1 = Kits.partOf(Kits.dir(c), "x"), part2 = Kits.partOf(Kits.dir(c), "x");
        check(!part1.equals(part2) && part1.isFile() && part2.isFile(), "each writer its own part file");
        part1.delete(); part2.delete();
        File target = new File(Kits.dir(c), "replaced.tsv");
        Kits.replace(target, "one".getBytes(StandardCharsets.UTF_8));
        Kits.replace(target, "two".getBytes(StandardCharsets.UTF_8));
        String[] left = Kits.dir(c).list((dd, n) -> n.endsWith(".part"));
        check(new String(Files.readAllBytes(target.toPath()), StandardCharsets.UTF_8).equals("two") && left != null && left.length == 0, "replaced, no part file left");
        File whole = Kits.kit(c, ID);
        check(Kits.matches(whole, sha(Files.readAllBytes(whole.toPath()))), "a whole kit passes");
        File cut = new File(root, "cut.zip");
        Files.write(cut.toPath(), Arrays.copyOf(Files.readAllBytes(whole.toPath()), (int) whole.length() - 10));
        check(!Kits.matches(cut, sha(Files.readAllBytes(whole.toPath()))) && !Kits.matches(new File(root, "none.zip"), "0"), "a cut kit or no file does not");

        // the kit a build took is pinned: a newer manifest meanwhile changes nothing for that build (the packer, the readers, the pack's record) or the cache
        Context.baked = good.getBytes(StandardCharsets.UTF_8);
        new File(Kits.dir(c), Kits.FETCHED).delete();
        Kits.pin(c, Kits.manifest(c).get(ID));
        Files.write(new File(Kits.dir(c), Kits.FETCHED).toPath(), manifest("0.1.10", row(ID, 7, fixed)).getBytes(StandardCharsets.UTF_8));
        check(Kits.manifest(c).get(ID).version.equals("1.7.0") && Arrays.equals(Files.readAllBytes(Kits.kit(c, ID).toPath()), kit), "the pinned kit, not the newer manifest's");
        File pinPack = new File(root, "pinpack");
        pinPack.mkdirs();
        Kits.keep(c, ID, pinPack);
        check(Kits.keptVersion(pinPack).equals("1.1.0"), "the pack records the kit the build took");
        Kits.prune(c);
        check(Kits.kit(c, ID) != null && Kits.cached(c, Kits.pinned(c, ID)).isFile(), "the pinned kit survives pruning");
        File oldPin = new File(Kits.dir(c), "pin-" + OTHER + ".tsv");
        Files.write(oldPin.toPath(), manifest("0.1.9", row(OTHER, 1, other)).getBytes(StandardCharsets.UTF_8));
        check(Kits.pinned(c, OTHER) == null, "another app version's pin counts for nothing");
        Kits.prune(c);
        check(!oldPin.exists(), "and goes at the next prune");
        new File(Kits.dir(c), Kits.FETCHED).delete();
        new File(Kits.dir(c), "pin-" + ID + ".tsv").delete();

        // after an app update: kits no manifest of this version names go, this version's stay
        File stray = new File(Kits.dir(c), "f".repeat(64) + ".zip");
        Files.write(stray.toPath(), fixed);
        check(Kits.prune(c) >= 1 && !stray.exists() && Kits.kit(c, ID) != null, "an earlier version's kit goes, this one's stays");

        // more bytes than the manifest's size are an error, not a kit
        check(refused(() -> Kits.copy(new ByteArrayInputStream(new byte[100]), new ByteArrayOutputStream(), 99, null), "more bytes"), "the size limit");

        // Settings' Build kits dialog reads a run's Tally: the wanted kits on the phone and their bytes, the kit downloading now, each change told
        int[] told = {0};
        Kits.Tally run = new Kits.Tally() { @Override protected void changed() { told[0]++; } };
        check(run.permille() == 0 && run.end == null, "nothing planned yet");
        run.plan(new long[] {1, 3, 1000, 4000});
        check(run.have == 1 && run.of == 3 && run.bytes() == 1000 && run.permille() == 250 && told[0] == 1, "the plan: 1 of 3 kits, their bytes");
        run.now = ID;
        run.at(500, 2000);
        check(run.bytes() == 1500 && run.permille() == 375 && told[0] == 2, "a kit downloading counts its bytes so far");
        run.got(2000);
        check(run.have == 2 && run.bytes() == 3000 && run.part == 0 && run.now == null && told[0] == 3, "a kit that came");
        run.now = OTHER;
        run.at(300, 1000);
        run.missed();
        check(run.failed == 1 && run.have == 2 && run.bytes() == 3000 && run.now == null, "a kit that failed counts no bytes");
        run.end(Kits.Tally.End.FAILED);
        check(run.end == Kits.Tally.End.FAILED && run.permille() == 750 && told[0] == 6, "the end, told");
        // Cancel stops the copy at once (download() then deletes its part file); a build's progress never stops one
        Kits.Tally stopped = new Kits.Tally();
        stopped.stop = true;
        check(refused(() -> Kits.copy(new ByteArrayInputStream(kit), new ByteArrayOutputStream(), kit.length, stopped), "stopped"), "a stopped copy ends");
        Kits.Progress build = (n, all) -> {};
        check(Kits.copy(new ByteArrayInputStream(kit), new ByteArrayOutputStream(), kit.length, build).equals(sha(kit)), "a build's copy goes to its end");
        System.out.println("ok");
    }
}
// PEANUTS end
