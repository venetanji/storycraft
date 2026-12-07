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
    def test_picture_gaps_export_exact_black_frames_and_silence_without_media_files(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            assets = root / "assets"
            assets.mkdir()
            source = assets / "colors.mp4"
            run("ffmpeg", "-v", "error",
                "-f", "lavfi", "-i", "color=red:s=64x64:r=24:d=0.5",
                "-f", "lavfi", "-i", "color=green:s=64x64:r=24:d=1.5",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:d=2",
                "-filter_complex", "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                "-map", "[v]", "-map", "2:a", "-c:v", "libx264", "-threads", "1",
                "-c:a", "aac", str(source))
            clip = {"title": "Source", "kind": "Video", "path": str(source)}
            gap = {"title": "Black gap", "kind": "BlackGap", "source_start": 0., "duration": 12 / 24}
            spec = {"root": str(root), "output": str(root / "exports" / "gaps" / "trailer.mp4"),
                    "fps": 24, "width": 64, "height": 64,
                    "assembly_module": str(ROOT / "vendor/creative-skills/storyboard/lib/assemble.py")}
            movie = exporter.export({**spec, "clips": [
                gap,
                {**clip, "source_start": 0.5, "duration": 12 / 24},
                gap,
                {**clip, "source_start": 0., "duration": 6 / 24},
            ]})
            self.assertEqual([row["frames"] for row in movie["clips"]], [12, 12, 12, 6])
            self.assertEqual(movie["assembly"]["audio_samples"], 84000)
            self.assertEqual(movie["assembly"]["audio_codec"], "alac")
            self.assertTrue(all("path" not in movie["clips"][i] for i in [0, 2]))
            rgb = run("ffmpeg", "-v", "error", "-i", movie["output"], "-an",
                      "-pix_fmt", "rgb24", "-f", "rawvideo", "-")
            stride = 64 * 64 * 3
            self.assertEqual(len(rgb), 42 * stride)
            def pixel(frame):
                start = frame * stride
                return rgb[start:start + 3]
            for i in [0, 11, 24, 35]:
                self.assertLess(max(pixel(i)), 4)
            for i in [12, 23]:
                self.assertGreater(pixel(i)[1], 95)
                self.assertLess(pixel(i)[0], 15)
            for i in [36, 41]:
                self.assertGreater(pixel(i)[0], 220)
                self.assertLess(pixel(i)[2], 20)
            raw = run("ffmpeg", "-v", "error", "-i", movie["output"], "-vn",
                      "-ac", "1", "-ar", "48000", "-f", "s16le", "-")
            samples = [abs(n) for (n,) in struct.iter_unpack("<h", raw)]
            self.assertEqual(len(samples), 84000)
            for start, end in [(0.10, 0.40), (1.10, 1.40)]:
                self.assertLess(max(samples[int(start * 48000):int(end * 48000)]), 30)
            for start, end in [(0.60, 0.90), (1.55, 1.68)]:
                self.assertGreater(max(samples[int(start * 48000):int(end * 48000)]), 1000)
            with self.assertRaisesRegex(ValueError, "must not reference"):
                exporter.export({**spec, "clips": [{**gap, "path": str(source)}]})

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
            codec = run("ffprobe", "-v", "error", "-select_streams", "a:0", "-show_entries",
                        "stream=codec_name", "-of", "csv=p=0", audition["output"])
            self.assertEqual(codec.strip(), b"aac")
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

    def test_scene_locator_is_composited_only_on_its_retained_frames(self):
        with tempfile.TemporaryDirectory(prefix="storycraft locator ") as directory:
            root = Path(directory)
            assets = root / "assets"
            assets.mkdir()
            source = assets / "plate.mp4"
            run("ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=blue:s=480x272:r=24",
                "-t", "4", "-c:v", "libx264", str(source))
            before = hashlib.sha256(source.read_bytes()).digest()
            cue = {"place": "Åsle: %{pts} / Elin's quay", "date": "Winter 1393–94",
                   "offset_frames": 64, "show_frames": 8}
            clip = {"title": "Entry", "kind": "Video", "path": str(source),
                    "source_start": 0., "duration": 64 / 24, "scene_locator": cue}
            output = root / "exports" / "test" / "trailer.mp4"
            spec = {
                "root": str(root), "output": str(output), "clips": [clip],
                "fps": 24, "width": 480, "height": 272,
                "assembly_module": str(ROOT / "vendor/creative-skills/storyboard/lib/assemble.py"),
            }
            manifest = exporter.export(spec)
            self.assertEqual(manifest["clips"][0]["scene_locator"], cue)
            self.assertEqual(manifest["clips"][0]["frames"], 64)
            self.assertEqual(hashlib.sha256(source.read_bytes()).digest(), before)
            self.assertEqual((output.parent / "locator-000-place.txt").read_text(), cue["place"])

            def frame_at(frame):
                return run("ffmpeg", "-v", "error", "-i", str(output),
                           "-vf", f"select=eq(n\\,{frame})", "-frames:v", "1",
                           "-pix_fmt", "rgb24", "-f", "rawvideo", "-")

            def pixel(data, x, y):
                i = (y * 480 + x) * 3
                return tuple(data[i:i+3])

            first, last, hidden = frame_at(0), frame_at(7), frame_at(8)
            self.assertLess(pixel(first, 80, 215)[2], 120)  # card backing
            self.assertLess(pixel(last, 80, 215)[2], 120)
            self.assertGreater(pixel(hidden, 80, 215)[2], 200)
            self.assertGreater(pixel(first, 400, 215)[2], 200)  # outside card
            self.assertTrue(any(min(pixel(first, x, y)) > 145
                                for y in range(195, 220) for x in range(33, 240)))
            with self.assertRaisesRegex(ValueError, "Invalid scene locator"):
                exporter.export({**spec, "clips": [{**clip, "scene_locator": {**cue, "show_frames": 9}}]})


if __name__ == "__main__":
    unittest.main()
