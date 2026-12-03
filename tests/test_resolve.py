import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from gxcap.models import Rect, ScreenInfo, WindowInfo
from gxcap.platform import WindowBackend
from gxcap.screen import resolve_target_rect, resolve_window


class FakeBackend(WindowBackend):
    name = "fake"

    def __init__(self, windows):
        self._windows = windows

    def list_windows(self, *, include_invisible=False):
        return self._windows

    def screen_info(self):
        return ScreenInfo(width=1920, height=1080, bounds=Rect(0, 0, 1920, 1080))


class TestResolve(unittest.TestCase):
    def setUp(self):
        self.w1 = WindowInfo(
            id="1", title="Chrome", rect=Rect(100, 50, 800, 600),
            pid=10, process_name="chrome",
        )
        self.w2 = WindowInfo(
            id="2", title="Notepad", rect=Rect(200, 100, 400, 300),
            pid=20, process_name="notepad",
        )
        self.backend = FakeBackend([self.w1, self.w2])

    def test_resolve_window_by_name(self):
        w = resolve_window(self.backend, name="note")
        self.assertEqual(w.id, "2")

    def test_resolve_window_missing(self):
        with self.assertRaises(RuntimeError):
            resolve_window(self.backend, name="nonexistent")

    def test_resolve_window_prefers_largest(self):
        dup = WindowInfo(id="3", title="Chrome secondary", rect=Rect(0, 0, 100, 100), pid=11)
        backend = FakeBackend([dup, self.w1])
        w = resolve_window(backend, name="chrome")
        self.assertEqual(w.id, "1")  # 800x600 > 100x100

    def test_target_fullscreen(self):
        rect, source, w = resolve_target_rect(self.backend)
        self.assertEqual(rect, Rect(0, 0, 1920, 1080))
        self.assertEqual(source, "fullscreen")
        self.assertIsNone(w)

    def test_target_by_window(self):
        rect, source, w = resolve_target_rect(self.backend, name="chrome")
        self.assertEqual(rect, Rect(100, 50, 800, 600))
        self.assertEqual(source, "window")
        self.assertEqual(w.id, "1")

    def test_target_relative(self):
        rect, source, w = resolve_target_rect(
            self.backend, name="chrome", rel=Rect(10, 20, 100, 50))
        self.assertEqual(rect, Rect(110, 70, 100, 50))
        self.assertEqual(source, "window-relative")

    def test_target_absolute(self):
        rect, source, w = resolve_target_rect(self.backend, rect=Rect(5, 6, 7, 8))
        self.assertEqual(rect, Rect(5, 6, 7, 8))
        self.assertEqual(source, "rect")
        self.assertIsNone(w)

    def test_relative_requires_window(self):
        with self.assertRaises(RuntimeError):
            resolve_target_rect(self.backend, rel=Rect(0, 0, 10, 10))

    def test_rect_overrides_window(self):
        rect, source, w = resolve_target_rect(
            self.backend, name="chrome", rect=Rect(1, 2, 3, 4))
        self.assertEqual(rect, Rect(1, 2, 3, 4))
        self.assertEqual(source, "rect")
        self.assertEqual(w.id, "1")  # 窗口仍作为上下文返回


if __name__ == "__main__":
    unittest.main()
