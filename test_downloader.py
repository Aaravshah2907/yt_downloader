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
        self.assertEqual(SCRIPT.normalize_quality_choice("320"), "320k")
        self.assertEqual(SCRIPT.normalize_quality_choice("320k"), "320k")
        self.assertEqual(SCRIPT.normalize_quality_choice("192"), "192k")
        self.assertEqual(SCRIPT.normalize_quality_choice("192k"), "192k")
        self.assertEqual(SCRIPT.normalize_audio_quality_choice("320k"), "320")
        self.assertEqual(SCRIPT.normalize_audio_quality_choice("256k"), "256")
        self.assertEqual(SCRIPT.normalize_audio_quality_choice("192"), "192")
        self.assertEqual(SCRIPT.normalize_audio_quality_choice("128k"), "128")
        self.assertEqual(SCRIPT.normalize_audio_quality_choice("best"), "320")
        self.assertEqual(SCRIPT.normalize_audio_quality_choice(None), "320")
        self.assertEqual(SCRIPT.normalize_audio_quality_choice("1080p"), "320")
        self.assertEqual(SCRIPT.normalize_po_token("abc"), "web.gvs+abc")
        self.assertEqual(SCRIPT.normalize_po_token("android.gvs+xyz"), "android.gvs+xyz")
        self.assertEqual(SCRIPT.normalize_po_token("web.gvs+xyz"), "web.gvs+xyz")
        self.assertIsNone(SCRIPT.normalize_po_token("NA"))
        self.assertIsNone(SCRIPT.normalize_po_token("bad token"))
        self.assertEqual(SCRIPT.get_download_archive_path("audio"), SCRIPT.ARCHIVE_TXT_AUDIO)
        self.assertEqual(SCRIPT.get_download_archive_path("video"), SCRIPT.ARCHIVE_TXT_VIDEO)
        self.assertTrue(SCRIPT.is_media_path("/tmp/a.mp4"))
        self.assertFalse(SCRIPT.is_media_path("/tmp/a.jpg"))

    def test_is_channel_url(self):
        self.assertTrue(SCRIPT.is_channel_url("https://www.youtube.com/@Veritasium"))
        self.assertTrue(SCRIPT.is_channel_url("https://www.youtube.com/channel/UC123456789"))
        self.assertTrue(SCRIPT.is_channel_url("https://www.youtube.com/user/RickAstleyVEVO"))
        self.assertTrue(SCRIPT.is_channel_url("https://www.youtube.com/c/CreatorName"))
        self.assertFalse(SCRIPT.is_channel_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"))
        self.assertFalse(SCRIPT.is_channel_url("https://www.youtube.com/playlist?list=PL12345"))
        self.assertFalse(SCRIPT.is_channel_url("https://youtu.be/dQw4w9WgXcQ"))
        self.assertFalse(SCRIPT.is_channel_url(None))

    def test_resolve_media_type(self):
        self.assertEqual(SCRIPT.resolve_media_type(audio=True, video=False, playlist=False), SCRIPT.MEDIA_TYPE_AUDIO)
        self.assertEqual(SCRIPT.resolve_media_type(audio=True, video=False, playlist=True), SCRIPT.MEDIA_TYPE_PLAYLIST_AUDIO)
        self.assertEqual(SCRIPT.resolve_media_type(audio=False, video=True, playlist=False), SCRIPT.MEDIA_TYPE_VIDEO)
        self.assertEqual(SCRIPT.resolve_media_type(audio=False, video=True, playlist=True), SCRIPT.MEDIA_TYPE_PLAYLIST_VIDEO)
        self.assertEqual(SCRIPT.resolve_media_type(audio=True, channel=True), SCRIPT.MEDIA_TYPE_CHANNEL_AUDIO)
        self.assertEqual(SCRIPT.resolve_media_type(video=True, channel=True), SCRIPT.MEDIA_TYPE_CHANNEL_VIDEO)
        self.assertIsNone(SCRIPT.resolve_media_type(audio=False, video=False, playlist=False))

    def test_resolve_output_dir(self):
        self.assertEqual(SCRIPT.resolve_output_dir("audio", custom_dir="/custom/path"), "/custom/path")
        self.assertEqual(SCRIPT.resolve_output_dir("video", custom_dir="/custom/path"), "/custom/path")
        with patch.dict(os.environ, {"YT_DOWNLOAD_DIR": "/env/path"}):
            self.assertEqual(SCRIPT.resolve_output_dir("audio"), "/env/path")
        with patch.dict(os.environ, {}, clear=True):
            self.assertEqual(SCRIPT.resolve_output_dir("video"), SCRIPT.VIDEO_DIR)
            self.assertEqual(SCRIPT.resolve_output_dir("audio"), SCRIPT.AUDIO_DIR)

    def test_resolve_po_token(self):
        # User token provided
        token = SCRIPT.resolve_po_token(user_token="abc")
        self.assertEqual(token, "web.gvs+abc")

        # Auto-fetch enabled
        with patch.object(SCRIPT, "fetch_android_po_token", return_value="android.gvs+mocktoken") as mock_fetch:
            token = SCRIPT.resolve_po_token(user_token=None, auto_fetch=True)
            self.assertEqual(token, "android.gvs+mocktoken")
            mock_fetch.assert_called_once()

        # Auto-fetch disabled and no token
        token = SCRIPT.resolve_po_token(user_token=None, auto_fetch=False)
        self.assertIsNone(token)

    def test_validate_args(self):
        valid, _ = SCRIPT.validate_args(type("Args", (), {"delete": False, "prune_min_kb": None, "batch_file": None, "url": None, "channel": False, "playlist": False})())
        self.assertTrue(valid)
        invalid_channel_playlist, msg0 = SCRIPT.validate_args(type("Args", (), {"delete": False, "prune_min_kb": None, "batch_file": None, "url": None, "channel": True, "playlist": True})())
        self.assertFalse(invalid_channel_playlist)
        self.assertIn("Cannot specify both --playlist and --channel", msg0)
        invalid_del, msg1 = SCRIPT.validate_args(type("Args", (), {"delete": True, "del_id": None, "del_url": None, "del_path": None, "prune_min_kb": None, "batch_file": None, "url": None, "channel": False, "playlist": False})())
        self.assertFalse(invalid_del)
        self.assertIn("Provide one of --id, --url, or --path", msg1)
        invalid_prune, msg2 = SCRIPT.validate_args(type("Args", (), {"delete": False, "prune_min_kb": 10, "prune_history": False, "batch_file": None, "url": None})())
        self.assertFalse(invalid_prune)
        self.assertIn("--prune-min-kb requires --prune-history", msg2)
        invalid_batch, msg3 = SCRIPT.validate_args(type("Args", (), {"delete": False, "prune_min_kb": None, "batch_file": "/nonexistent_batch_path.txt", "url": None})())
        self.assertFalse(invalid_batch)
        self.assertIn("Batch file does not exist", msg3)

    def test_load_batch_urls(self):
        with tempfile.TemporaryDirectory() as tmp:
            batch_path = os.path.join(tmp, "urls.txt")
            with open(batch_path, "w", encoding="utf-8") as f:
                f.write("# Sample comment\n")
                f.write("https://www.youtube.com/watch?v=1\n\n")
                f.write("   # Indented comment\n")
                f.write("https://www.youtube.com/watch?v=2\n")
            urls = SCRIPT.load_batch_urls(batch_path)
            self.assertEqual(urls, [
                "https://www.youtube.com/watch?v=1",
                "https://www.youtube.com/watch?v=2",
            ])
            self.assertEqual(SCRIPT.load_batch_urls("/nonexistent.txt"), [])

    def test_history_normalization_ignores_non_media_files(self):
        normalized = SCRIPT._normalize_entry("abc123", {
            "title": "Sample",
            "files": ["/tmp/sample.jpg", "/tmp/sample.mp4"],
            "primary_file": "/tmp/sample.jpg",
        })
        self.assertEqual(normalized["files"], ["/tmp/sample.mp4"])
        self.assertEqual(normalized["primary_file"], "/tmp/sample.mp4")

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
            self.assertEqual(opts["extractor_args"]["youtube"]["po_token"], ["web.gvs+token123"])
            self.assertEqual(opts["extractor_args"]["youtube"]["player_client"], ["web"])
            self.assertTrue(opts["ignoreconfig"])
            self.assertIn("height<=720", opts["format"])
            self.assertEqual(opts["retries"], 10)
            self.assertEqual(opts["fragment_retries"], 10)
            self.assertTrue(opts["writethumbnail"])
            self.assertTrue(opts["writesubtitles"])
            self.assertTrue(opts["writeautomaticsub"])

    def test_download_youtube_without_po_token_uses_default_clients(self):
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
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube(
                    "https://example.com/watch?v=123",
                    "1",
                    {"quality": "1080"},
                )

            opts = captured["opts"]
            self.assertIn("mweb", opts["extractor_args"]["youtube"]["player_client"])
            self.assertNotIn("po_token", opts["extractor_args"]["youtube"])

    def test_download_youtube_audio_quality_selection(self):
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
                    "2",
                    {"quality": "192k"},
                )
                ffmpeg_pp = next(pp for pp in captured["opts"]["postprocessors"] if pp.get("key") == "FFmpegExtractAudio")
                self.assertEqual(ffmpeg_pp["preferredquality"], "192")

                SCRIPT.download_youtube(
                    "https://example.com/channel/abc",
                    "6",
                    {"quality": "128k"},
                )
                ffmpeg_pp = next(pp for pp in captured["opts"]["postprocessors"] if pp.get("key") == "FFmpegExtractAudio")
                self.assertEqual(ffmpeg_pp["preferredquality"], "128")

                SCRIPT.download_youtube(
                    "https://example.com/watch?v=123",
                    "2",
                    None,
                )
                ffmpeg_pp = next(pp for pp in captured["opts"]["postprocessors"] if pp.get("key") == "FFmpegExtractAudio")
                self.assertEqual(ffmpeg_pp["preferredquality"], "128")

    def test_progress_hook_renders_bar_and_clears_on_finish(self):
        """Progress hook must write a bar on 'downloading' and clear the line on 'finished'."""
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
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube(
                    "https://example.com/watch?v=abc",
                    "2",
                    {"verbosity": SCRIPT.VERBOSITY_NORMAL},
                )

            opts = captured["opts"]
            hooks = opts.get("progress_hooks", [])
            self.assertEqual(len(hooks), 1)
            progress_hook = hooks[0]

            import io
            from contextlib import redirect_stdout

            # Simulate a downloading event with known total bytes
            f = io.StringIO()
            with redirect_stdout(f):
                progress_hook({
                    "status": "downloading",
                    "downloaded_bytes": 512 * 1024,
                    "total_bytes": 1024 * 1024,
                    "speed": 2 * 1024 * 1024,
                    "eta": 75,
                    "info_dict": {"title": "Test Song"},
                })
            out = f.getvalue()
            self.assertIn("█", out)           # progress bar rendered
            self.assertIn("50.0%", out)       # correct percentage
            self.assertIn("2.0MB/s", out)     # speed shown
            self.assertIn("1m15s", out)       # ETA formatted
            self.assertIn("Test Song", out)   # title shown

            # Simulate finish — should print whitespace to clear the line
            f2 = io.StringIO()
            with redirect_stdout(f2):
                progress_hook({"status": "finished", "info_dict": {}})
            self.assertIn(" " * 10, f2.getvalue())  # line was cleared

    def test_download_youtube_playlist_uses_indexed_output_template(self):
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
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube(
                    "https://example.com/playlist?list=abc",
                    "4",
                    {"quality": "best"},
                )

            self.assertIn("opts", captured)
            opts = captured["opts"]
            self.assertTrue(opts["ignoreerrors"])
            self.assertIn("%(playlist_index)03d - %(title)s.%(ext)s", opts["outtmpl"])
            self.assertIn({'key': 'EmbedThumbnail', 'already_have_thumbnail': False}, opts["postprocessors"])

    def test_download_youtube_video_playlist(self):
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
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube(
                    "https://example.com/playlist?list=abc",
                    "3",
                    {"quality": "1080p"},
                )

            self.assertIn("opts", captured)
            opts = captured["opts"]
            self.assertTrue(opts["ignoreerrors"])
            self.assertFalse(opts["noplaylist"])
            self.assertIn("%(playlist_index)03d - %(title)s.%(ext)s", opts["outtmpl"]["default"])
            self.assertIn("Subtitles/%(playlist_index)03d", opts["outtmpl"]["subtitle"])
            self.assertTrue(opts['writesubtitles'])
            self.assertIn({'key': 'EmbedThumbnail', 'already_have_thumbnail': False}, opts["postprocessors"])

    def test_download_youtube_channel(self):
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
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube(
                    "https://www.youtube.com/@SomeChannel",
                    SCRIPT.MEDIA_TYPE_CHANNEL_VIDEO,
                    {"quality": "1080p"},
                )

            opts = captured["opts"]
            self.assertTrue(opts["ignoreerrors"])
            self.assertFalse(opts["noplaylist"])
            self.assertIn("%(channel)s/%(title)s.%(ext)s", opts["outtmpl"]["default"])
            self.assertIn("%(channel)s/Subtitles/%(title)s", opts["outtmpl"]["subtitle"])
            self.assertEqual(opts['paths']['subtitle'], video_dir)
            self.assertTrue(opts['writesubtitles'])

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
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", archive_txt_legacy), \
                 patch.object(SCRIPT, "MIN_VALID_MEDIA_BYTES", 1):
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

    def test_prune_history_removes_tiny_invalid_media_and_archive_entry(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive_json = os.path.join(tmp, "download_history.json")
            archive_txt_audio = os.path.join(tmp, "archive_audio.txt")
            archive_txt_video = os.path.join(tmp, "archive_video.txt")
            archive_txt_legacy = os.path.join(tmp, "archive.txt")
            tiny_mp4 = os.path.join(tmp, "tiny.mp4")
            with open(tiny_mp4, "wb") as f:
                f.write(b"tiny")

            data = {
                "schema_version": SCRIPT.HISTORY_SCHEMA_VERSION,
                "entries": {
                    "tinyid": {
                        "video_id": "tinyid",
                        "title": "Tiny",
                        "media_kind": "video",
                        "files": [tiny_mp4],
                        "primary_file": tiny_mp4,
                    },
                },
            }
            SCRIPT.save_archive(archive_json, data)
            with open(archive_txt_video, "w", encoding="utf-8") as f:
                f.write("youtube tinyid\n")
            with open(archive_txt_audio, "w", encoding="utf-8") as f:
                f.write("youtube tinyid\n")
            with open(archive_txt_legacy, "w", encoding="utf-8") as f:
                f.write("youtube tinyid\n")

            args = type("Args", (), {"dry_run": False})()

            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_AUDIO", archive_txt_audio), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_VIDEO", archive_txt_video), \
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", archive_txt_legacy), \
                 patch.object(SCRIPT, "MIN_VALID_MEDIA_BYTES", 32):
                SCRIPT.prune_history(args)

            after = SCRIPT.load_archive(archive_json)
            self.assertNotIn("tinyid", after["entries"])
            self.assertFalse(os.path.exists(tiny_mp4))
            backup_dir = os.path.join(tmp, '.pyytdl_backups')
            self.assertEqual([name for name in os.listdir(tmp) if '.bak.' in name], [])
            backup_files = os.listdir(backup_dir)
            self.assertTrue(any(name.startswith('download_history.json.prune-history.bak.') for name in backup_files))
            media_backup = next(name for name in backup_files if name.startswith('tiny.mp4.prune-history.bak.'))
            with open(os.path.join(backup_dir, media_backup), 'rb') as f:
                self.assertEqual(f.read(), b'tiny')
            with open(archive_txt_video, "r", encoding="utf-8") as f:
                self.assertNotIn("tinyid", f.read())

    def test_prune_history_keeps_entry_and_reports_failure_when_tiny_file_cannot_be_deleted(self):
        with tempfile.TemporaryDirectory() as tmp:
            media = os.path.join(tmp, 'tiny.opus')
            with open(media, 'wb') as f: f.write(b'x')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'tiny': {
                'video_id': 'tiny', 'title': 'Tiny', 'media_kind': 'audio',
                'primary_file': media, 'files': [media],
            }}})
            real_remove = os.remove
            def fail_media_delete(path):
                if path == media:
                    raise PermissionError('simulated locked file')
                return real_remove(path)
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'ARCHIVE_TXT_AUDIO', os.path.join(tmp, 'archive_audio.txt')), \
                 patch.object(SCRIPT, 'ARCHIVE_TXT_VIDEO', os.path.join(tmp, 'archive_video.txt')), \
                 patch.object(SCRIPT, 'LEGACY_ARCHIVE_TXT', os.path.join(tmp, 'archive.txt')), \
                 patch.object(SCRIPT, 'MIN_VALID_MEDIA_BYTES', 16), \
                 patch.object(SCRIPT.os, 'remove', side_effect=fail_media_delete):
                result = SCRIPT.prune_history(type('Args', (), {'dry_run': False})())
            self.assertFalse(result)
            self.assertTrue(os.path.exists(media))
            self.assertIn('tiny', SCRIPT.load_archive(archive)['entries'])

    def test_prune_history_restores_backups_when_index_update_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            media = os.path.join(tmp, 'tiny.opus')
            with open(media, 'wb') as f: f.write(b'x')
            archive = os.path.join(tmp, 'download_history.json')
            audio_index = os.path.join(tmp, 'archive_audio.txt')
            video_index = os.path.join(tmp, 'archive_video.txt')
            legacy_index = os.path.join(tmp, 'archive.txt')
            SCRIPT.save_archive(archive, {'entries': {'tiny': {
                'title': 'Tiny', 'media_kind': 'audio', 'primary_file': media, 'files': [media],
            }}})
            with open(audio_index, 'w', encoding='utf-8') as f: f.write('youtube tiny\n')
            with open(archive, 'rb') as f: original_history = f.read()
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'ARCHIVE_TXT_AUDIO', audio_index), \
                 patch.object(SCRIPT, 'ARCHIVE_TXT_VIDEO', video_index), \
                 patch.object(SCRIPT, 'LEGACY_ARCHIVE_TXT', legacy_index), \
                 patch.object(SCRIPT, 'MIN_VALID_MEDIA_BYTES', 16), \
                 patch.object(SCRIPT, 'remove_video_ids_from_archive_files', side_effect=RuntimeError('index locked')):
                result = SCRIPT.prune_history(type('Args', (), {'dry_run': False})())
            self.assertFalse(result)
            self.assertTrue(os.path.exists(media))
            self.assertIn('tiny', SCRIPT.load_archive(archive)['entries'])
            with open(archive, 'rb') as f: self.assertEqual(f.read(), original_history)
            with open(audio_index, encoding='utf-8') as f: self.assertEqual(f.read(), 'youtube tiny\n')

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

    def test_delete_removes_active_indexes_and_preserves_audited_backup(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive_json = os.path.join(tmp, "download_history.json")
            deleted_json = os.path.join(tmp, "deleted_history.json")
            archive_txt = os.path.join(tmp, "archive_audio.txt")
            playlist_dir = os.path.join(tmp, 'Playlist')
            media_file = os.path.join(playlist_dir, "track.mp4")
            sidecar = os.path.join(playlist_dir, "track.jpg")
            subtitle = os.path.join(playlist_dir, 'Subtitles', 'track.en.srt')
            legacy_subtitle = os.path.join(tmp, 'Subtitles', 'Playlist', 'track.en.srt')
            os.makedirs(os.path.dirname(subtitle))
            os.makedirs(os.path.dirname(legacy_subtitle))
            for path in (media_file, sidecar, subtitle, legacy_subtitle):
                with open(path, "w", encoding="utf-8") as f:
                    f.write("data")
            SCRIPT.save_archive(archive_json, {"schema_version": SCRIPT.HISTORY_SCHEMA_VERSION, "entries": {
                "vid1": {"video_id": "vid1", "title": "Song", "media_kind": "video",
                         "primary_file": media_file, "files": [media_file]}
            }})
            with open(archive_txt, "w", encoding="utf-8") as f:
                f.write("youtube vid1\nyoutube keepme\n")
            args = type("Args", (), {"del_id": "vid1", "del_url": None, "del_path": None, "dry_run": False})()
            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "DELETED_HISTORY_JSON", deleted_json), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_AUDIO", archive_txt), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_VIDEO", os.path.join(tmp, "archive_video.txt")), \
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", os.path.join(tmp, "archive.txt")), \
                 patch.object(SCRIPT, "VIDEO_DIR", tmp), \
                 patch.object(SCRIPT, "MPD_PLAYLIST_DIR", os.path.join(tmp, "playlists")), \
                 patch.object(SCRIPT, "_refresh_mpd_database"):
                self.assertTrue(SCRIPT.delete_entry(args))
            self.assertFalse(os.path.exists(media_file))
            self.assertFalse(os.path.exists(sidecar))
            self.assertFalse(os.path.exists(subtitle))
            self.assertFalse(os.path.exists(legacy_subtitle))
            self.assertNotIn("vid1", SCRIPT.load_archive(archive_json)["entries"])
            deleted = SCRIPT.load_deleted_history(deleted_json)
            self.assertEqual(deleted["entries"][0]["video_id"], "vid1")
            with open(archive_txt, encoding="utf-8") as f:
                self.assertNotIn("vid1", f.read())
            backup_dir = os.path.join(tmp, ".pyytdl_backups")
            self.assertTrue(any(name.startswith("download_history.json.delete.bak.") for name in os.listdir(backup_dir)))

    def test_list_history_text_and_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive_json = os.path.join(tmp, "download_history.json")
            data = {
                "schema_version": SCRIPT.HISTORY_SCHEMA_VERSION,
                "entries": {
                    "item1": {
                        "video_id": "item1",
                        "title": "Song 1",
                        "media_kind": "audio",
                        "files": [],
                        "primary_file": None,
                    }
                }
            }
            SCRIPT.save_archive(archive_json, data)
            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "ensure_history_paths_repaired"):
                # Test json output
                import io
                from contextlib import redirect_stdout
                f = io.StringIO()
                args_json = type("Args", (), {"as_json": True, "json": False})()
                with redirect_stdout(f):
                    SCRIPT.list_history(args_json)
                parsed = json.loads(f.getvalue())
                self.assertEqual(len(parsed), 1)
                self.assertEqual(parsed[0]["video_id"], "item1")
                self.assertEqual(parsed[0]["title"], "Song 1")
                self.assertEqual(parsed[0]["status"], "missing")

                # Test text output
                f_text = io.StringIO()
                with redirect_stdout(f_text):
                    SCRIPT.list_history()
                self.assertIn("Song 1", f_text.getvalue())
                self.assertIn("[missing]", f_text.getvalue())

    def test_list_history_filtering_and_search(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive_json = os.path.join(tmp, "download_history.json")
            real_file = os.path.join(tmp, "track.mp3")
            with open(real_file, "w") as f: f.write("ok")
            data = {
                "schema_version": SCRIPT.HISTORY_SCHEMA_VERSION,
                "entries": {
                    "v1": {
                        "video_id": "v1", "title": "Rock Anthem", "media_kind": "audio",
                        "files": [real_file], "primary_file": real_file,
                    },
                    "v2": {
                        "video_id": "v2", "title": "Nature Documentary", "media_kind": "video",
                        "files": [], "primary_file": None,
                    }
                }
            }
            SCRIPT.save_archive(archive_json, data)
            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "ensure_history_paths_repaired"):
                import io
                from contextlib import redirect_stdout

                # Search by title
                f = io.StringIO()
                with redirect_stdout(f):
                    SCRIPT.list_history(type("Args", (), {"as_json": True, "search_history": "anthem", "filter_kind": None})())
                res = json.loads(f.getvalue())
                self.assertEqual(len(res), 1)
                self.assertEqual(res[0]["video_id"], "v1")

                # Filter by kind: video
                f = io.StringIO()
                with redirect_stdout(f):
                    SCRIPT.list_history(type("Args", (), {"as_json": True, "search_history": None, "filter_kind": "video"})())
                res = json.loads(f.getvalue())
                self.assertEqual(len(res), 1)
                self.assertEqual(res[0]["video_id"], "v2")

                # Filter by status: present
                f = io.StringIO()
                with redirect_stdout(f):
                    SCRIPT.list_history(type("Args", (), {"as_json": True, "search_history": None, "filter_kind": "present"})())
                res = json.loads(f.getvalue())
                self.assertEqual(len(res), 1)
                self.assertEqual(res[0]["video_id"], "v1")

    def test_inspect_media_info_text_and_json(self):
        fake_info = {
            "id": "vid123",
            "title": "Test Title",
            "uploader": "Test Channel",
            "duration": 125,
            "view_count": 5000,
            "upload_date": "20240101",
            "webpage_url": "https://www.youtube.com/watch?v=vid123",
            "_type": "video",
        }
        class DummyInfoYDL:
            def __init__(self, opts):
                pass
            def __enter__(self):
                return self
            def __exit__(self, *args):
                return False
            def extract_info(self, url, download=False):
                return fake_info

        import io
        from contextlib import redirect_stdout
        with patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyInfoYDL):
            # Test text mode
            f = io.StringIO()
            with redirect_stdout(f):
                ok = SCRIPT.inspect_media_info("https://www.youtube.com/watch?v=vid123", as_json=False)
            self.assertTrue(ok)
            out = f.getvalue()
            self.assertIn("Test Title", out)
            self.assertIn("02:05", out)
            self.assertIn("Test Channel", out)

            # Test json mode
            f_json = io.StringIO()
            with redirect_stdout(f_json):
                ok = SCRIPT.inspect_media_info("https://www.youtube.com/watch?v=vid123", as_json=True)
            self.assertTrue(ok)
            parsed = json.loads(f_json.getvalue())
            self.assertEqual(parsed["id"], "vid123")
            self.assertEqual(parsed["title"], "Test Title")
            self.assertEqual(parsed["duration"], 125)

    def test_ffmpeg_availability_and_abort(self):
        with patch.object(SCRIPT, "check_ffmpeg_available", return_value=False):
            self.assertFalse(SCRIPT.download_youtube("https://example.com", "2"))

    def test_load_archive_backs_up_corrupted_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            bad_archive = os.path.join(tmp, "download_history.json")
            with open(bad_archive, "w") as f:
                f.write("{invalid json content:")

            res = SCRIPT.load_archive(bad_archive)
            self.assertEqual(res["schema_version"], SCRIPT.HISTORY_SCHEMA_VERSION)
            self.assertEqual(res["entries"], {})

            # Check that a .corrupted.* backup was created inside .pyytdl_backups
            backup_dir = os.path.join(tmp, ".pyytdl_backups")
            backups = [f for f in os.listdir(backup_dir) if ".load-archive.corrupted." in f]
            self.assertEqual(len(backups), 1)

    def test_run_doctor(self):
        import io
        from contextlib import redirect_stdout
        with tempfile.TemporaryDirectory() as tmp:
            audio_dir = os.path.join(tmp, 'audio')
            video_dir = os.path.join(tmp, 'video')
            f = io.StringIO()
            with patch.object(SCRIPT, 'AUDIO_DIR', audio_dir), \
                 patch.object(SCRIPT, 'VIDEO_DIR', video_dir), \
                 patch.object(SCRIPT, 'ARCHIVE_JSON', os.path.join(audio_dir, 'download_history.json')), \
                 redirect_stdout(f):
                ok = SCRIPT.run_doctor()
        self.assertTrue(ok)
        out = f.getvalue()
        self.assertIn("Running System Reliability Check", out)
        self.assertIn("Python Runtime", out)
        self.assertIn("yt-dlp Engine", out)
        self.assertIn("ffmpeg", out)

    def test_web_ui_endpoints(self):
        import urllib.request
        with tempfile.TemporaryDirectory() as tmp:
            audio_dir = os.path.join(tmp, 'audio')
            video_dir = os.path.join(tmp, 'video')
            os.makedirs(audio_dir); os.makedirs(video_dir)
            archive = os.path.join(audio_dir, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {}})
            with patch.object(SCRIPT, 'AUDIO_DIR', audio_dir), \
                 patch.object(SCRIPT, 'VIDEO_DIR', video_dir), \
                 patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'DELETED_HISTORY_JSON', os.path.join(audio_dir, 'deleted_history.json')):
                try:
                    server = SCRIPT.http.server.ThreadingHTTPServer(('127.0.0.1', 0), SCRIPT.WebUIHandler)
                except PermissionError as exc:
                    self.skipTest(f'Local socket binding unavailable in this environment: {exc}')
                port = server.server_address[1]
                t = SCRIPT.threading.Thread(target=server.serve_forever, daemon=True)
                t.start()
                try:
                    with urllib.request.urlopen(f"http://127.0.0.1:{port}/") as resp:
                        self.assertEqual(resp.status, 200)
                        html = resp.read().decode('utf-8')
                        self.assertIn("YouTube Downloader", html)
                        self.assertIn("updateQualityOptions", html)
                        self.assertIn("AUDIO_QUALITIES", html)
                        self.assertIn("320 kbps", html)
                        self.assertIn("tab-commands", html)
                        self.assertIn("tab-maintenance", html)
                        self.assertIn("maint-output", html)
                        self.assertIn("maint-task", html)
                        self.assertIn("tag-comparison", html)
                        self.assertIn("task-history", html)
                        self.assertIn("hist-kind", html)
                        self.assertIn("hist-from", html)
                        self.assertIn("artwork-preview", html)
                        self.assertIn("dl-auto-token", html)
                        self.assertNotIn("pyytdl --review-metadata |", html)

                    with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/history") as resp:
                        self.assertEqual(resp.status, 200)
                        self.assertIsInstance(json.loads(resp.read().decode('utf-8')), list)
                    with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/task-history") as resp:
                        self.assertEqual(resp.status, 200)
                        self.assertIsInstance(json.loads(resp.read().decode('utf-8')), list)
                    with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/doctor") as resp:
                        self.assertEqual(resp.status, 200)
                        doc = json.loads(resp.read().decode('utf-8'))
                        self.assertIn("python", doc)
                        self.assertIn("ytdlp", doc)
                    with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/status") as resp:
                        self.assertEqual(resp.status, 200)
                        self.assertIn("status", json.loads(resp.read().decode('utf-8')))
                finally:
                    server.shutdown()
                    server.server_close()

    def test_web_download_rejects_invalid_media_type_without_starting_job(self):
        import io
        response = {}
        payload = json.dumps({"url": "https://youtu.be/example", "media_type": "99"}).encode()
        handler = object.__new__(SCRIPT.WebUIHandler)
        handler.path = "/api/download"
        handler.headers = {"Content-Length": str(len(payload))}
        handler.rfile = io.BytesIO(payload)
        handler.send_json = lambda data, status=200: response.update(data=data, status=status)
        handler.do_POST()
        self.assertEqual(response["status"], 400)
        self.assertNotEqual(SCRIPT.GLOBAL_DOWNLOAD_STATE["status"], "downloading")

    def test_gui_exposes_download_flags_and_runnable_command_examples(self):
        html = SCRIPT.INDEX_HTML
        for control in ("dl-codec", "dl-compact", "dl-no-mb", "dl-auto-token", "dl-no-alerts", "hist-codec", "hist-quality"):
            self.assertIn(control, html)
        self.assertIn("tab-commands", html)
        self.assertIn("pyytdl --review-metadata</code>", html)
        self.assertIn("pyytdl --edit-metadata</code>", html)
        self.assertIn("tab-maintenance", html)
        self.assertIn("maint-dry-run", html)
        self.assertIn("maint-output", html)
        for control in ("maint-task", "tag-comparison", "task-history", "hist-kind", "hist-status-filter", "hist-from", "hist-to", "artwork-preview"):
            self.assertIn(control, html)
        self.assertIn("/api/artwork-preview", html)
        self.assertIn("/api/task-history", html)
        self.assertIn("Attention required:", html)
        self.assertIn("/api/answer", html)
        self.assertIn("/api/cancel", html)
        self.assertIn("Cancel task", html)
        for op in ("batch", "prune", "repair", "optimize", "lyrics", "review", "edit", "backfill"):
            self.assertIn(f"runMaintenance('{op}')", html)
        self.assertNotIn("pyytdl --review-metadata |", html)

    def test_gui_maintenance_batch_and_tag_edit_dry_runs_do_not_mutate(self):
        import io
        with tempfile.TemporaryDirectory() as tmp:
            audio = os.path.join(tmp, 'track.opus')
            with open(audio, 'wb') as f:
                f.write(b'audio')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'audio1': {
                'title': 'Track', 'media_kind': 'audio', 'primary_file': audio, 'files': [audio],
            }}})
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'download_youtube') as download, \
                 patch.object(SCRIPT, 'create_timestamped_backup') as backup, \
                 patch.object(SCRIPT, '_write_audio_tags') as write_tags:
                batch_ok, batch_output = SCRIPT.run_gui_maintenance('batch', {
                    'dry_run': True, 'urls': ['https://youtu.be/example'], 'media_type': SCRIPT.MEDIA_TYPE_AUDIO,
                })
                edit_ok, edit_output = SCRIPT.run_gui_maintenance('edit', {
                    'dry_run': True, 'video_id': 'audio1', 'tags': {'title': 'New title', 'artist': ''},
                })
            self.assertTrue(batch_ok)
            self.assertIn('[dry-run] Would download 1 audio item(s)', batch_output)
            download.assert_not_called()
            self.assertTrue(edit_ok)
            self.assertIn('title=New title', edit_output)
            backup.assert_not_called()
            write_tags.assert_not_called()

    def test_gui_maintenance_tag_edit_keeps_backup_before_writing(self):
        with tempfile.TemporaryDirectory() as tmp:
            audio = os.path.join(tmp, 'track.opus')
            with open(audio, 'wb') as f:
                f.write(b'audio')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'audio1': {
                'title': 'Track', 'media_kind': 'audio', 'primary_file': audio,
            }}})
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'create_timestamped_backup', return_value=audio + '.bak.1') as backup, \
                 patch.object(SCRIPT, '_write_audio_tags', return_value=True) as write_tags, \
                 patch.object(SCRIPT, '_refresh_mpd_database'):
                ok, output = SCRIPT.run_gui_maintenance('edit', {
                    'dry_run': False, 'video_id': 'audio1', 'tags': {'title': 'New title'},
                })
            self.assertTrue(ok)
            backup.assert_called_once_with(audio, operation='edit-tags')
            write_tags.assert_called_once_with(audio, {'title': 'New title'})
            self.assertIn('Backup retained:', output)

    def test_metadata_review_dry_run_never_writes_tags_or_review_queue(self):
        import io
        with tempfile.TemporaryDirectory() as tmp:
            media = os.path.join(tmp, 'track.opus')
            with open(media, 'wb') as f: f.write(b'audio')
            review = os.path.join(tmp, 'metadata_review.json')
            with open(review, 'w', encoding='utf-8') as f:
                json.dump([{'file': media, 'title': 'Track', 'artist': 'Artist'}], f)
            with patch.object(SCRIPT, 'lookup_musicbrainz_metadata', return_value={
                'title': 'Matched', 'artist': 'Artist', 'album': 'Album',
            }), patch.object(SCRIPT, '_write_audio_tags') as write_tags, \
                 patch.object(SCRIPT, '_save_metadata_review') as save_queue, \
                 patch('sys.stdout', new_callable=io.StringIO) as output:
                self.assertTrue(SCRIPT.review_metadata(review_path=review, dry_run=True))
            write_tags.assert_not_called()
            save_queue.assert_not_called()
            self.assertIn('[dry-run] Would update', output.getvalue())

    def test_backfill_tags_dry_run_and_apply_backup(self):
        import backfill_tags
        import io
        import types
        with tempfile.TemporaryDirectory() as tmp:
            audio = os.path.join(tmp, 'track.opus')
            with open(audio, 'wb') as f: f.write(b'audio')
            probe = json.dumps({'format': {'tags': {'title': 'Track'}}})
            fake_run = lambda *_a, **_k: types.SimpleNamespace(returncode=0, stdout=probe, stderr='')
            with patch.object(backfill_tags, 'load_ytdl', return_value=SCRIPT), \
                 patch.object(SCRIPT, 'AUDIO_DIR', tmp), \
                 patch.object(SCRIPT, 'ARCHIVE_JSON', os.path.join(tmp, 'missing-history.json')), \
                 patch.object(backfill_tags.subprocess, 'run', side_effect=fake_run), \
                 patch.object(SCRIPT, 'create_timestamped_backup') as backup, \
                 patch.object(SCRIPT, '_write_audio_tags') as write_tags, \
                 patch('sys.stdout', new_callable=io.StringIO) as output:
                backfill_tags.main(['--dry-run'])
            self.assertIn('[dry-run]', output.getvalue())
            backup.assert_not_called()
            write_tags.assert_not_called()

            with patch.object(backfill_tags, 'load_ytdl', return_value=SCRIPT), \
                 patch.object(SCRIPT, 'AUDIO_DIR', tmp), \
                 patch.object(SCRIPT, 'ARCHIVE_JSON', os.path.join(tmp, 'missing-history.json')), \
                 patch.object(backfill_tags.subprocess, 'run', side_effect=fake_run), \
                 patch.object(SCRIPT, 'create_timestamped_backup', return_value=audio + '.bak.1') as backup, \
                 patch.object(SCRIPT, '_write_audio_tags', return_value=True) as write_tags, \
                 patch.object(SCRIPT, '_refresh_mpd_database'), \
                 patch.object(SCRIPT, 'send_alert_notification'):
                backfill_tags.main([])
            backup.assert_called_once_with(audio, operation='backfill-tags')
            write_tags.assert_called_once()

    def test_gui_maintenance_prune_dry_run_leaves_archive_and_files_untouched(self):
        with tempfile.TemporaryDirectory() as tmp:
            media = os.path.join(tmp, 'tiny.opus')
            with open(media, 'wb') as f:
                f.write(b'x')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'tiny': {
                'title': 'Tiny', 'media_kind': 'audio', 'primary_file': media, 'files': [media],
            }}})
            with open(archive, 'rb') as f:
                original = f.read()
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'MIN_VALID_MEDIA_BYTES', 16), \
                 patch.object(SCRIPT, 'create_timestamped_backup') as backup:
                ok, output = SCRIPT.run_gui_maintenance('prune', {'dry_run': True})
            self.assertTrue(ok)
            self.assertIn('[dry-run] Would delete tiny invalid file:', output)
            self.assertTrue(os.path.exists(media))
            with open(archive, 'rb') as f:
                self.assertEqual(f.read(), original)
            backup.assert_not_called()

    def test_web_maintenance_endpoint_returns_viewer_output(self):
        import io
        old_state = dict(SCRIPT.GLOBAL_DOWNLOAD_STATE)
        body = json.dumps({'operation': 'repair', 'dry_run': True}).encode()
        response = {}
        handler = object.__new__(SCRIPT.WebUIHandler)
        handler.path = '/api/maintenance'
        handler.headers = {'Content-Length': str(len(body))}
        handler.rfile = io.BytesIO(body)
        handler.send_json = lambda data, status=200: response.update(data=data, status=status)
        class ThreadStub:
            def __init__(self, target, daemon): self.target = target
            def start(self): self.target()
        try:
            with patch.object(SCRIPT, 'begin_web_download', return_value=True), \
                 patch.object(SCRIPT, 'run_gui_maintenance', return_value=(True, 'dry-run result')), \
                 patch.object(SCRIPT.threading, 'Thread', ThreadStub):
                handler.do_POST()
            self.assertEqual(response['status'], 200)
            self.assertEqual(SCRIPT.GLOBAL_DOWNLOAD_STATE['status'], 'completed')
            self.assertEqual(SCRIPT.GLOBAL_DOWNLOAD_STATE['output'], 'dry-run result')
        finally:
            SCRIPT.GLOBAL_DOWNLOAD_STATE.clear()
            SCRIPT.GLOBAL_DOWNLOAD_STATE.update(old_state)

    def test_web_maintenance_rejects_non_string_operation(self):
        import io
        body = json.dumps({'operation': [], 'dry_run': True}).encode()
        response = {}
        handler = object.__new__(SCRIPT.WebUIHandler)
        handler.path = '/api/maintenance'
        handler.headers = {'Content-Length': str(len(body))}
        handler.rfile = io.BytesIO(body)
        handler.send_json = lambda data, status=200: response.update(data=data, status=status)
        handler.do_POST()
        self.assertEqual(response['status'], 400)
        self.assertIn('string', response['data']['error'])

    def test_web_cancel_endpoint_requests_cancellation_for_active_cancellable_task(self):
        import io
        old_state = dict(SCRIPT.GLOBAL_DOWNLOAD_STATE)
        old_event = SCRIPT.WEB_CANCEL_EVENT.is_set()
        response = {}
        handler = object.__new__(SCRIPT.WebUIHandler)
        handler.path = '/api/cancel'
        handler.headers = {'Content-Length': '0'}
        handler.rfile = io.BytesIO(b'')
        handler.send_json = lambda data, status=200: response.update(data=data, status=status)
        try:
            SCRIPT.GLOBAL_DOWNLOAD_STATE.update({'status': 'downloading', 'can_cancel': True, 'prompt': None})
            SCRIPT.WEB_CANCEL_EVENT.clear()
            fake_process = object()
            with patch.object(SCRIPT, 'WEB_ACTIVE_PROCESS', fake_process), \
                 patch.object(SCRIPT, 'terminate_web_process') as terminate:
                handler.do_POST()
                terminate.assert_called_once_with(fake_process)
            self.assertEqual(response['status'], 200)
            self.assertTrue(SCRIPT.WEB_CANCEL_EVENT.is_set())
            self.assertTrue(SCRIPT.GLOBAL_DOWNLOAD_STATE['cancel_requested'])
            self.assertFalse(SCRIPT.GLOBAL_DOWNLOAD_STATE['can_cancel'])
        finally:
            SCRIPT.GLOBAL_DOWNLOAD_STATE.clear()
            SCRIPT.GLOBAL_DOWNLOAD_STATE.update(old_state)
            SCRIPT.WEB_CANCEL_EVENT.set() if old_event else SCRIPT.WEB_CANCEL_EVENT.clear()

    def test_gui_subprocess_output_streams_and_updates_progress_state(self):
        import contextlib
        import io
        old_state = dict(SCRIPT.GLOBAL_DOWNLOAD_STATE)
        try:
            SCRIPT.GLOBAL_DOWNLOAD_STATE.update({'status': 'downloading', 'output': '', 'message': 'Starting'})
            live = SCRIPT.WebLiveOutput()
            with contextlib.redirect_stdout(live):
                result = SCRIPT.run_gui_subprocess([
                    SCRIPT.sys.executable, '-u', '-c',
                    'print("Scanning 1/3 files"); print("Converted 33%")',
                ], timeout=10)
            self.assertEqual(result.returncode, 0)
            self.assertIn('Scanning 1/3 files', live.getvalue())
            self.assertIn('Converted 33%', SCRIPT.GLOBAL_DOWNLOAD_STATE['output'])
            self.assertEqual(SCRIPT.GLOBAL_DOWNLOAD_STATE['percent'], 33.0)
        finally:
            SCRIPT.GLOBAL_DOWNLOAD_STATE.clear()
            SCRIPT.GLOBAL_DOWNLOAD_STATE.update(old_state)

    def test_cancel_endpoint_stops_active_maintenance_child(self):
        import contextlib
        import io
        import time
        old_state = dict(SCRIPT.GLOBAL_DOWNLOAD_STATE)
        old_event = SCRIPT.WEB_CANCEL_EVENT.is_set()
        result = {}
        try:
            SCRIPT.WEB_CANCEL_EVENT.clear()
            SCRIPT.GLOBAL_DOWNLOAD_STATE.update({'status': 'downloading', 'can_cancel': True, 'cancel_requested': False})
            live = SCRIPT.WebLiveOutput()
            def run_child():
                with contextlib.redirect_stdout(live):
                    result['process'] = SCRIPT.run_gui_subprocess([
                        SCRIPT.sys.executable, '-u', '-c',
                        'import time; print("child ready", flush=True); time.sleep(30)',
                    ], timeout=60)
            worker = SCRIPT.threading.Thread(target=run_child, daemon=True)
            worker.start()
            deadline = time.time() + 3
            while time.time() < deadline and 'child ready' not in live.getvalue():
                time.sleep(0.01)
            self.assertIsNotNone(SCRIPT.WEB_ACTIVE_PROCESS)
            self.assertIn('child ready', live.getvalue())
            response = {}
            handler = object.__new__(SCRIPT.WebUIHandler)
            handler.path = '/api/cancel'
            handler.headers = {'Content-Length': '0'}
            handler.rfile = io.BytesIO(b'')
            handler.send_json = lambda data, status=200: response.update(data=data, status=status)
            handler.do_POST()
            worker.join(timeout=5)
            self.assertFalse(worker.is_alive())
            self.assertEqual(response['status'], 200)
            self.assertNotEqual(result['process'].returncode, 0)
        finally:
            SCRIPT.GLOBAL_DOWNLOAD_STATE.clear()
            SCRIPT.GLOBAL_DOWNLOAD_STATE.update(old_state)
            SCRIPT.WEB_CANCEL_EVENT.set() if old_event else SCRIPT.WEB_CANCEL_EVENT.clear()

    def test_download_subtitles_for_tracked_audio_and_back_up_existing_sidecar(self):
        with tempfile.TemporaryDirectory() as tmp:
            audio = os.path.join(tmp, 'track.opus')
            with open(audio, 'wb') as f:
                f.write(b'audio')
            sub_dir = os.path.join(tmp, 'Subtitles')
            os.makedirs(sub_dir)
            sidecar = os.path.join(sub_dir, 'track.en.srt')
            with open(sidecar, 'w', encoding='utf-8') as f:
                f.write('old caption')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'audio1': {
                'title': 'Track', 'media_kind': 'audio', 'webpage_url': 'https://youtu.be/audio1',
                'primary_file': audio, 'files': [audio],
            }}})
            captured = {}
            class FakeYDL:
                def __init__(self, options): captured['options'] = options
                def __enter__(self): return self
                def __exit__(self, *args): return False
                def download(self, urls):
                    captured['urls'] = urls
                    target = captured['options']['outtmpl']['subtitle'].replace('%(language)s', 'en').replace('%(ext)s', 'srt')
                    with open(target, 'w', encoding='utf-8') as f: f.write('new caption')
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'ensure_history_paths_repaired'), \
                 patch.object(SCRIPT.yt_dlp, 'YoutubeDL', FakeYDL):
                self.assertTrue(SCRIPT.download_subtitles_tracked(video_id='audio1', language='all'))
            self.assertEqual(captured['urls'], ['https://youtu.be/audio1'])
            self.assertTrue(captured['options']['skip_download'])
            self.assertTrue(captured['options']['writesubtitles'])
            self.assertTrue(captured['options']['writeautomaticsub'])
            self.assertEqual(captured['options']['subtitleslangs'], ['all'])
            with open(sidecar, encoding='utf-8') as f: self.assertEqual(f.read(), 'new caption')
            backup_dir = os.path.join(sub_dir, '.pyytdl_backups')
            self.assertTrue(any(name.startswith('track.en.srt.download-subs.bak.') for name in os.listdir(backup_dir)))
            old_backup = next(os.path.join(backup_dir, name) for name in os.listdir(backup_dir) if name.startswith('track.en.srt.download-subs.bak.'))
            with open(old_backup, encoding='utf-8') as f: self.assertEqual(f.read(), 'old caption')

    def test_download_subtitles_does_not_report_old_sidecars_as_new_downloads(self):
        with tempfile.TemporaryDirectory() as tmp:
            audio = os.path.join(tmp, 'track.opus')
            with open(audio, 'wb') as f: f.write(b'audio')
            sub_dir = os.path.join(tmp, 'Subtitles')
            os.makedirs(sub_dir)
            sidecar = os.path.join(sub_dir, 'track.en.srt')
            with open(sidecar, 'w', encoding='utf-8') as f: f.write('existing caption')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'audio1': {
                'media_kind': 'audio', 'primary_file': audio,
            }}})
            class NoCaptionsYDL:
                def __init__(self, _options): pass
                def __enter__(self): return self
                def __exit__(self, *args): return False
                def download(self, _urls): pass
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'ensure_history_paths_repaired'), \
                 patch.object(SCRIPT.yt_dlp, 'YoutubeDL', NoCaptionsYDL):
                self.assertFalse(SCRIPT.download_subtitles_tracked(video_id='audio1'))
            with open(sidecar, encoding='utf-8') as f:
                self.assertEqual(f.read(), 'existing caption')

    def test_cancelled_subtitle_download_restores_existing_sidecar(self):
        with tempfile.TemporaryDirectory() as tmp:
            audio = os.path.join(tmp, 'track.opus')
            with open(audio, 'wb') as f: f.write(b'audio')
            sub_dir = os.path.join(tmp, 'Subtitles')
            os.makedirs(sub_dir)
            sidecar = os.path.join(sub_dir, 'track.en.srt')
            with open(sidecar, 'w', encoding='utf-8') as f: f.write('original caption')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'audio1': {
                'media_kind': 'audio', 'primary_file': audio,
            }}})
            class CancelledYDL:
                def __init__(self, options): self.options = options
                def __enter__(self): return self
                def __exit__(self, *args): return False
                def download(self, _urls): self.options['progress_hooks'][0]({'status': 'downloading'})
            old_event = SCRIPT.WEB_CANCEL_EVENT.is_set()
            try:
                SCRIPT.WEB_CANCEL_EVENT.set()
                with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                     patch.object(SCRIPT, 'ensure_history_paths_repaired'), \
                     patch.object(SCRIPT.yt_dlp, 'YoutubeDL', CancelledYDL):
                    self.assertFalse(SCRIPT.download_subtitles_tracked(video_id='audio1'))
                with open(sidecar, encoding='utf-8') as f:
                    self.assertEqual(f.read(), 'original caption')
            finally:
                SCRIPT.WEB_CANCEL_EVENT.set() if old_event else SCRIPT.WEB_CANCEL_EVENT.clear()

    def test_video_cover_refresh_writes_backed_up_poster_sidecar(self):
        import types
        with tempfile.TemporaryDirectory() as tmp:
            video = os.path.join(tmp, 'movie.mp4')
            with open(video, 'wb') as f: f.write(b'video')
            poster = os.path.join(tmp, 'movie.jpg')
            with open(poster, 'wb') as f: f.write(b'old poster')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'video1': {
                'media_kind': 'video', 'url': 'https://youtu.be/video1', 'primary_file': video, 'files': [video],
            }}})
            class FakeYDL:
                def __init__(self, options): self.options = options
                def download(self, _urls):
                    with open(self.options['outtmpl'].replace('%(ext)s', 'webp'), 'wb') as f: f.write(b'thumb')
            def fake_ffmpeg(cmd, **_kwargs):
                with open(cmd[-1], 'wb') as f: f.write(b'new poster')
                return types.SimpleNamespace(returncode=0, stdout='', stderr='')
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'check_ffmpeg_available', return_value=True), \
                 patch.object(SCRIPT.yt_dlp, 'YoutubeDL', FakeYDL), \
                 patch.object(SCRIPT.subprocess, 'run', side_effect=fake_ffmpeg), \
                 patch.object(SCRIPT, '_embed_cover_art') as embed, \
                 patch.object(SCRIPT, '_refresh_mpd_database'):
                self.assertTrue(SCRIPT.redownload_cover_art(target=video))
            embed.assert_not_called()
            with open(poster, 'rb') as f: self.assertEqual(f.read(), b'new poster')
            backup_dir = os.path.join(tmp, '.pyytdl_backups')
            backups = [name for name in os.listdir(backup_dir) if name.startswith('movie.jpg.redownload-cover.bak.')]
            self.assertEqual(len(backups), 1)
            with open(os.path.join(backup_dir, backups[0]), 'rb') as f: self.assertEqual(f.read(), b'old poster')

    def test_audio_subtitle_sidecars_are_included_in_delete_targets(self):
        with tempfile.TemporaryDirectory() as tmp:
            audio = os.path.join(tmp, 'track.opus')
            with open(audio, 'wb') as f: f.write(b'audio')
            sub_dir = os.path.join(tmp, 'Subtitles')
            os.makedirs(sub_dir)
            srt = os.path.join(sub_dir, 'track.en.srt')
            ass = os.path.join(sub_dir, 'track.fr.ass')
            for path in (srt, ass):
                with open(path, 'w', encoding='utf-8') as f: f.write('caption')
            targets = SCRIPT.collect_delete_targets([audio])
            self.assertIn(srt, targets)
            self.assertIn(ass, targets)

    def test_audio_delete_target_does_not_match_unrelated_legacy_subtitle_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            album = os.path.join(tmp, 'Album')
            os.makedirs(os.path.join(album, 'Subtitles'))
            audio = os.path.join(album, 'track.opus')
            with open(audio, 'wb') as f: f.write(b'audio')
            local = os.path.join(album, 'Subtitles', 'track.en.srt')
            legacy = os.path.join(tmp, 'Subtitles', 'Album', 'track.fr.srt')
            os.makedirs(os.path.dirname(legacy))
            for path in (local, legacy):
                with open(path, 'w', encoding='utf-8') as f: f.write('caption')
            targets = SCRIPT.collect_delete_targets([audio])
            self.assertIn(local, targets)
            self.assertNotIn(legacy, targets)

    def test_web_metadata_endpoint_loads_only_tracked_audio_tags(self):
        import io
        import types
        with tempfile.TemporaryDirectory() as tmp:
            audio = os.path.join(tmp, 'track.opus')
            with open(audio, 'wb') as f: f.write(b'audio')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'audio1': {
                'media_kind': 'audio', 'primary_file': audio, 'title': 'Track',
            }}})
            body = json.dumps({'video_id': 'audio1'}).encode()
            response = {}
            handler = object.__new__(SCRIPT.WebUIHandler)
            handler.path = '/api/metadata'
            handler.headers = {'Content-Length': str(len(body))}
            handler.rfile = io.BytesIO(body)
            handler.send_json = lambda data, status=200: response.update(data=data, status=status)
            probe_data = json.dumps({
                'format': {'tags': {}},
                'streams': [{'codec_type': 'audio', 'tags': {
                    'TITLE': 'Track', 'ARTIST': 'Artist', 'ALBUM': 'Album',
                    'album_artist': 'Various Artists', 'COMPOSER': 'Composer',
                }}],
            })
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT.subprocess, 'run', return_value=types.SimpleNamespace(returncode=0, stdout=probe_data)):
                handler.do_POST()
            self.assertEqual(response['status'], 200)
            self.assertEqual(response['data']['tags']['title'], 'Track')
            self.assertEqual(response['data']['tags']['artist'], 'Artist')
            self.assertEqual(response['data']['tags']['album'], 'Album')
            self.assertEqual(response['data']['tags']['album_artist'], 'Various Artists')
            self.assertEqual(response['data']['tags']['composer'], 'Composer')

    def test_gui_prompt_answers_waiting_maintenance_worker(self):
        import io
        import time
        result = {}
        old_prompt = SCRIPT.GLOBAL_DOWNLOAD_STATE.get('prompt')

        def wait_for_browser_answer():
            result['answer'] = SCRIPT.gui_prompt_input('Action: [m] Manual entry, [k] Keep in list > ')

        worker = SCRIPT.threading.Thread(target=wait_for_browser_answer, daemon=True)
        worker.start()
        deadline = time.time() + 2
        while time.time() < deadline and not SCRIPT.GLOBAL_DOWNLOAD_STATE.get('prompt'):
            time.sleep(0.01)
        prompt = SCRIPT.GLOBAL_DOWNLOAD_STATE.get('prompt')
        self.assertIsNotNone(prompt)
        self.assertEqual([choice['value'] for choice in prompt['choices']], ['m', 'k'])

        body = json.dumps({'prompt_id': prompt['id'], 'answer': 'm'}).encode()
        response = {}
        handler = object.__new__(SCRIPT.WebUIHandler)
        handler.path = '/api/answer'
        handler.headers = {'Content-Length': str(len(body))}
        handler.rfile = io.BytesIO(body)
        handler.send_json = lambda data, status=200: response.update(data=data, status=status)
        handler.do_POST()
        worker.join(timeout=2)
        try:
            self.assertEqual(response['status'], 200)
            self.assertEqual(result.get('answer'), 'm')
        finally:
            SCRIPT.GLOBAL_DOWNLOAD_STATE['prompt'] = old_prompt

    def test_web_metadata_endpoint_rejects_video_or_untracked_id(self):
        import io
        with tempfile.TemporaryDirectory() as tmp:
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'video1': {'media_kind': 'video', 'primary_file': '/no/video.mp4'}}})
            body = json.dumps({'video_id': 'video1'}).encode()
            response = {}
            handler = object.__new__(SCRIPT.WebUIHandler)
            handler.path = '/api/metadata'
            handler.headers = {'Content-Length': str(len(body))}
            handler.rfile = io.BytesIO(body)
            handler.send_json = lambda data, status=200: response.update(data=data, status=status)
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive):
                handler.do_POST()
            self.assertEqual(response['status'], 404)

    def test_web_redownload_rejects_unknown_history_id(self):
        import io
        with tempfile.TemporaryDirectory() as tmp:
            archive_path = os.path.join(tmp, "download_history.json")
            SCRIPT.save_archive(archive_path, {"entries": {}})
            response = {}
            payload = json.dumps({"video_id": "unknown"}).encode()
            handler = object.__new__(SCRIPT.WebUIHandler)
            handler.path = "/api/redownload"
            handler.headers = {"Content-Length": str(len(payload))}
            handler.rfile = io.BytesIO(payload)
            handler.send_json = lambda data, status=200: response.update(data=data, status=status)
            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_path):
                handler.do_POST()
            self.assertEqual(response["status"], 404)
            self.assertNotEqual(SCRIPT.GLOBAL_DOWNLOAD_STATE["status"], "downloading")

    def test_web_delete_starts_tracked_delete_job(self):
        import io
        with tempfile.TemporaryDirectory() as tmp:
            archive = os.path.join(tmp, "download_history.json")
            SCRIPT.save_archive(archive, {"entries": {"audio1": {"media_kind": "audio"}}})
            body = json.dumps({"video_id": "audio1"}).encode()
            response = {}
            handler = object.__new__(SCRIPT.WebUIHandler)
            handler.path = "/api/delete"
            handler.headers = {"Content-Length": str(len(body))}
            handler.rfile = io.BytesIO(body)
            handler.send_json = lambda data, status=200: response.update(data=data, status=status)
            class ThreadStub:
                def __init__(self, target, daemon): self.target = target
                def start(self): self.target()
            with patch.object(SCRIPT, "ARCHIVE_JSON", archive), \
                 patch.object(SCRIPT, "begin_web_download", return_value=True), \
                 patch.object(SCRIPT.threading, "Thread", ThreadStub), \
                 patch.object(SCRIPT, "ensure_history_paths_repaired"), \
                 patch.object(SCRIPT, "delete_entry", return_value=True) as delete:
                handler.do_POST()
                self.assertEqual(response["status"], 200)
                self.assertEqual(response["data"]["video_id"], "audio1")
                delete.assert_called_once()

    def test_web_redownload_accepts_videos_and_rejects_invalid_audio_codecs(self):
        import io
        with tempfile.TemporaryDirectory() as tmp:
            archive = os.path.join(tmp, "download_history.json")
            SCRIPT.save_archive(archive, {"entries": {
                "video1": {"media_kind": "video"},
                "audio1": {"media_kind": "audio"},
            }})

            def post(payload):
                response = {}
                body = json.dumps(payload).encode()
                handler = object.__new__(SCRIPT.WebUIHandler)
                handler.path = "/api/redownload"
                handler.headers = {"Content-Length": str(len(body))}
                handler.rfile = io.BytesIO(body)
                handler.send_json = lambda data, status=200: response.update(data=data, status=status)
                handler.do_POST()
                return response

            class ThreadStub:
                def __init__(self, target, daemon): self.target = target
                def start(self): self.target()
            with patch.object(SCRIPT, "ARCHIVE_JSON", archive), \
                 patch.object(SCRIPT, "begin_web_download", return_value=True), \
                 patch.object(SCRIPT.threading, "Thread", ThreadStub), \
                 patch.object(SCRIPT, "redownload_tracked", return_value=True) as redownload:
                video_response = post({"video_id": "video1"})
                codec_response = post({"video_id": "audio1", "codec": "wav"})
            self.assertEqual(video_response["status"], 200)
            self.assertEqual(redownload.call_args.kwargs['options']['quality'], '1080p')
            self.assertEqual(codec_response["status"], 400)
            self.assertNotEqual(SCRIPT.GLOBAL_DOWNLOAD_STATE["status"], "downloading")

    def test_unknown_history_reconciliation_classifies_present_and_audits_missing(self):
        with tempfile.TemporaryDirectory() as tmp:
            audio_root = os.path.join(tmp, 'audio')
            video_root = os.path.join(tmp, 'video')
            os.makedirs(audio_root); os.makedirs(video_root)
            present = os.path.join(video_root, 'Known Video.mp4')
            with open(present, 'wb') as f: f.write(b'video')
            archive = os.path.join(audio_root, 'download_history.json')
            deleted = os.path.join(audio_root, 'deleted_history.json')
            SCRIPT.save_archive(archive, {'entries': {
                'present': {'title': 'Known Video', 'media_kind': None, 'primary_file': present, 'files': [present]},
                'missing': {'title': 'Missing Video', 'media_kind': None, 'primary_file': os.path.join(video_root, 'gone.mp4'), 'files': [os.path.join(video_root, 'gone.mp4')]},
                'stale': {'title': 'Known Video', 'media_kind': 'video', 'primary_file': os.path.join(video_root, 'old-name.mp4'), 'files': [os.path.join(video_root, 'old-name.mp4')]},
                'known_missing': {'title': 'Also Missing', 'media_kind': 'video', 'primary_file': os.path.join(video_root, 'also-gone.mp4'), 'files': [os.path.join(video_root, 'also-gone.mp4')]},
            }})
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'DELETED_HISTORY_JSON', deleted), \
                 patch.object(SCRIPT, 'VIDEO_DIR', video_root), \
                 patch.object(SCRIPT, 'AUDIO_DIR', audio_root), \
                 patch.object(SCRIPT, 'ARCHIVE_TXT_AUDIO', os.path.join(audio_root, 'archive_audio.txt')), \
                 patch.object(SCRIPT, 'ARCHIVE_TXT_VIDEO', os.path.join(video_root, 'archive_video.txt')), \
                 patch.object(SCRIPT, 'LEGACY_ARCHIVE_TXT', os.path.join(audio_root, 'archive.txt')):
                result = SCRIPT.reconcile_unknown_history_entries()
            current = SCRIPT.load_archive(archive)['entries']
            self.assertEqual(current['present']['media_kind'], 'video')
            self.assertEqual(current['stale']['primary_file'], present)
            self.assertNotIn('missing', current)
            self.assertEqual(result, {'classified': 2, 'moved': 2})
            tombstones = SCRIPT.load_deleted_history(deleted)['entries']
            self.assertEqual({row['video_id'] for row in tombstones}, {'missing', 'known_missing'})

    def test_video_download_enables_subtitles_in_dedicated_folder(self):
        with tempfile.TemporaryDirectory() as tmp:
            captured = {}
            class FakeYDL:
                def __init__(self, options): captured['options'] = options
                def __enter__(self): return self
                def __exit__(self, *args): return False
                def download(self, urls): captured['urls'] = urls
            archive = os.path.join(tmp, 'download_history.json')
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'VIDEO_DIR', os.path.join(tmp, 'videos')), \
                 patch.object(SCRIPT, 'AUDIO_DIR', os.path.join(tmp, 'audio')), \
                 patch.object(SCRIPT, 'check_ffmpeg_available', return_value=True), \
                 patch.object(SCRIPT.yt_dlp, 'YoutubeDL', FakeYDL), \
                 patch.object(SCRIPT, 'send_alert_notification', return_value=True):
                self.assertTrue(SCRIPT.download_youtube('https://youtu.be/vid123', SCRIPT.MEDIA_TYPE_VIDEO, {'verbosity': SCRIPT.VERBOSITY_QUIET, 'force_redownload': True}))
            options = captured['options']
            self.assertTrue(options['writesubtitles'])
            self.assertTrue(options['writeautomaticsub'])
            self.assertEqual(options['paths']['subtitle'], os.path.join(tmp, 'videos', 'Subtitles'))
            self.assertIn('subtitle', options['outtmpl'])
            self.assertTrue(options['overwrites'])
            self.assertIsNone(options['download_archive'])

    def test_gui_deleted_view_returns_tombstone_summaries(self):
        with tempfile.TemporaryDirectory() as tmp:
            deleted = os.path.join(tmp, 'deleted_history.json')
            SCRIPT.save_deleted_history({'schema_version': 1, 'entries': [{
                'video_id': 'old1', 'deleted_at': '2026-12-03T10:00:00Z',
                'reason': 'missing_media_during_history_reconciliation',
                'entry': {'title': 'Old video', 'media_kind': None, 'primary_file': '/missing/old.mp4'},
            }]}, deleted)
            response = {}
            handler = object.__new__(SCRIPT.WebUIHandler)
            handler.path = '/api/deleted'
            handler.send_json = lambda data, status=200: response.update(data=data, status=status)
            with patch.object(SCRIPT, 'DELETED_HISTORY_JSON', deleted):
                handler.do_GET()
            self.assertEqual(response['data'][0]['video_id'], 'old1')
            self.assertEqual(response['data'][0]['media_kind'], 'video')
            self.assertIn('Deleted', SCRIPT.INDEX_HTML)

    def test_web_download_forwards_audio_flags_and_restores_alert_environment(self):
        import io
        response = {}
        payload = {
            "url": "https://youtu.be/example", "media_type": "2", "quality": "128k",
            "codec": "mp3", "compact": False, "no_musicbrainz": True,
            "auto_po_token": True, "po_token": "web.gvs+token", "no_alerts": True,
        }
        body = json.dumps(payload).encode()
        handler = object.__new__(SCRIPT.WebUIHandler)
        handler.path = "/api/download"
        handler.headers = {"Content-Length": str(len(body))}
        handler.rfile = io.BytesIO(body)
        handler.send_json = lambda data, status=200: response.update(data=data, status=status)

        class InlineThread:
            def __init__(self, target, **_kwargs): self.target = target
            def start(self): self.target()

        def fake_download(_url, _media_type, options):
            self.assertEqual(os.environ.get("YTDL_NO_ALERTS"), "1")
            self.assertEqual(options["po_token"], "web.gvs+token")
            return True

        old_state = dict(SCRIPT.GLOBAL_DOWNLOAD_STATE)
        old_alerts = os.environ.get("YTDL_NO_ALERTS")
        try:
            with patch.object(SCRIPT.threading, "Thread", InlineThread), \
                 patch.object(SCRIPT, "resolve_po_token", return_value="web.gvs+token"), \
                 patch.object(SCRIPT, "download_youtube", side_effect=fake_download) as download, \
                 patch.dict(os.environ, {"YTDL_NO_ALERTS": "0"}, clear=False):
                handler.do_POST()
            self.assertEqual(response["status"], 200)
            options = download.call_args.args[2]
            self.assertEqual(options["codec"], "mp3")
            self.assertFalse(options["compact"])
            self.assertTrue(options["no_musicbrainz"])
            self.assertTrue(options["auto_po_token"])
            self.assertEqual(os.environ.get("YTDL_NO_ALERTS"), old_alerts)
        finally:
            SCRIPT.GLOBAL_DOWNLOAD_STATE.update(old_state)
            if old_alerts is None:
                os.environ.pop("YTDL_NO_ALERTS", None)
            else:
                os.environ["YTDL_NO_ALERTS"] = old_alerts

    def test_lyrics_output_path_mirrors_mpdmusic_and_blocks_parent_escape(self):
        import sync_lyrics
        with tempfile.TemporaryDirectory() as tmp:
            yt_root = os.path.join(tmp, "Yt-Music")
            mpd_root = os.path.join(tmp, "mpd", "music")
            lyrics_root = os.path.join(tmp, "mpd", "lyrics")
            yt_track = os.path.join(yt_root, "Artist", "Track.opus")
            mpd_track = os.path.join(mpd_root, "Other", "Track.mp3")
            external_track = os.path.join(tmp, "outside", "Track.mp3")
            self.assertEqual(
                sync_lyrics.lyrics_output_path(yt_track, yt_root, mpd_root, lyrics_root),
                os.path.join(lyrics_root, "Yt-Music", "Artist", "Track.lrc"),
            )
            self.assertEqual(
                sync_lyrics.lyrics_output_path(mpd_track, yt_root, mpd_root, lyrics_root),
                os.path.join(lyrics_root, "Other", "Track.lrc"),
            )
            outside_result = sync_lyrics.lyrics_output_path(external_track, yt_root, mpd_root, lyrics_root)
            self.assertEqual(outside_result, os.path.join(lyrics_root, "Track.lrc"))
            self.assertTrue(os.path.commonpath([lyrics_root, outside_result]) == lyrics_root)

    def test_main_routes_to_web_gui(self):
        with patch.object(SCRIPT, "start_web_server") as mock_server:
            code = SCRIPT.main(["--web", "--no-browser", "--port", "9999"])
            self.assertEqual(code, 0)
            mock_server.assert_called_once_with(port=9999, open_browser=False)

    def test_main_routes_to_edit_metadata(self):
        with patch.object(SCRIPT.subprocess, "run", return_value=type("R", (), {"returncode": 0})()) as mock_run:
            code = SCRIPT.main(["--edit-metadata", "/tmp/sample.mp3"])
            self.assertEqual(code, 0)
            mock_run.assert_called_once()
            self.assertTrue(mock_run.call_args[0][0][0].endswith("edit_metadata.sh"))
            self.assertEqual(mock_run.call_args[0][0][1], "/tmp/sample.mp3")

    def test_main_routes_edit_metadata_dry_run_flag(self):
        with patch.object(SCRIPT.subprocess, "run", return_value=type("R", (), {"returncode": 0})()) as mock_run:
            self.assertEqual(SCRIPT.main(["--edit-metadata", "/tmp/sample.mp3", "--dry-run"]), 0)
            self.assertEqual(mock_run.call_args[0][0][-1], "--dry-run")

    def test_main_backfill_tags_forwards_dry_run(self):
        with patch.object(SCRIPT.subprocess, "run", return_value=type("R", (), {"returncode": 0})()) as mock_run:
            self.assertEqual(SCRIPT.main(["--backfill-tags", "--dry-run"]), 0)
            self.assertIn("--dry-run", mock_run.call_args[0][0])

    def test_cli_batch_and_single_download_dry_runs_do_not_download(self):
        import io
        with tempfile.TemporaryDirectory() as tmp:
            batch = os.path.join(tmp, 'urls.txt')
            with open(batch, 'w', encoding='utf-8') as f:
                f.write('https://youtu.be/one\nhttps://youtu.be/two\n')
            with patch.object(SCRIPT, 'download_youtube') as download, \
                 patch('sys.stdout', new_callable=io.StringIO) as output:
                rc_batch = SCRIPT.main(['-a', '--batch-file', batch, '--dry-run'])
                rc_single = SCRIPT.main(['-v', '--dry-run', 'https://youtu.be/example'])
            self.assertEqual(rc_batch, 0)
            self.assertEqual(rc_single, 0)
            self.assertIn('Would download 2 audio item(s)', output.getvalue())
            self.assertIn('Would download video: https://youtu.be/example', output.getvalue())
            download.assert_not_called()

    def test_cli_history_media_dry_runs_never_download_or_change_art(self):
        import io
        with tempfile.TemporaryDirectory() as tmp:
            media = os.path.join(tmp, 'track.opus')
            with open(media, 'wb') as f: f.write(b'audio')
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {'audio1': {
                'title': 'Track', 'media_kind': 'audio', 'primary_file': media, 'files': [media],
            }}})
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'ensure_history_paths_repaired'), \
                 patch.object(SCRIPT, 'redownload_tracked') as redownload, \
                 patch.object(SCRIPT, 'redownload_cover_art') as artwork, \
                 patch.object(SCRIPT, 'download_subtitles_tracked') as subtitles, \
                 patch('sys.stdout', new_callable=io.StringIO) as output:
                self.assertEqual(SCRIPT.main(['--redownload', '--id', 'audio1', '--dry-run']), 0)
                self.assertEqual(SCRIPT.main(['--redownload-cover', '--id', 'audio1', '--dry-run']), 0)
                self.assertEqual(SCRIPT.main(['--download-subs', '--id', 'audio1', '--dry-run']), 0)
            redownload.assert_not_called()
            artwork.assert_not_called()
            subtitles.assert_not_called()
            rendered = output.getvalue()
            self.assertIn('Would redownload audio', rendered)
            self.assertIn('Would refresh embedded audio cover', rendered)
            self.assertIn('Would fetch en subtitles', rendered)

    def test_parse_args_help(self):
        with patch("sys.argv", ["script_name", "--help"]):
            with self.assertRaises(SystemExit) as cm:
                SCRIPT.parse_args()
            self.assertEqual(cm.exception.code, 0)

    def test_audio_codec_metadata_and_square_art_options(self):
        with tempfile.TemporaryDirectory() as tmp:
            video_dir = os.path.join(tmp, "videos")
            audio_dir = os.path.join(tmp, "audio")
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
                 patch.object(SCRIPT, "ARCHIVE_JSON", os.path.join(audio_dir, "download_history.json")), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_AUDIO", os.path.join(audio_dir, "archive_audio.txt")), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_VIDEO", os.path.join(video_dir, "archive_video.txt")), \
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", os.path.join(audio_dir, "archive.txt")), \
                 patch.object(SCRIPT, "_refresh_mpd_database"), \
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube(
                    "https://example.com/watch?v=123",
                    "2",
                    {"quality": "192k", "codec": "opus"},
                )

            opts = captured["opts"]
            ffmpeg_pp = next(pp for pp in opts["postprocessors"] if pp.get("key") == "FFmpegExtractAudio")
            self.assertEqual(ffmpeg_pp["preferredcodec"], "opus")
            self.assertTrue(any(pp.get("key") == "MetadataParser" for pp in opts["postprocessors"]))
            self.assertIn("EmbedThumbnail+ffmpeg_o", opts["postprocessor_args"])

            with patch.object(SCRIPT, "VIDEO_DIR", video_dir), \
                 patch.object(SCRIPT, "AUDIO_DIR", audio_dir), \
                 patch.object(SCRIPT, "ARCHIVE_JSON", os.path.join(audio_dir, "download_history.json")), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_AUDIO", os.path.join(audio_dir, "archive_audio.txt")), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_VIDEO", os.path.join(video_dir, "archive_video.txt")), \
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", os.path.join(audio_dir, "archive.txt")), \
                 patch.object(SCRIPT, "_refresh_mpd_database"), \
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube("https://example.com/watch?v=123", "2", {"compact": True})
            c_opts = captured["opts"]
            c_pp = next(pp for pp in c_opts["postprocessors"] if pp.get("key") == "FFmpegExtractAudio")
            self.assertEqual(c_pp["preferredcodec"], "opus")
            self.assertEqual(c_pp["preferredquality"], "128")
            self.assertIn("scale='min(600,iw)'", c_opts["postprocessor_args"]["EmbedThumbnail+ffmpeg_o"][1])

    def test_write_mpd_playlist_and_refresh_mpd_database(self):
        with tempfile.TemporaryDirectory() as tmp:
            audio_dir = os.path.join(tmp, "Yt-Music")
            playlist_dir = os.path.join(tmp, "mpd_playlists")
            os.makedirs(os.path.join(audio_dir, "Cosmere"), exist_ok=True)
            os.makedirs(playlist_dir, exist_ok=True)
            track = os.path.join(audio_dir, "Cosmere", "001 - Kaladin.mp3")

            m3u = SCRIPT._write_mpd_playlist("Cosmere: OST", [track], audio_root=audio_dir, playlist_dir=playlist_dir)
            self.assertIsNotNone(m3u)
            self.assertTrue(m3u.endswith("Cosmere. OST.m3u"))
            with open(m3u, "r", encoding="utf-8") as f:
                self.assertEqual(f.read().strip(), os.path.join("Yt-Music", "Cosmere", "001 - Kaladin.mp3"))

            with patch.object(SCRIPT.shutil, "which", return_value="/opt/homebrew/bin/rmpc"), \
                 patch.object(SCRIPT.subprocess, "run") as mock_run:
                SCRIPT._refresh_mpd_database()
                mock_run.assert_called_once()
                self.assertEqual(mock_run.call_args[0][0], ["rmpc", "update"])

    def test_parse_music_metadata_standard_rules(self):
        cover = SCRIPT.parse_music_metadata(
            "A Thousand Years by Christina Perri | cover by Jada Facer ft. Kyson Facer",
            uploader="Acoustic Channel",
        )
        self.assertEqual(cover["title"], "A Thousand Years (Christina Perri)")
        self.assertEqual(cover["artist"], "Cover Song")
        self.assertEqual(cover["album"], "Cover Song")
        self.assertEqual(cover["album_artist"], "Cover Song")
        self.assertEqual(cover["composer"], "Jada Facer ft. Kyson Facer")

        cosmere = SCRIPT.parse_music_metadata(
            "ANIMAL | The Stormlight Archive (OST) | Dalinar's Theme",
            uploader="Alezeia",
        )
        self.assertEqual(cosmere["album"], "The Stormlight Archive")
        self.assertNotIn("(OST)", cosmere["title"])

        single = SCRIPT.parse_music_metadata(
            "Ashe - Lasso The Moon (Official Visualizer)",
            uploader="Ashe",
            playlist_title="The Girl Of Your Dreams",
        )
        self.assertEqual(single["title"], "Lasso The Moon")
        self.assertEqual(single["artist"], "Ashe")
        self.assertEqual(single["album"], "The Girl Of Your Dreams")

        paren_cover = SCRIPT.parse_music_metadata(
            "BTS - Butter (Acoustic Cover) by Abigail Meredith",
            uploader="Random Channel",
        )
        self.assertEqual(paren_cover["title"], "Butter (BTS)")
        self.assertEqual(paren_cover["artist"], "Cover Song")
        self.assertEqual(paren_cover["album"], "Cover Song")
        self.assertEqual(paren_cover["composer"], "Abigail Meredith")

        oped = SCRIPT.parse_music_metadata(
            "Shangri-la Frontier Season 2 Opening 1 | Queen by LiSA",
            uploader="Crunchyroll",
        )
        self.assertEqual(oped["title"], "Queen")
        self.assertEqual(oped["artist"], "LiSA")
        self.assertEqual(oped["album"], "Shangri-la Frontier Openings & Endings")

        by_artist = SCRIPT.parse_music_metadata("Radiant by David Larsen", uploader="Someone")
        self.assertEqual(by_artist["title"], "Radiant")
        self.assertEqual(by_artist["artist"], "David Larsen")

        # Strict guards: generic uploader rejected, leading track stripped, "Step by Step" not split
        strict = SCRIPT.parse_music_metadata("001 - Step by Step 【Official】", uploader="7clouds")
        self.assertEqual(strict["title"], "Step by Step")
        self.assertEqual(strict["artist"], "Various Artists")

        # Playlist album edition stripping, - Topic stripping, and track numbering
        album_pl = SCRIPT.parse_music_metadata(
            "One Direction - Diana (Audio)",
            uploader="One Direction - Topic",
            playlist_title="One Direction - Midnight Memories (Full Album)",
            playlist_index=3,
        )
        self.assertEqual(album_pl["title"], "Diana")
        self.assertEqual(album_pl["artist"], "One Direction")
        self.assertEqual(album_pl["album"], "Midnight Memories")
        self.assertEqual(album_pl["album_artist"], "One Direction")
        self.assertEqual(album_pl["track"], "03")

        self.assertEqual(SCRIPT.clean_album_title("1989 (Deluxe Edition)", "Taylor Swift"), "1989")
        self.assertEqual(SCRIPT.clean_album_title("Taylor Swift - Red (Taylor's Version) [Super Deluxe]", "Taylor Swift"), "Red (Taylor's Version)")
        self.assertEqual(SCRIPT.clean_album_title("Hybrid Theory (20th Anniversary Edition)"), "Hybrid Theory")

        mashup = SCRIPT.parse_music_metadata(
            "See You Again ⧸ Love Me Like You Do ⧸ Sugar (Acoustic Mashup)",
            uploader="Acoustic Covers",
        )
        self.assertEqual(mashup["title"], "See You Again / Love Me Like You Do / Sugar (Acoustic Mashup)")
        self.assertEqual(mashup["artist"], "Cover Song")
        self.assertEqual(mashup["album"], "Cover Song")
        self.assertEqual(mashup["album_artist"], "Cover Song")

        # LRCLIB lyrics fetch writes .lrc into lyrics_dir
        with tempfile.TemporaryDirectory() as tmp:
            audio_root = os.path.join(tmp, "Yt-Music")
            lyrics_dir = os.path.join(tmp, "lyrics")
            os.makedirs(audio_root, exist_ok=True)
            os.makedirs(lyrics_dir, exist_ok=True)
            song_path = os.path.join(audio_root, "Rasputin.mp3")
            open(song_path, "wb").close()

            lrc_json = json.dumps({"syncedLyrics": "[00:10.00] Hey hey hey"}).encode("utf-8")
            class DummyLrcResp:
                def __enter__(self): return self
                def __exit__(self, *_): return False
                def read(self): return lrc_json

            with patch.object(SCRIPT.urllib.request, "urlopen", return_value=DummyLrcResp()):
                saved = SCRIPT.fetch_and_save_lyrics(
                    song_path,
                    {"title": "Rasputin", "artist": "Boney M", "album": "Nightflight to Venus"},
                    lyrics_dir=lyrics_dir,
                    audio_root=audio_root,
                )
            self.assertIsNotNone(saved)
            self.assertTrue(saved.endswith(os.path.join("Yt-Music", "Rasputin.lrc")))
            with open(saved, "r", encoding="utf-8") as f:
                self.assertIn("[00:10.00] Hey hey hey", f.read())

            # Duration mismatch (> 2s) rejects lrclib syncedLyrics and falls back to YT .vtt -> .lrc
            song2 = os.path.join(audio_root, "IntroVideo.mp3")
            vtt2 = os.path.join(audio_root, "IntroVideo.en.vtt")
            open(song2, "wb").close()
            with open(vtt2, "w", encoding="utf-8") as f:
                f.write("WEBVTT\n\n00:00:15.250 --> 00:00:18.000\n<c>Actual video line</c>\n\n00:00:18.000 --> 00:00:20.000\nActual video line\n")

            mismatch_json = json.dumps({"duration": 180, "syncedLyrics": "[00:01.00] Studio timing"}).encode("utf-8")
            class DummyMismatchResp:
                def __enter__(self): return self
                def __exit__(self, *_): return False
                def read(self): return mismatch_json

            with patch.object(SCRIPT.urllib.request, "urlopen", return_value=DummyMismatchResp()):
                saved2 = SCRIPT.fetch_and_save_lyrics(
                    song2,
                    {"title": "IntroVideo", "artist": "Some Artist"},
                    lyrics_dir=lyrics_dir,
                    audio_root=audio_root,
                    duration=195,
                )
            self.assertIsNotNone(saved2)
            self.assertFalse(os.path.exists(vtt2))
            with open(saved2, "r", encoding="utf-8") as f:
                content2 = f.read()
                self.assertIn("[00:15.25] Actual video line", content2)
                self.assertNotIn("Studio timing", content2)

    def test_musicbrainz_resolution_tiers_and_review_queue(self):
        # Tier 1: yt-dlp structured track + album bypasses MusicBrainz
        with patch.object(SCRIPT, "lookup_musicbrainz_metadata") as mock_mb:
            meta, src = SCRIPT.resolve_music_metadata(
                {"track": "Rasputin", "artist": "Boney M", "album": "Nightflight to Venus", "genre": "Disco", "webpage_url": "https://youtu.be/xyz"},
                use_musicbrainz=True,
            )
            self.assertEqual(src, "yt_dlp")
            self.assertEqual(meta["album"], "Nightflight to Venus")
            self.assertEqual(meta["genre"], "Disco")
            self.assertEqual(meta["comment"], "https://youtu.be/xyz")
            mock_mb.assert_not_called()

    def test_duplicate_guard_and_confirm_downloaded_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            existing = os.path.join(tmp, "Rasputin.mp3")
            open(existing, "wb").close()
            entries = {
                "v1": {"media_kind": "audio", "title": "Boney M - Rasputin (Lyrics)", "primary_file": existing}
            }
            dup = SCRIPT.find_duplicate_audio_entry("Boney M - Rasputin (Official Video)", entries)
            self.assertIsNotNone(dup)
            self.assertEqual(dup["primary_file"], existing)

            tagged = [(existing, {"title": "Rasputin", "artist": "Boney M", "album": "Nightflight to Venus", "genre": "Pop"}, "musicbrainz")]
            with patch.object(SCRIPT.subprocess, "run") as mock_run:
                SCRIPT.confirm_downloaded_metadata(tagged, input_fn=lambda _p: "e")
                mock_run.assert_called_once()
                self.assertTrue(mock_run.call_args[0][0][0].endswith("edit_metadata.sh"))

        # Tier 2: MusicBrainz API response with score >= 85 and proper User-Agent
        mb_payload = json.dumps({
            "recordings": [{
                "score": 96,
                "title": "Rasputin",
                "artist-credit": [{"name": "Boney M."}],
                "releases": [{
                    "status": "Official",
                    "title": "Nightflight to Venus",
                    "date": "1978-07-28",
                    "release-group": {"primary-type": "Album"},
                }],
            }]
        }).encode("utf-8")

        class DummyResp:
            def __init__(self, raw): self._raw = raw
            def __enter__(self): return self
            def __exit__(self, *_): return False
            def read(self): return self._raw

        captured_req = {}
        def fake_urlopen(req, timeout=5):
            captured_req["ua"] = req.get_header("User-agent")
            return DummyResp(mb_payload)

        with patch.object(SCRIPT.urllib.request, "urlopen", fake_urlopen), \
             patch.object(SCRIPT, "_LAST_MB_CALL_TS", 0.0):
            meta, src = SCRIPT.resolve_music_metadata({"title": "Boney M - Rasputin (Lyrics)", "uploader": "7clouds"})
            self.assertEqual(src, "musicbrainz")
            self.assertEqual(meta["album"], "Nightflight to Venus")
            self.assertEqual(meta["artist"], "Boney M.")
            self.assertIn("yt-downloader/", captured_req["ua"])

        # Tier 3 + review_metadata: unresolved entry recorded, then resolved/kept/manual on review
        with tempfile.TemporaryDirectory() as tmp:
            review_file = os.path.join(tmp, "metadata_review.json")
            f1 = os.path.join(tmp, "song1.mp3")
            f2 = os.path.join(tmp, "song2.mp3")
            f3 = os.path.join(tmp, "song3.mp3")
            for p in (f1, f2, f3):
                open(p, "wb").close()

            with patch.object(SCRIPT, "lookup_musicbrainz_metadata", return_value=None), \
                 patch.object(SCRIPT, "_write_audio_tags", return_value=True), \
                 patch.object(SCRIPT, "check_ffmpeg_available", return_value=True):
                SCRIPT._apply_standard_audio_tags(f1, {"title": "Song 1"}, use_musicbrainz=True, review_path=review_file)
                SCRIPT._apply_standard_audio_tags(f2, {"title": "Song 2"}, use_musicbrainz=True, review_path=review_file)
                SCRIPT._apply_standard_audio_tags(f3, {"title": "Song 3"}, use_musicbrainz=True, review_path=review_file)

            self.assertEqual(len(SCRIPT._load_metadata_review(review_file)), 3)

            # On review: f1 resolves via MB, f2 manual edit, f3 kept
            answers = iter(["m", "Custom Song 2", "Real Artist", "Real Album", "", "", "k"])
            def fake_mb(title, artist=None):
                if title == "Song 1":
                    return {"title": "Song 1", "artist": "MB Artist", "album": "MB Album", "album_artist": "MB Artist", "composer": ""}
                return None

            with patch.object(SCRIPT, "lookup_musicbrainz_metadata", fake_mb), \
                 patch.object(SCRIPT, "_write_audio_tags", return_value=True), \
                 patch.object(SCRIPT, "_refresh_mpd_database") as mock_refresh:
                SCRIPT.review_metadata(review_path=review_file, input_fn=lambda _p: next(answers))
                mock_refresh.assert_called_once()

            remaining = SCRIPT._load_metadata_review(review_file)
            self.assertEqual(len(remaining), 1)
            self.assertEqual(remaining[0]["file"], os.path.normpath(f3))
            self.assertTrue(any(name.startswith('song2.mp3.review-metadata.bak.') for name in os.listdir(os.path.join(tmp, '.pyytdl_backups'))))

    def test_download_youtube_defaults_to_compact_opus_and_supports_no_compact(self):
        with tempfile.TemporaryDirectory() as tmp:
            video_dir = os.path.join(tmp, "videos")
            audio_dir = os.path.join(tmp, "audio")
            os.makedirs(video_dir, exist_ok=True)
            os.makedirs(audio_dir, exist_ok=True)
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
                 patch.object(SCRIPT, "ARCHIVE_JSON", os.path.join(audio_dir, "download_history.json")), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_AUDIO", os.path.join(audio_dir, "archive_audio.txt")), \
                 patch.object(SCRIPT, "ARCHIVE_TXT_VIDEO", os.path.join(video_dir, "archive_video.txt")), \
                 patch.object(SCRIPT, "LEGACY_ARCHIVE_TXT", os.path.join(audio_dir, "archive.txt")), \
                 patch.object(SCRIPT, "_refresh_mpd_database"), \
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", DummyYDL):
                SCRIPT.download_youtube("https://example.com/watch?v=123", "2", {})
                d_opts = captured["opts"]
                d_pp = next(pp for pp in d_opts["postprocessors"] if pp.get("key") == "FFmpegExtractAudio")
                self.assertEqual(d_pp["preferredcodec"], "opus")
                self.assertEqual(d_pp["preferredquality"], "128")
                self.assertIn("scale='min(600,iw)'", d_opts["postprocessor_args"]["EmbedThumbnail+ffmpeg_o"][1])

                SCRIPT.download_youtube("https://example.com/watch?v=123", "2", {"compact": False})
                n_opts = captured["opts"]
                n_pp = next(pp for pp in n_opts["postprocessors"] if pp.get("key") == "FFmpegExtractAudio")
                self.assertEqual(n_pp["preferredcodec"], "mp3")
                self.assertEqual(n_pp["preferredquality"], "320")
                self.assertNotIn("scale='min(600,iw)'", n_opts["postprocessor_args"]["EmbedThumbnail+ffmpeg_o"][1])

    def test_optimizer_reports_progress_when_stdout_is_not_a_terminal(self):
        import contextlib
        import io
        import optimize_library
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            line = optimize_library.render_progress(1, 2, 'track.mp3', 1024 * 1024, is_tty=False)
        self.assertIn('1/2', line)
        self.assertIn('track.mp3', output.getvalue())

    def test_optimize_library_dry_run_and_to_opus_savings(self):
        import io
        import shutil
        import sys
        import types
        from contextlib import redirect_stdout
        import optimize_library

        with tempfile.TemporaryDirectory() as tmp:
            mp3_path = os.path.join(tmp, "track.mp3")
            with open(mp3_path, "wb") as f:
                f.write(b"x" * 10000)
            with open(os.path.join(tmp, "already.opus"), "wb") as f:
                f.write(b"z" * 5000)
            hist_path = os.path.join(tmp, "download_history.json")
            SCRIPT.save_archive(hist_path, {
                "entries": {
                    "vid1": {
                        "url": "https://www.youtube.com/watch?v=vid1",
                        "primary_file": mp3_path,
                        "files": [mp3_path],
                    }
                }
            })

            with patch.object(optimize_library, "MUSIC_DIR", tmp), \
                 patch.object(sys, "argv", ["optimize_library.py", "--to-opus", "--dry-run"]):
                buf = io.StringIO()
                with redirect_stdout(buf):
                    optimize_library.main()
            out = buf.getvalue()
            self.assertIn("optimized=1", out)
            self.assertIn("projected_saved=", out)
            self.assertTrue(os.path.exists(mp3_path))

            # Declining confirmation leaves MP3 untouched
            with patch.object(optimize_library, "MUSIC_DIR", tmp), \
                 patch("builtins.input", return_value="n"), \
                 patch.object(sys, "argv", ["optimize_library.py", "--to-opus"]):
                buf = io.StringIO()
                with redirect_stdout(buf):
                    optimize_library.main()
            self.assertIn("Cancelled.", buf.getvalue())
            self.assertTrue(os.path.exists(mp3_path))

            calls = []
            def fake_run(cmd, **_kwargs):
                calls.append(cmd)
                if cmd and cmd[0] == "ffmpeg":
                    with open(cmd[-1], "wb") as f:
                        f.write(b"y" * 4000)
                return types.SimpleNamespace(returncode=0, stdout="", stderr="")

            with patch.object(optimize_library, "MUSIC_DIR", tmp), \
                 patch.object(optimize_library, "verify_opus_file", return_value=True), \
                 patch.object(optimize_library.shutil, "which", return_value=None), \
                 patch.object(optimize_library.subprocess, "run", fake_run), \
                 patch("builtins.input", return_value="n"), \
                 patch.object(sys, "argv", ["optimize_library.py", "--to-opus", "--yes"]):
                buf = io.StringIO()
                with redirect_stdout(buf):
                    optimize_library.main()
            out = buf.getvalue()
            opus_path = os.path.join(tmp, "track.opus")
            self.assertIn("optimized=1", out)
            self.assertIn("saved=", out)
            self.assertIn("Backup created:", out)
            self.assertIn("Backup kept at:", out)
            backup_dir = os.path.join(tmp, ".pyytdl_backups")
            bak_dirs = [p for p in os.listdir(backup_dir) if p.startswith("library.optimize-library.bak.")]
            self.assertEqual(len(bak_dirs), 1)
            shutil.rmtree(os.path.join(backup_dir, bak_dirs[0]), ignore_errors=True)
            self.assertFalse(os.path.exists(mp3_path))
            self.assertTrue(os.path.exists(opus_path))
            self.assertIn(["rmpc", "update"], calls)
            updated = SCRIPT.load_archive(hist_path)["entries"]["vid1"]
            self.assertEqual(updated["primary_file"], os.path.normpath(opus_path))
            self.assertEqual(updated["files"], [os.path.normpath(opus_path)])
            bar = optimize_library.render_progress(1, 2, "track.mp3", 1024 * 1024, is_tty=False)
            self.assertIn("1/2 ( 50%)", bar)
            self.assertIn("saved", bar)

    def test_optimizer_retains_source_when_history_update_fails(self):
        import io
        import sys
        import types
        import optimize_library
        from contextlib import redirect_stderr, redirect_stdout

        with tempfile.TemporaryDirectory() as tmp:
            source = os.path.join(tmp, "track.mp3")
            with open(source, "wb") as f:
                f.write(b"source-audio" * 100)
            archive = os.path.join(tmp, "download_history.json")
            SCRIPT.save_archive(archive, {"entries": {"vid1": {"primary_file": source, "files": [source]}}})

            def fake_run(cmd, **_kwargs):
                if cmd and cmd[0] == "ffmpeg":
                    with open(cmd[-1], "wb") as f:
                        f.write(b"converted-audio")
                return types.SimpleNamespace(returncode=0, stdout="", stderr="")

            def fake_probe(path):
                streams = [{"codec_type": "audio"}]
                if path.endswith(".mp3") or path.endswith(".opus"):
                    streams.append({"codec_type": "video", "disposition": {"attached_pic": 1}})
                return streams

            with patch.object(optimize_library, "MUSIC_DIR", tmp), \
                 patch.object(optimize_library, "probe_streams", side_effect=fake_probe), \
                 patch.object(optimize_library, "verify_opus_file", return_value=True), \
                 patch.object(optimize_library, "verify_embedded_cover", return_value=True), \
                 patch.object(optimize_library, "preserve_mp3_cover_to_opus", return_value=True), \
                 patch.object(optimize_library.shutil, "which", return_value=None), \
                 patch.object(optimize_library.subprocess, "run", side_effect=fake_run), \
                 patch.object(optimize_library.os, "replace", side_effect=OSError("disk error")), \
                 patch.object(sys, "argv", ["optimize_library.py", "--to-opus", "--yes"]):
                out, err = io.StringIO(), io.StringIO()
                with redirect_stdout(out), redirect_stderr(err):
                    optimize_library.main()

            self.assertTrue(os.path.exists(source))
            self.assertFalse(os.path.exists(os.path.join(tmp, "track.opus")))
            self.assertEqual(SCRIPT.load_archive(archive)["entries"]["vid1"]["primary_file"], os.path.normpath(source))
            self.assertIn("History update failed", err.getvalue())

    def test_repair_history_updates_stale_mp3_paths_and_keeps_backup(self):
        import optimize_library
        with tempfile.TemporaryDirectory() as tmp:
            old_mp3 = os.path.join(tmp, "track.mp3")
            opus = os.path.join(tmp, "track.opus")
            with open(opus, "wb") as f:
                f.write(b"opus")
            archive = os.path.join(tmp, "download_history.json")
            original = {"schema_version": 2, "entries": {"vid1": {
                "primary_file": old_mp3, "files": [old_mp3], "title": "Track"
            }}}
            with open(archive, "w", encoding="utf-8") as f:
                json.dump(original, f)
            with open(archive, "rb") as f:
                original_bytes = f.read()

            changes, backup = optimize_library.repair_history_archive(archive, tmp)

            self.assertEqual(changes, 2)
            self.assertTrue(os.path.isfile(backup))
            with open(backup, "rb") as f:
                self.assertEqual(f.read(), original_bytes)
            with open(archive, encoding="utf-8") as f:
                repaired = json.load(f)
            self.assertEqual(repaired["entries"]["vid1"]["primary_file"], opus)
            self.assertEqual(repaired["entries"]["vid1"]["files"], [opus])
            self.assertEqual(optimize_library.count_stale_audio_paths(repaired["entries"], tmp), 0)

    def test_repair_history_dry_run_does_not_change_archive_or_make_backup(self):
        import optimize_library
        with tempfile.TemporaryDirectory() as tmp:
            archive = os.path.join(tmp, "download_history.json")
            old_mp3 = os.path.join(tmp, "track.mp3")
            with open(os.path.splitext(old_mp3)[0] + ".opus", "wb") as f:
                f.write(b"opus")
            with open(archive, "w", encoding="utf-8") as f:
                json.dump({"entries": {"vid1": {"primary_file": old_mp3}}}, f)
            with open(archive, "rb") as f:
                before = f.read()

            changes, backup = optimize_library.repair_history_archive(archive, tmp, dry_run=True)

            self.assertEqual(changes, 1)
            self.assertIsNone(backup)
            with open(archive, "rb") as f:
                self.assertEqual(f.read(), before)
            self.assertFalse(os.path.exists(os.path.join(tmp, ".pyytdl_backups")))
            self.assertEqual([name for name in os.listdir(tmp) if ".bak." in name], [])

    def test_redownload_cover_art_thumbnail_and_timestamp(self):
        import types
        with tempfile.TemporaryDirectory() as tmp:
            opus_path = os.path.join(tmp, "track.opus")
            mp3_hist_path = os.path.join(tmp, "track.mp3")
            untracked_path = os.path.join(tmp, "other.opus")
            open(opus_path, "wb").close()
            open(untracked_path, "wb").close()
            archive_json = os.path.join(tmp, "download_history.json")
            SCRIPT.save_archive(archive_json, {
                "entries": {
                    "vid123": {
                        "url": "https://www.youtube.com/watch?v=vid123",
                        "primary_file": mp3_hist_path,
                        "files": [mp3_hist_path],
                    }
                }
            })

            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "check_ffmpeg_available", return_value=True):
                self.assertFalse(SCRIPT.redownload_cover_art(target=untracked_path))

            ffmpeg_cmds = []
            def fake_ffmpeg(cmd, **_kwargs):
                ffmpeg_cmds.append(cmd)
                open(cmd[-1], "wb").close()
                return types.SimpleNamespace(returncode=0, stdout="", stderr="")

            class ThumbYDL:
                def __init__(self, opts):
                    self.opts = opts
                def download(self, _urls):
                    thumb_path = self.opts["outtmpl"].replace("%(ext)s", "webp")
                    open(thumb_path, "wb").close()
                def extract_info(self, _url, download=False):
                    return {"url": "https://cdn.example/video.mp4"}

            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "check_ffmpeg_available", return_value=True), \
                 patch.object(SCRIPT.yt_dlp, "YoutubeDL", ThumbYDL), \
                 patch.object(SCRIPT.subprocess, "run", fake_ffmpeg), \
                 patch.object(SCRIPT, "_embed_cover_art", return_value=True) as mock_embed, \
                 patch.object(SCRIPT, "_refresh_mpd_database") as mock_refresh:
                self.assertTrue(SCRIPT.redownload_cover_art(target=opus_path))
                mock_embed.assert_called_once()
                mock_refresh.assert_called_once()

                ffmpeg_cmds.clear()
                mock_embed.reset_mock()
                mock_refresh.reset_mock()
                self.assertTrue(SCRIPT.redownload_cover_art(target=opus_path, timestamp="01:23", confirm=False))
                self.assertTrue(any("-ss" in c and "01:23" in c and "https://cdn.example/video.mp4" in c for c in ffmpeg_cmds))
                mock_embed.assert_called_once()
                mock_refresh.assert_called_once()

                mock_embed.reset_mock()
                with patch.object(SCRIPT.shutil, "which", return_value=None):
                    self.assertFalse(SCRIPT.redownload_cover_art(target=opus_path, timestamp="01:23", confirm=True, input_fn=lambda _p: "n"))
                mock_embed.assert_not_called()

            parsed = SCRIPT.parse_args(["--redownload-cover", "--timestamp", "01:23", opus_path])
            self.assertTrue(parsed.redownload_cover)
            self.assertEqual(parsed.timestamp, "01:23")
            self.assertEqual(parsed.url, opus_path)

            opt_args = SCRIPT.parse_args(["--optimize-library", "--dry-run"])
            self.assertTrue(opt_args.optimize_library)
            self.assertTrue(opt_args.dry_run)
            with patch.object(SCRIPT.subprocess, "run", return_value=types.SimpleNamespace(returncode=0)) as mock_sub:
                rc = SCRIPT.main(["--optimize-library", "--dry-run"])
                self.assertEqual(rc, 0)
                called_cmd = mock_sub.call_args[0][0]
                self.assertTrue(called_cmd[1].endswith("optimize_library.py"))
                self.assertIn("--to-opus", called_cmd)
                self.assertIn("--dry-run", called_cmd)

            with patch.object(SCRIPT.subprocess, "run", return_value=types.SimpleNamespace(returncode=0)) as mock_sync:
                rc = SCRIPT.main(["--sync-lyrics", "--dry-run"])
                self.assertEqual(rc, 0)
                sync_cmd = mock_sync.call_args[0][0]
                self.assertTrue(sync_cmd[1].endswith("sync_lyrics.py"))
                self.assertIn("--dry-run", sync_cmd)

    def test_send_alert_notification(self):
        import types
        with patch.dict(os.environ, {"YTDL_NO_ALERTS": ""}, clear=False), \
             patch.object(SCRIPT.os.path, "exists", return_value=True), \
             patch.object(SCRIPT.subprocess, "run", return_value=types.SimpleNamespace(returncode=0)) as mock_run:
            ok = SCRIPT.send_alert_notification("Saved 10 MB")
        self.assertTrue(ok)
        cmd = mock_run.call_args[0][0]
        self.assertEqual(cmd[0], "zsh")
        self.assertIn("alert", cmd[2])
        self.assertEqual(cmd[-1], "Saved 10 MB")
        with patch.dict(os.environ, {"YTDL_NO_ALERTS": "1"}, clear=False):
            self.assertFalse(SCRIPT.send_alert_notification("Suppressed"))
        self.assertTrue(SCRIPT.parse_args(["--no-alerts"]).no_alerts)

    def test_redownload_tracked_via_history(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive_json = os.path.join(tmp, "download_history.json")
            opus_path = os.path.join(tmp, "track.opus")
            open(opus_path, "wb").close()
            SCRIPT.save_archive(archive_json, {
                "entries": {
                    "vid999": {
                        "url": "https://www.youtube.com/watch?v=vid999",
                        "media_kind": "audio",
                        "primary_file": opus_path,
                        "files": [opus_path],
                    }
                }
            })
            with patch.object(SCRIPT, "ARCHIVE_JSON", archive_json), \
                 patch.object(SCRIPT, "remove_video_ids_from_archive_files") as mock_rm, \
                 patch.object(SCRIPT, "download_youtube", return_value=True) as mock_dl:
                self.assertFalse(SCRIPT.redownload_tracked(target=os.path.join(tmp, "missing.opus")))
                self.assertTrue(SCRIPT.redownload_tracked(target=opus_path, options={"compact": False}))
                mock_rm.assert_not_called()
                called_options = mock_dl.call_args.args[2]
                self.assertFalse(called_options['compact'])
                self.assertEqual(called_options['output_dir'], tmp)
                self.assertTrue(called_options['force_redownload'])
                self.assertTrue(any(name.startswith('track.opus.redownload.bak.') for name in os.listdir(os.path.join(tmp, '.pyytdl_backups'))))
            self.assertTrue(SCRIPT.parse_args(["--redownload", "--no-compact", opus_path]).redownload)

    def test_redownload_tracked_selects_video_workflow(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = os.path.join(tmp, 'download_history.json')
            SCRIPT.save_archive(archive, {'entries': {
                'vidvideo': {'media_kind': 'video', 'title': 'Movie',
                             'webpage_url': 'https://www.youtube.com/watch?v=vidvideo',
                             'primary_file': os.path.join(tmp, 'Movie.mp4')}
            }})
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'ensure_history_paths_repaired'), \
                 patch.object(SCRIPT, 'download_youtube', return_value=True) as download:
                self.assertTrue(SCRIPT.redownload_tracked(video_id='vidvideo', options={'quality': '720p'}))
            options = download.call_args.args[2]
            self.assertEqual(options['quality'], '720p')
            self.assertTrue(options['force_redownload'])
            self.assertEqual(options['output_dir'], tmp)

    def test_failed_redownload_restores_backed_up_media(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = os.path.join(tmp, 'download_history.json')
            media = os.path.join(tmp, 'saved.mp4')
            with open(media, 'wb') as f: f.write(b'original video')
            SCRIPT.save_archive(archive, {'entries': {'vidfail': {
                'media_kind': 'video', 'primary_file': media, 'files': [media],
                'webpage_url': 'https://www.youtube.com/watch?v=vidfail',
            }}})
            def fail_after_overwrite(*_args):
                with open(media, 'wb') as f: f.write(b'partial download')
                return False
            with patch.object(SCRIPT, 'ARCHIVE_JSON', archive), \
                 patch.object(SCRIPT, 'ensure_history_paths_repaired'), \
                 patch.object(SCRIPT, 'download_youtube', side_effect=fail_after_overwrite):
                self.assertFalse(SCRIPT.redownload_tracked(video_id='vidfail'))
            with open(media, 'rb') as f:
                self.assertEqual(f.read(), b'original video')

    def test_backup_utils_folder_timestamp_collision_and_walk_pruning(self):
        import re
        import backup_utils
        with tempfile.TemporaryDirectory() as tmp:
            sample = os.path.join(tmp, 'song.opus')
            with open(sample, 'wb') as f:
                f.write(b'v1')
            b1 = backup_utils.create_timestamped_backup(sample, operation='Edit Tags')
            self.assertEqual(os.path.dirname(b1), os.path.join(tmp, '.pyytdl_backups'))
            self.assertRegex(
                os.path.basename(b1),
                r'^song\.opus\.edit-tags\.bak\.\d{4}-\d{2}-\d{2}--\d{2}-\d{2}-\d{2}$',
            )
            # Force same-second collision to verify unique suffixing.
            ts = re.search(r'\d{4}-\d{2}-\d{2}--\d{2}-\d{2}-\d{2}$', b1).group(0)
            b2 = backup_utils.build_backup_path(sample, operation='Edit Tags', timestamp=ts)
            self.assertTrue(b2.endswith(f'.{ts}.1'))

            # Verify prune_backup_dirs hides .pyytdl_backups during os.walk.
            seen_files = []
            for _dp, dirs, fns in os.walk(tmp):
                backup_utils.prune_backup_dirs(dirs)
                seen_files.extend(fns)
            self.assertEqual(seen_files, ['song.opus'])

            # Verify restore_backups restores original content.
            with open(sample, 'wb') as f:
                f.write(b'v2')
            backup_utils.restore_backups({sample: b1})
            with open(sample, 'rb') as f:
                self.assertEqual(f.read(), b'v1')

    def test_main_routes_to_tui_with_theme(self):
        with patch.object(SCRIPT, 'launch_tui', return_value=0) as mock_tui:
            rc = SCRIPT.main(['--tui', '--theme', 'cosmere'])
        self.assertEqual(rc, 0)
        mock_tui.assert_called_once_with(theme='cosmere')

if __name__ == "__main__":
    unittest.main()
