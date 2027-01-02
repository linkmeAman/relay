import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_screenshots.py')
GALLERY = 'docs/screenshots/README.md'


class ScreenshotsTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for name in ('light_chats', 'dark_chats'):
            self.picture('chat', f'{name}_392x800')
        self.picture('chat', 'light_chats_360x640_text200')

    def picture(self, feature, name):
        folder = self.root / 'apps/mobile/test/features' / feature / 'presentation/goldens/screens'
        folder.mkdir(parents=True, exist_ok=True)
        (folder / f'{name}.png').write_bytes(b'')

    def run_checker(self, *args):
        return subprocess.run([sys.executable, str(SCRIPT), '--root', str(self.root), *args],
                              capture_output=True, text=True)

    def write(self):
        self.assertEqual(self.run_checker('--write').returncode, 0)
        return (self.root / GALLERY).read_text(encoding='utf-8')

    def test_missing_gallery_fails_and_write_repairs_it(self):
        self.assertEqual(self.run_checker().returncode, 1)
        text = self.write()
        self.assertEqual(self.run_checker().returncode, 0)
        self.assertLess(text.index('light_chats_392x800'), text.index('dark_chats_392x800'))
        self.assertNotIn('360x640', text)

    def test_new_page_and_removed_page_fail(self):
        self.write()
        self.picture('chat', 'light_new_page_392x800')
        self.assertEqual(self.run_checker().returncode, 1)
        self.write()
        for path in self.root.glob('**/light_chats_392x800.png'):
            path.unlink()
        self.assertEqual(self.run_checker().returncode, 1)

    def test_unknown_feature_and_looks_are_listed(self):
        self.picture('games', 'light_arena_392x800')
        self.picture('settings', 'pop_look_392x800')
        text = self.write()
        self.assertIn('## Games', text)
        self.assertIn('>Pop look<', text.replace('<br>', '>'))

    def test_odd_names_stay_valid_links(self):
        self.picture('chat', 'light_a&b #1_392x800')
        text = self.write()
        self.assertIn('light_a%26b%20%231_392x800.png', text)
        self.assertIn('A&amp;b #1, light', text)

    def test_no_features_gives_an_empty_gallery(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.root = Path(tmp)
            self.assertNotIn('<img', self.write())

    def test_every_picture_exists(self):
        text = self.write()
        for part in text.split('src="')[1:]:
            self.assertTrue((self.root / 'docs/screenshots' / part.split('"')[0]).resolve().is_file())


if __name__ == '__main__':
    unittest.main()
