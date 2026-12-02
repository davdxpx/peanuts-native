"""Android's Clear storage and backup for this app, against the sources: Settings' Clear storage opens dev.peanuts.ui.ClearDataPage (the manifest's
manageSpaceActivity), which says what a clear deletes, with the sizes, before Android's own clear; players lost their saves and builds clearing the data to
get past a setup that did not go on after 0.1.10. The keys, the firmware and the remembered build job stay out of Android's backup and device transfer."""
import re
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
MAIN = REPO / 'android/app/src/main'
PAGE = MAIN / 'java/dev/peanuts/ui/ClearDataPage.java'


class Manifest(unittest.TestCase):
    def test_clear_storage_opens_the_page(self):
        m = (MAIN / 'AndroidManifest.xml').read_text(encoding='utf-8')
        app = m[m.index('<application'):m.index('>', m.index('<application'))]
        self.assertIn('android:manageSpaceActivity="dev.peanuts.ui.ClearDataPage"', app)
        self.assertIn('android:hasFragileUserData="true"', app, 'uninstalling asks whether to keep the data')
        self.assertIn('android:dataExtractionRules="@xml/data_extraction_rules"', app)
        page = re.search(r'<activity android:name="dev\.peanuts\.ui\.ClearDataPage"[^>]*/>', m)
        self.assertIsNotNone(page, 'the page is declared')
        self.assertIn('android:exported="false"', page.group(0), 'Settings runs as the system: no other app opens it')

    def test_backup_leaves_out_what_the_player_brought(self):
        rules = (MAIN / 'res/xml/data_extraction_rules.xml').read_text(encoding='utf-8')
        for part in ('cloud-backup', 'device-transfer'):
            block = rules[rules.index(f'<{part}>'):rules.index(f'</{part}>')]
            for path in ('keys', 'firmware', 'lsfg'):
                self.assertIn(f'<exclude domain="file" path="{path}" />', block, f'{part}: {path}')
            self.assertIn('<exclude domain="sharedpref" path="ondevice.xml" />', block, f'{part}: the build job, whose files a new install has not')
        self.assertNotIn('<include', rules, 'everything else as Android backs it up')


class Page(unittest.TestCase):
    def setUp(self):
        self.src = PAGE.read_text(encoding='utf-8')

    def test_says_what_goes_before_the_clear(self):
        for folder in ('"saves"', '"save-backups"', '"packs"', '"save"'):
            self.assertIn(folder, self.src)
        self.assertIn('am.clearApplicationUserData()', self.src, "Android's own clear, only after Delete all")
        self.assertEqual(self.src.count('clearApplicationUserData()'), 1)
        self.assertIn('.setPositiveButton("Delete all", (x, w) -> clear())', self.src)
        self.assertIn('no.requestFocus()', self.src, 'Cancel is the default, for a controller too')
        self.assertIn('finish()', self.src)

    def test_ui_rules(self):
        strings = ''.join(re.findall(r'"((?:[^"\\]|\\.)*)"', self.src))
        for bad in ('·', '•', ' - ', '–', '—', '!', '…', 'Loading'):
            self.assertNotIn(bad, strings)


if __name__ == '__main__':
    unittest.main()
