import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from gxcap.models import Rect, WindowInfo, parse_rect_arg, parse_xyxy_arg


class TestRect(unittest.TestCase):
    def test_xywh_and_xyxy(self):
        r = Rect(10, 20, 100, 50)
        self.assertEqual(r.to_xywh(), (10, 20, 100, 50))
        self.assertEqual(r.to_xyxy(), (10, 20, 110, 70))
        self.assertEqual((r.x2, r.y2), (110, 70))
        self.assertEqual(r.center, (60, 45))

    def test_negative_size_normalized(self):
        r = Rect(100, 100, -30, -20)
        self.assertEqual(r.to_xywh(), (70, 80, 30, 20))

    def test_contains(self):
        r = Rect(0, 0, 10, 10)
        self.assertTrue(r.contains(0, 0))
        self.assertTrue(r.contains(9, 9))
        self.assertFalse(r.contains(10, 10))
        self.assertFalse(r.contains(-1, 5))

    def test_intersect(self):
        a = Rect(0, 0, 10, 10)
        b = Rect(5, 5, 10, 10)
        self.assertEqual(a.intersect(b), Rect(5, 5, 5, 5))
        self.assertIsNone(a.intersect(Rect(20, 20, 5, 5)))

    def test_offset_and_relative(self):
        base = Rect(100, 200, 800, 600)
        rel = Rect(10, 20, 100, 50)
        absolute = rel.offset(base.x, base.y)
        self.assertEqual(absolute, Rect(110, 220, 100, 50))
        self.assertEqual(absolute.relative_to(base), rel)

    def test_from_xyxy(self):
        self.assertEqual(Rect.from_xyxy(5, 6, 15, 26), Rect(5, 6, 10, 20))


class TestParseRect(unittest.TestCase):
    def test_xywh(self):
        self.assertEqual(parse_rect_arg("1,2,300,400"), Rect(1, 2, 300, 400))
        self.assertEqual(parse_rect_arg(" 1, 2 , 300 , 400 "), Rect(1, 2, 300, 400))

    def test_negative_origin(self):
        self.assertEqual(parse_rect_arg("-1920,0,1920,1080"), Rect(-1920, 0, 1920, 1080))

    def test_imagemagick_style(self):
        self.assertEqual(parse_rect_arg("800x600+10+20"), Rect(10, 20, 800, 600))

    def test_invalid(self):
        for bad in ("1,2,3", "a,b,c,d", "1,2,0,4", "1,2,-5,4"):
            with self.assertRaises(ValueError):
                parse_rect_arg(bad)

    def test_xyxy(self):
        self.assertEqual(parse_xyxy_arg("0,0,10,20"), Rect(0, 0, 10, 20))


class TestWindowInfoMatch(unittest.TestCase):
    def setUp(self):
        self.w = WindowInfo(
            id="123", title="Untitled - Notepad", rect=Rect(0, 0, 800, 600),
            pid=42, process_name="notepad.exe",
        )

    def test_match_by_name(self):
        self.assertTrue(self.w.matches(name="notepad"))
        self.assertTrue(self.w.matches(name="UNTITLED"))
        self.assertFalse(self.w.matches(name="chrome"))

    def test_match_by_pid_and_id(self):
        self.assertTrue(self.w.matches(pid=42))
        self.assertFalse(self.w.matches(pid=43))
        self.assertTrue(self.w.matches(wid="123"))
        self.assertFalse(self.w.matches(wid="999"))

    def test_combined(self):
        self.assertTrue(self.w.matches(name="notepad", pid=42))
        self.assertFalse(self.w.matches(name="notepad", pid=43))

    def test_to_dict(self):
        d = self.w.to_dict()
        self.assertEqual(d["rect"], {"x": 0, "y": 0, "w": 800, "h": 600})
        self.assertEqual(d["pid"], 42)


if __name__ == "__main__":
    unittest.main()
