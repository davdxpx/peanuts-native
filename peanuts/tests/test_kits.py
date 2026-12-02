"""Build kits (peanuts/docs/BUILD-KITS.md): a remote APK downloads each game's tables when it builds the game.

The pure part runs on the JVM (android/app/src/jvmtest/java/dev/peanuts/build/KitsJvmTest.java, with stand-ins for Context and BuildConfig): the manifest,
a kit file, the cache, placing a kit and the pairs kept in the pack. The source checks say that build.gradle, the build, the packer and the build card keep to
the design; skipped parts need a JDK."""
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
APP = REPO / 'android/app'
BUILD = APP / 'src/main/java/dev/peanuts/build'

STUBS = {
    'android/content/Context.java': '''package android.content;
import java.io.*;
public class Context {
    public static byte[] baked, bakedHistory;
    public File files;
    public File getFilesDir() { return files; }
    public Context getAssets() { return this; }
    public Context getApplicationContext() { return this; }
    public InputStream open(String path) throws IOException {
        if (path.equals("kits/manifest.tsv") && baked != null) return new ByteArrayInputStream(baked);
        if (path.equals("kits/history.tsv") && bakedHistory != null) return new ByteArrayInputStream(bakedHistory);
        throw new FileNotFoundException(path);
    }
}''',
    'dev/nxnative/android/BuildConfig.java': '''package dev.nxnative.android;
public final class BuildConfig { public static final String NX_KITS = "remote", VERSION_NAME = "0.1.10", NX_KITS_KEY = ""; public static final boolean NX_MOD_KITS = true; }''',
}


def read(p):
    return Path(p).read_text(encoding='utf-8')


