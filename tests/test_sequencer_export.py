"""Integration test: an alternate replaces audio, not the picture or source."""
import hashlib
import importlib.util
import json
import shutil
import struct
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("exporter", ROOT / "scripts/storycraft-export.py")
exporter = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(exporter)


def run(*args):
    return subprocess.check_output(args, stderr=subprocess.PIPE)


@unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "FFmpeg required")
class DialogueExportTests(unittest.TestCase):
    def test_replaces_audio_at_retained_picture_start_and_can_reuse_local_render(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            assets = root / "assets"
            assets.mkdir()
            source = assets / "original.mp4"
            voice = assets / "alternate.wav"
            run("ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=red:s=64x64:r=24",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000",
                "-t", "4", "-c:v", "libx264", "-c:a", "aac", str(source))
            run("ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=48000",
                "-t", "2.67", str(voice))
            before = hashlib.sha256(source.read_bytes()).digest()

            def render(name, clip):
                return exporter.export({
                    "root": str(root), "output": str(root / "exports" / name / "trailer.mp4"),
                    "fps": 24, "width": 64, "height": 64, "clips": [clip],
                    "assembly_module": str(ROOT / "vendor/creative-skills/storyboard/lib/assemble.py"),
                })

            clip = {"title": "First shot", "kind": "Video", "path": str(source),
                    "source_start": 0.5, "duration": 64 / 24, "dialogue_path": str(voice)}
            audition = render("audition", clip)
            self.assertFalse(audition["native_audio_preserved"])
            self.assertEqual(audition["clips"][0]["frames"], 64)
            legacy = render("assembled", {"title": "Accepted", "kind": "Video", "path": audition["output"],
                                         "source_start": 0., "duration": 64 / 24, "local_export": True})
            raw = run("ffmpeg", "-v", "error", "-i", legacy["output"], "-vn", "-ac", "1", "-ar", "48000",
                      "-f", "s16le", "-")
            samples = list(struct.iter_unpack("<h", raw))
            # Measure positive zero crossings after the AAC priming interval.
            mid = [a[0] for a in samples[4800:43200]]
            crossings = sum(a <= 0 < b for a, b in zip(mid, mid[1:]))
            self.assertAlmostEqual(crossings / 0.8, 880, delta=12)
            rgb = run("ffmpeg", "-v", "error", "-i", legacy["output"], "-frames:v", "1",
                      "-pix_fmt", "rgb24", "-f", "rawvideo", "-")
            self.assertGreater(rgb[0], 220)
            self.assertLess(rgb[1], 30)
            self.assertEqual(hashlib.sha256(source.read_bytes()).digest(), before)
            outside = root / "unmanaged.wav"
            shutil.copyfile(voice, outside)
            with self.assertRaisesRegex(ValueError, "local workspace"):
                render("denied", {**clip, "dialogue_path": str(outside)})


if __name__ == "__main__":
    unittest.main()
