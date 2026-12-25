import sys, tempfile, unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent.parent / "tools"))
import check_skills as cs

class T(unittest.TestCase):
    def test_css_spacing(self):
        e=[]; cs.check_css_text("x", ".a{margin:7px;border-radius:24px}", e)
        self.assertEqual(len(e),2)
    def test_css_ok(self):
        e=[]; cs.check_css_text("x", ".a{margin:8px;padding:16px;border-radius:8px}", e)
        self.assertEqual(e,[])
    def test_fluoro(self):
        e=[]; cs.check_css_text("x", ".a{background:linear-gradient(#0f0,#00ff)}", e)
        self.assertTrue(e)
    def test_local_path_regex(self):
        self.assertTrue(cs.LOCAL_PATH.search("~/workspace/foo"))
        self.assertFalse(cs.LOCAL_PATH.search("skills/foo/SKILL.md"))
if __name__=="__main__": unittest.main()