@unittest.skipUnless(shutil.which('javac') and shutil.which('java'), 'no JDK')
class KitsJvm(unittest.TestCase):
    def test_kits(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            for name, code in STUBS.items():
                (d / 'src' / name).parent.mkdir(parents=True, exist_ok=True)
                (d / 'src' / name).write_text(code)
            src = [d / 'src' / n for n in STUBS] + [BUILD / n for n in ('Kits.java', 'ModKits.java', 'KitNotes.java', 'BuildListener.java', 'BuildLogBundle.java', 'BuildLog.java', 'ProfilePairs.java')]
            src += [BUILD.parent / 'mods' / n for n in ('ModPort.java', 'PortInstall.java', 'ModStore.java', 'Bflan.java', 'Bflyt.java', 'Bntx.java', 'Msbt.java', 'Sarc.java')]
            src.append(APP / 'src/jvmtest/java/dev/peanuts/build/KitsJvmTest.java')
            c = subprocess.run(['javac', '-encoding', 'UTF-8', '-d', str(d / 'classes')] + [str(s) for s in src], capture_output=True, text=True)
            self.assertEqual(c.returncode, 0, c.stderr)
            r = subprocess.run(['java', '-cp', str(d / 'classes'), 'dev.peanuts.build.KitsJvmTest'], capture_output=True, text=True, timeout=120, cwd=d)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(r.stdout.strip(), 'ok')


class Wiring(unittest.TestCase):
    def test_gradle(self):
        g = read(APP / 'build.gradle')
        self.assertIn("def nxKits = providers.gradleProperty('nxKits').getOrElse('bundled')", g, 'every build bundles the tables unless it asks for remote: no APK ships before its kits are published')
        self.assertIn('''nxGames.each { include nxKits == 'remote' ? "dm/games/$it/game.tsv" : "dm/games/$it/**" }''', g, 'a remote tools.zip keeps game.tsv for PackCheck')
        self.assertIn("include 'dm/games/*/patches.py'", g, 'and every patches.py: patch_nso.py loads them all')
        self.assertIn("tasks.register('nxKits')", g)
        self.assertIn("new File(baked, 'manifest.tsv').text = manifest", g, 'the manifest the remote APK carries')
        self.assertIn("buildConfigField 'String', 'NX_KITS_KEY'", g, "a remote APK carries the releases' public key")
        self.assertIn("-PnxKits=remote needs the releases' signing key", g, 'and is not built without it')
        self.assertIn("|| rel.endsWith('.py') }", g, 'no code in a kit')

    def test_nothing_before_the_player_allows_it(self):
        a = read(BUILD / 'KitsAhead.java')
        self.assertEqual(a.count('Kits.allowed(c)'), 3, 'the daily check, a check now and the check at the start wait for the yes')
        self.assertIn('if (!allowed(c))', read(BUILD / 'Kits.java'))
        lib = read(APP / 'src/main/java/dev/peanuts/ui/Library.java')
        self.assertIn('"Allow build kit downloads"', lib, 'the build card asks')
        self.assertIn('Download build kits', read(APP / 'src/main/java/dev/peanuts/ui/KitsUi.java'), 'and Settings has the switch')

    def test_build_gets_the_kit_first(self):
        s = read(BUILD / 'BuildService.java')
        self.assertLess(s.index('stepKit(r);'), s.index('File dump = stepImport(r);'), 'the kit before the import: a missing one stops in seconds')
        self.assertIn('Kits.keep(this, r.titleId, pack)', s)
        p = read(APP / 'src/ondevice/java/dev/nxnative/android/PackService.java')
        self.assertIn('if (dev.peanuts.build.Kits.remote()) dev.peanuts.build.Kits.place(this, PackNative.repo(), j.titleId());', p)
        for f in ('Prepare.java', 'RuntimeShaders.java'):
            self.assertNotIn('getAssets().open("pack/tools.zip")', read(BUILD / f), f + ' reads the tables through Kits.tables')

    def test_card_and_settings(self):
        lib = read(APP / 'src/main/java/dev/peanuts/ui/Library.java')
        self.assertIn('case BuildListener.NO_KIT:', lib)
        self.assertIn('"Use a kit file…"', lib)
        self.assertIn('if (KitImportUi.result(a, request, result, data)) return true;', read(APP / 'src/main/java/dev/peanuts/ui/LibrarySettings.java'))
        self.assertIn('r("Build kits", "kit")', read(APP / 'src/main/java/dev/peanuts/ui/SettingsSections.java'))
        self.assertIn('dev.peanuts.build.KitsAhead', read(APP / 'src/main/AndroidManifest.xml'))
        k = read(BUILD / 'Kits.java')
        self.assertIn('static final String BASE = "https://github.com/igawa6/peanuts-native/releases/download/kits/";', k, 'only the app\'s own releases')
        self.assertNotIn('import android.util', k, 'Kits runs on a plain JVM in this test')

    def test_no_dead_end_after_the_notification(self):
        """The stop's notification opens the Builds page: a missing kit offers the yes there too, not a Retry that stops again (#1377)"""
        ui = APP / 'src/main/java/dev/peanuts/ui'
        lib, page = read(ui / 'Library.java'), read(ui / 'BuildsPage.java')
        self.assertIn('View[] k = kitButtons(a, () -> resumeBuild(t), t.titleId);', lib, 'the build card')
        case = page[page.index('case BuildListener.NO_KIT:'):]
        self.assertIn('Library.kitButtons(a, () -> lib.resumeBuild(t), t.titleId)', case[:case.index('break;')], "the Builds page and the game's Build area")
        helper = lib[lib.index('static View[] kitButtons('):]
        helper = helper[:helper.index('\n    }\n')]
        self.assertIn('Kits.allow(a, true)', helper[helper.index('"Allow build kit downloads"'):], 'the button allows downloads')
        self.assertIn('resume.run();', helper[helper.index('Kits.allow(a, true)'):], 'and then the build goes on')
        self.assertIn('Tap Allow build kit downloads', read(BUILD / 'Kits.java'), 'the message names the button')

    def test_download_dialog(self):
        """Settings › App › Build kits: a choice that downloads shows the real download in a dialog; the job and the player share one run; a build's download is as it was"""
        a, ui, k = read(BUILD / 'KitsAhead.java'), read(APP / 'src/main/java/dev/peanuts/ui/KitsUi.java'), read(BUILD / 'Kits.java')
        go = a[a.index('private static synchronized Kits.Tally go('):]
        self.assertIn('if (worker != null) return run;', go[:go.index('worker = new Thread(')], 'never two runs at once')
        self.assertIn('go(this, p.getJobId(), false, () -> jobFinished(p, false));', a, 'a job joins the run going on and ends with it')
        self.assertIn('by == p.getJobId()) run.stop = true;', a, "a job's stop never stops the player's run")
        self.assertIn('return mobile || mayDownload(app);', a, 'the Wi-Fi rule before each kit, also for the player')
        self.assertIn('if (!PeanutsPrefs.kitsAhead(a).equals("build")) download(a, after[0]); }', ui, 'Download build kits turned on')
        self.assertIn('if (v.getTag().equals("build")) KitsAhead.stop(a); else download(a, after[0]);', ui, 'For my games or For all games; Only when I build shows none')
        self.assertIn('if (on) download(a, after[0]);', ui, 'Use mobile data turned on')
        self.assertIn('KitsAhead.now(a); download(a, after[0]);', ui, 'Check now')
        self.assertIn('if (KitsAhead.running()) progress(a, after[0]);', ui, 'Build kits opened again while it runs shows it')
        self.assertIn('default boolean stopped() { return false; }', k, "a build's download never stops for the dialog's Cancel")
        self.assertNotIn('Tally', k[k.index('public static File fetch('):k.index('/** Games whose last fetch took')], "fetch (a build's kit) is as it was")
        self.assertIn('ahead(c, titleIds, log, new Tally()); }', k, 'Build all fetches its queue as before')
        self.assertIn('Kits.ahead(this, ids, line -> Log.i(TAG, line));', read(BUILD / 'BuildService.java'))
        self.assertIn('t.stop || Thread.currentThread().isInterrupted()', k, "a build's Cancel still stops its fetch of the queue's kits")
        dl = k[k.index('private static void download('):k.index('/** An https GET')]
        self.assertIn('part.delete();', dl[dl.index('catch (IOException e)'):], 'a stopped download leaves no part file, and only a checked one becomes a kit')
        s = read(APP / 'src/main/java/dev/peanuts/ui/SmallerApp.java')
        yes = s[s.index('setPositiveButton('):s.index('setNegativeButton(')]
        self.assertIn('KitsAhead.now(a); KitsUi.download(a, null); }', yes, '"Your games stay as they are" › Download for my games shows the download')
        for p in (APP / 'src/main/java/dev/peanuts').rglob('*.java'):   # a player's tap that starts kit downloads shows them; the daily check and a library scan (KitsAhead) do not
            if p.name in ('KitsUi.java', 'KitsAhead.java'): continue
            for line in read(p).splitlines():
                if 'KitsAhead.now(' in line: self.assertIn('KitsUi.download(', line, f'{p.name}: {line.strip()}')

    def test_player_words(self):
        """UI-RULES: no separator glyphs, no dashes, no emoji in what the kits code shows"""
        for f in (BUILD / 'Kits.java', APP / 'src/main/java/dev/peanuts/ui/KitsUi.java', APP / 'src/main/java/dev/peanuts/ui/KitImportUi.java'):
            for text in re.findall(r'"([^"\\]*(?:\\.[^"\\]*)*)"', read(f)):
                self.assertNotRegex(text, '[·•–—]', f.name + ': ' + text)


if __name__ == '__main__':
    unittest.main()
