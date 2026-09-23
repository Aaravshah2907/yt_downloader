import importlib.util
import os
import unittest
from unittest.mock import patch


MODULE_PATH = os.path.join(os.path.dirname(__file__), "Songs.Downloader.Youtube.py")
SPEC = importlib.util.spec_from_file_location("yt_downloader_script", MODULE_PATH)
SCRIPT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SCRIPT)


class MainFlowIntegrationTests(unittest.TestCase):
    def test_main_routes_to_list_history(self):
        args = type("Args", (), {
            "audio": False, "video": False, "playlist": False,
            "quality": None, "po_token": None, "dry_run": False,
            "quiet": False, "verbose": False,
            "delete": False, "list_history": True, "prune_history": False,
            "del_id": None, "del_url": None, "del_path": None, "url": None,
        })()
        with patch.object(SCRIPT, "parse_args", return_value=args), \
             patch.object(SCRIPT, "list_history") as list_mock:
            SCRIPT.main()
            list_mock.assert_called_once()

    def test_main_routes_to_prune_with_dry_run(self):
        args = type("Args", (), {
            "audio": False, "video": False, "playlist": False,
            "quality": None, "po_token": None, "dry_run": True,
            "quiet": False, "verbose": False,
            "delete": False, "list_history": False, "prune_history": True,
            "del_id": None, "del_url": None, "del_path": None, "url": None,
        })()
        with patch.object(SCRIPT, "parse_args", return_value=args), \
             patch.object(SCRIPT, "prune_history") as prune_mock:
            SCRIPT.main()
            prune_mock.assert_called_once_with(args)

    def test_main_download_passes_user_token_and_verbosity(self):
        args = type("Args", (), {
            "audio": True, "video": False, "playlist": False,
            "quality": "720", "po_token": "abc", "dry_run": False,
            "quiet": False, "verbose": True,
            "delete": False, "list_history": False, "prune_history": False,
            "del_id": None, "del_url": None, "del_path": None,
            "url": "https://www.youtube.com/watch?v=jNQXAC9IVRw",
        })()
        captured = {}
        with patch.object(SCRIPT, "parse_args", return_value=args), \
             patch.object(SCRIPT, "fetch_android_po_token") as po_mock, \
             patch.object(SCRIPT, "download_youtube", side_effect=lambda u, m, o: captured.update({"url": u, "media": m, "opts": o})):
            SCRIPT.main()
            po_mock.assert_not_called()
        self.assertEqual(captured["url"], args.url)
        self.assertEqual(captured["media"], "2")
        self.assertEqual(captured["opts"]["quality"], "720p")
        self.assertEqual(captured["opts"]["po_token"], "web.gvs+abc")
        self.assertEqual(captured["opts"]["verbosity"], SCRIPT.VERBOSITY_VERBOSE)

    def test_main_download_playlist_video_flag(self):
        args = type("Args", (), {
            "audio": False, "video": True, "playlist": True,
            "quality": "1080", "po_token": None, "dry_run": False,
            "quiet": False, "verbose": False,
            "delete": False, "list_history": False, "prune_history": False,
            "del_id": None, "del_url": None, "del_path": None,
            "url": "https://www.youtube.com/playlist?list=PL123",
        })()
        captured = {}
        with patch.object(SCRIPT, "parse_args", return_value=args), \
             patch.object(SCRIPT, "download_youtube", side_effect=lambda u, m, o: captured.update({"url": u, "media": m, "opts": o})):
            SCRIPT.main()
        self.assertEqual(captured["url"], args.url)
        self.assertEqual(captured["media"], "3")
        self.assertEqual(captured["opts"]["quality"], "1080p")


if __name__ == "__main__":
    unittest.main()
