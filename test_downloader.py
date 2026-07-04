import importlib.util
import json
import os
import tempfile
import unittest
from unittest.mock import patch


MODULE_PATH = os.path.join(os.path.dirname(__file__), "Songs.Downloader.Youtube.py")
SPEC = importlib.util.spec_from_file_location("yt_downloader_script", MODULE_PATH)
SCRIPT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SCRIPT)


class DownloaderTests(unittest.TestCase):
    def test_extract_video_id_from_url(self):
        self.assertEqual(SCRIPT.extract_video_id_from_url("https://www.youtube.com/watch?v=jNQXAC9IVRw"), "jNQXAC9IVRw")
        self.assertEqual(SCRIPT.extract_video_id_from_url("https://youtu.be/jNQXAC9IVRw"), "jNQXAC9IVRw")
        self.assertEqual(SCRIPT.extract_video_id_from_url("https://www.youtube.com/shorts/jNQXAC9IVRw"), "jNQXAC9IVRw")

    def test_quality_and_token_normalization(self):
        self.assertEqual(SCRIPT.normalize_quality_choice("720"), "720p")
        self.assertEqual(SCRIPT.normalize_quality_choice("1080"), "1080p")
        self.assertEqual(SCRIPT.normalize_quality_choice("best"), "best")
        self.assertEqual(SCRIPT.normalize_po_token("abc"), "android.gvs+abc")
        self.assertEqual(SCRIPT.normalize_po_token("android.gvs+xyz"), "android.gvs+xyz")
        self.assertEqual(SCRIPT.get_download_archive_path("audio"), SCRIPT.ARCHIVE_TXT_AUDIO)
        self.assertEqual(SCRIPT.get_download_archive_path("video"), SCRIPT.ARCHIVE_TXT_VIDEO)

    def test_schema_migration_from_legacy_shape(self):
        legacy = {
            "abc123": {
                "title": "Sample",
                "file": "~/Downloads/a.mp3",
                "date_downloaded": "20240101"
            }
        }
        normalized = SCRIPT.normalize_history_schema(legacy)
        self.assertEqual(normalized["schema_version"], SCRIPT.HISTORY_SCHEMA_VERSION)
        self.assertIn("abc123", normalized["entries"])
        entry = normalized["entries"]["abc123"]
        self.assertEqual(entry["video_id"], "abc123")
        self.assertTrue(entry["primary_file"].endswith("Downloads/a.mp3"))
        self.assertEqual(entry["uploaded_at"], "20240101")

    def test_save_archive_is_atomic_and_loadable(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = os.path.join(tmp, "download_history.json")
            payload = {"entries": {"x": {"title": "T", "files": [], "primary_file": None}}}
            SCRIPT.save_archive(archive, payload)
            loaded = SCRIPT.load_archive(archive)
            self.assertEqual(loaded["schema_version"], SCRIPT.HISTORY_SCHEMA_VERSION)
            self.assertIn("x", loaded["entries"])

    def test_download_youtube_wires_po_token_into_extractor_args(self):
        with tempfile.TemporaryDirectory() as tmp:
            video_dir = os.path.join(tmp, "videos")
            audio_dir = os.path.join(tmp, "audio")
            archive_json = os.path.join(audio_dir, "download_history.json")
            archive_txt_audio = os.path.join(audio_dir, "archive_audio.txt")
            archive_txt_video = os.path.join(video_dir, "archive_video.txt")
            archive_txt_legacy = os.path.join(audio_dir, "archive.txt")

            captured = {}

            class DummyYDL:
                def __init__(self, opts):
                    captured["opts"] = opts

                def __enter__(self):
                    return self

                def __exit__(self, exc_type, exc, tb):
                    return False

                def download(self, _urls):
                    return 0

            with patch.object(SCRIPT, "VIDEO_DIR", video_dir), \
                 patch.object(SCRIPT, "AUDIO_DIR", audio_dir), \
                 patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_AUDIO", archive_txt_audio), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_VIDEO", archive_txt_video), \
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", archive_txt_legacy), \
                 patch.object(SCRIPT, "convert_remaining_files", lambda *_: None), \
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube(
                    "https://example.com/watch?v=123",
                    "1",
                    {"quality": "720", "po_token": "token123"},
                )

            self.assertIn("opts", captured)
            opts = captured["opts"]
            self.assertEqual(opts["extractor_args"]["youtube"]["po_token"], ["android.gvs+token123"])
            self.assertIn("height<=720", opts["format"])

    def test_prune_history_removes_stale_entries_and_updates_archive_txt(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive_json = os.path.join(tmp, "download_history.json")
            archive_txt_audio = os.path.join(tmp, "archive_audio.txt")
            archive_txt_video = os.path.join(tmp, "archive_video.txt")
            archive_txt_legacy = os.path.join(tmp, "archive.txt")
            keep_file = os.path.join(tmp, "keep.mp3")
            with open(keep_file, "w", encoding="utf-8") as f:
                f.write("ok")

            data = {
                "schema_version": SCRIPT.HISTORY_SCHEMA_VERSION,
                "entries": {
                    "keepid": {
                        "video_id": "keepid",
                        "title": "Keep",
                        "media_kind": "audio",
                        "files": [keep_file],
                        "primary_file": keep_file,
                    },
                    "dropid": {
                        "video_id": "dropid",
                        "title": "Drop",
                        "media_kind": "audio",
                        "files": [os.path.join(tmp, "missing.mp3")],
                        "primary_file": os.path.join(tmp, "missing.mp3"),
                    },
                },
            }
            SCRIPT.save_archive(archive_json, data)
            with open(archive_txt_audio, "w", encoding="utf-8") as f:
                f.write("youtube keepid\n")
                f.write("youtube dropid\n")
            with open(archive_txt_video, "w", encoding="utf-8") as f:
                f.write("youtube keepid\n")
                f.write("youtube dropid\n")
            with open(archive_txt_legacy, "w", encoding="utf-8") as f:
                f.write("youtube keepid\n")
                f.write("youtube dropid\n")

            args = type("Args", (), {"dry_run": False})()

            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_AUDIO", archive_txt_audio), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_VIDEO", archive_txt_video), \
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", archive_txt_legacy):
                SCRIPT.prune_history(args)

            after = SCRIPT.load_archive(archive_json)
            self.assertIn("keepid", after["entries"])
            self.assertNotIn("dropid", after["entries"])
            with open(archive_txt_audio, "r", encoding="utf-8") as f:
                txt = f.read()
            self.assertIn("keepid", txt)
            self.assertNotIn("dropid", txt)
            with open(archive_txt_video, "r", encoding="utf-8") as f:
                txt_video = f.read()
            self.assertIn("dropid", txt_video)

    def test_delete_dry_run_does_not_modify_files_or_history(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive_json = os.path.join(tmp, "download_history.json")
            archive_txt_audio = os.path.join(tmp, "archive_audio.txt")
            archive_txt_video = os.path.join(tmp, "archive_video.txt")
            archive_txt_legacy = os.path.join(tmp, "archive.txt")
            media_file = os.path.join(tmp, "sample.mp3")
            with open(media_file, "w", encoding="utf-8") as f:
                f.write("data")

            data = {
                "schema_version": SCRIPT.HISTORY_SCHEMA_VERSION,
                "entries": {
                    "vid1": {
                        "video_id": "vid1",
                        "title": "Dry",
                        "media_kind": "audio",
                        "files": [media_file],
                        "primary_file": media_file,
                    }
                },
            }
            SCRIPT.save_archive(archive_json, data)
            with open(archive_txt_audio, "w", encoding="utf-8") as f:
                f.write("youtube vid1\n")

            args = type("Args", (), {
                "del_id": "vid1",
                "del_url": None,
                "del_path": None,
                "dry_run": True,
            })()

            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_AUDIO", archive_txt_audio), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_VIDEO", archive_txt_video), \
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", archive_txt_legacy):
                SCRIPT.delete_entry(args)

            self.assertTrue(os.path.exists(media_file))
            after = SCRIPT.load_archive(archive_json)
            self.assertIn("vid1", after["entries"])
            with open(archive_txt_audio, "r", encoding="utf-8") as f:
                self.assertIn("vid1", f.read())


if __name__ == "__main__":
    unittest.main()
