"""Exercise the launch and pack-service profile cache across a same-version APK update, with the pairs made from tools.zip (ProfilePairs)."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import zipfile


ROOT = Path(__file__).resolve().parents[2]


@unittest.skipUnless(shutil.which('javac') and shutil.which('java'), 'JDK required')
class GenericProfileInstall(unittest.TestCase):
    def test_install_update_and_modded_pack(self):
        sources = {
            'android/content/pm/PackageManager.java': '''package android.content.pm;
public class PackageManager {
    public static class NameNotFoundException extends Exception {}
    public long lastUpdateTime = 1700000000123L;
    public PackageManager getPackageInfo(String pkg, int flags) throws NameNotFoundException { return this; }
}''',
            'android/content/Context.java': '''package android.content;
import android.content.pm.PackageManager;
import android.content.res.AssetFileDescriptor;
import java.io.*;
import java.nio.file.*;
public class Context {
    public int opens, fds;
    public byte[] profile = {1}, seed = {2}, programs = {7};
    public byte[] tools;   // pack/tools.zip
    public boolean stored = true;   // whether the APK stores it, so openFd can give its range
    public final PackageManager pm = new PackageManager();
    public PackageManager getPackageManager() { return pm; }
    public String getPackageName() { return "test"; }
    public File getFilesDir() { return new File("private"); }
    public Context getAssets() { return this; }
    public Context getApplicationContext() { return this; }
    public InputStream open(String path) throws IOException {
        opens++;
        if (path.equals("pack/tools.zip")) {
            if (tools == null) throw new FileNotFoundException(path);
            return new ByteArrayInputStream(tools);
        }
        byte[] bytes = path.endsWith(".seed") ? seed : path.endsWith(".programs") ? programs : profile;
        if (bytes == null) throw new FileNotFoundException(path);
        return new ByteArrayInputStream(bytes);
    }
    public AssetFileDescriptor openFd(String path) throws IOException {
        fds++;
        if (!path.equals("pack/tools.zip") || tools == null || !stored) throw new FileNotFoundException(path);
        File apk = new File("apk");
        byte[] before = new byte[1234];
        Files.write(apk.toPath(), before);
        Files.write(apk.toPath(), tools, StandardOpenOption.APPEND);
        return new AssetFileDescriptor(apk, before.length, tools.length);
    }
}''',
            'android/content/res/AssetFileDescriptor.java': '''package android.content.res;
import java.io.*;
public class AssetFileDescriptor implements Closeable {
    private final File file; private final long start, length;
    public AssetFileDescriptor(File file, long start, long length) { this.file = file; this.start = start; this.length = length; }
    public long getStartOffset() { return start; }
    public long getLength() { return length; }
    public FileInputStream createInputStream() throws IOException { return new FileInputStream(file); }
    public void close() {}
}''',
            'dev/nxnative/android/BuildConfig.java': '''package dev.nxnative.android;
public class BuildConfig { public static boolean NX_GENERIC_HOST = true; public static String NX_KITS = "bundled", VERSION_NAME = "0.1.10", NX_KITS_KEY = ""; public static boolean NX_MOD_KITS = true; }''',
            'Check.java': '''import android.content.Context;
import dev.peanuts.build.GenericProfile;
import dev.nxnative.android.BuildConfig;
import java.nio.file.*;
import java.util.Arrays;
import java.util.List;

public class Check {
    static Path file(String env) { return Path.of(env.split("=", 2)[1]); }
    public static void main(String[] args) throws Exception {
        Context c = new Context();
        c.tools = Files.readAllBytes(Path.of("tools.zip"));
        byte[] pairs = Files.readAllBytes(Path.of("expected.pairs"));
        List<String> initial = GenericProfile.envLines(c, "title");
        assert Files.readAllBytes(file(initial.get(0)))[0] == 1;
        assert Files.readAllBytes(file(initial.get(1)))[0] == 2;
        assert Arrays.equals(Files.readAllBytes(file(initial.get(2))), pairs) && initial.get(2).startsWith("DM_PROFILE_PAIRS=");
        assert Files.readAllBytes(file(initial.get(3)))[0] == 7 && initial.get(3).startsWith("DM_PROFILE_PROGRAMS=");
        // the pairs are made once per installed APK, as the assets are copied once
        assert GenericProfile.envLines(c, "title").equals(initial) && c.opens == 3 && c.fds == 1;
        // a game whose profile has no pairs: an empty file, so no list
        assert GenericProfile.envLines(c, "other").get(2).equals("DM_PROFILE_PAIRS=");

        c.pm.lastUpdateTime++;
        c.profile[0] = 3;
        c.seed = null;
        c.programs = null;
        c.stored = false;   // an APK that compressed tools.zip: read from its start
        List<String> updated = GenericProfile.envLines(c, "title");
        assert Files.readAllBytes(file(updated.get(0)))[0] == 3;
        assert updated.get(1).equals("DM_PROFILE_SEED=");
        assert Arrays.equals(Files.readAllBytes(file(updated.get(2))), pairs);
        assert updated.get(3).equals("DM_PROFILE_PROGRAMS=");
        c.pm.lastUpdateTime++;
        c.tools = null;   // an APK without the packer's tools (-PnxPackEngine=fake): no list
        assert GenericProfile.envLines(c, "title").get(2).equals("DM_PROFILE_PAIRS=");
        c.tools = Files.readAllBytes(Path.of("tools.zip"));
        c.stored = true;

        Path pack = Files.createDirectory(Path.of("mod"));
        Path override = pack.resolve("profile.bin");
        Files.write(override, new byte[]{4});
        Path mod = file(GenericProfile.envLines(c, "title", pack.toFile()).get(0));
        assert Files.readAllBytes(mod)[0] == 4 && !mod.equals(file(updated.get(0)));
        Files.write(override, new byte[]{5});
        GenericProfile.envLines(c, "title", pack.toFile());
        assert Files.readAllBytes(mod)[0] == 5;
        // a pack a remote APK built keeps its build kit's play files (<pack>/kit/): those, not the APK's; a mod's own profile.bin still comes first
        Path built = Files.createDirectories(Path.of("built/kit"));
        Files.write(built.resolve("profile.bin"), new byte[]{8});
        Files.write(built.resolve("pairs.bin"), new byte[16]);
        List<String> kit = GenericProfile.envLines(c, "title", built.getParent().toFile());
        assert file(kit.get(0)).equals(built.resolve("profile.bin")) && kit.get(1).equals("DM_PROFILE_SEED=") && kit.get(3).equals("DM_PROFILE_PROGRAMS=") : kit;
        Files.write(built.getParent().resolve("profile.bin"), new byte[]{9});
        assert Files.readAllBytes(file(GenericProfile.envLines(c, "title", built.getParent().toFile()).get(0)))[0] == 9;
        BuildConfig.NX_GENERIC_HOST = false;
        assert GenericProfile.envLines(c, "title", pack.toFile()).isEmpty();
    }
}''',
        }
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            for name, code in sources.items():
                path = work / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(code)
            with zipfile.ZipFile(work / 'tools.zip', 'w', zipfile.ZIP_DEFLATED) as z:
                z.writestr('dm/games/other/game.tsv', 'name\tAnother game\n')
                z.writestr('dm/games/title/game.tsv', 'name\tA game\n')
                z.writestr('dm/games/title/pso_pairs.tsv', '00000000000000bb\t00000000000000aa\n')
                z.writestr('dm/games/title/shader_pairs.tsv', '# vertex\tpixel\n00000000000000aa\t00000000000000bb\n')
            (work / 'expected.pairs').write_bytes(bytes.fromhex('00000000000000aa00000000000000bb' '00000000000000bb00000000000000aa'))
            build = ROOT / 'android/app/src/main/java/dev/peanuts/build'
            subprocess.run(['javac', '-d', '.', *sources, *(build / n for n in ('GenericProfile.java', 'ProfilePairs.java', 'Kits.java', 'ModKits.java', 'BuildListener.java', 'BuildLogBundle.java', 'BuildLog.java')),
                            *(build.parent / 'mods' / n for n in ('ModPort.java', 'PortInstall.java', 'ModStore.java', 'Bflan.java', 'Bflyt.java', 'Bntx.java', 'Msbt.java', 'Sarc.java'))], cwd=work, check=True)
            subprocess.run(['java', '-ea', 'Check'], cwd=work, check=True)
