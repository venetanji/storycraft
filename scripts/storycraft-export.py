"""Normalize Storycraft's selected cut, preserving native audio, then use the
accepted creative-skills frame-span assembler for a verified movie export.
"""
import importlib.util
import json
import subprocess
import sys
import wave
from pathlib import Path


def run(args):
    result = subprocess.run(args, capture_output=True)
    if result.returncode:
        raise RuntimeError(result.stderr.decode(errors="replace")[-1800:])
    return result.stdout


def export(spec):
    root = Path(spec["root"]).resolve(strict=True)
    assets = (root / "assets").resolve(strict=True)
    output = Path(spec["output"]).resolve()
    if not output.is_relative_to(root / "exports"):
        raise ValueError("Export destination must be inside workspace exports")
    output.parent.mkdir(parents=True, exist_ok=True)
    fps, width, height = spec["fps"], spec["width"], spec["height"]
    if fps != 24 or not (64 <= width <= 3840 and 64 <= height <= 2160):
        raise ValueError("Unsupported export geometry")
    module_path = Path(spec["assembly_module"]).resolve(strict=True)
    module_spec = importlib.util.spec_from_file_location("storycraft_shared_assembly", module_path)
    assembly = importlib.util.module_from_spec(module_spec)
    module_spec.loader.exec_module(assembly)
    clips, audio_segments, rows = [], [], []
    for index, row in enumerate(spec["clips"]):
        source = Path(row["path"]).resolve(strict=True)
        if not source.is_relative_to(assets) and not (
            row.get("local_export") is True
            and source.is_relative_to(root / "exports")
            and source.name == "trailer.mp4"
        ):
            raise ValueError("Selected source is outside workspace assets or local exports")
        frames = round(row["duration"] * fps)
        if frames <= 0:
            raise ValueError("Empty source range")
        duration, start = frames / fps, row["source_start"]
        candidate = output.parent / f"{index:03d}.mp4"
        audio = output.parent / f"{index:03d}.wav"
        if row["kind"] == "Image":
            inputs = ["-loop", "1", "-i", str(source)]
            audio_input = ["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]
        else:
            probe = json.loads(run(["ffprobe", "-v", "error", "-show_streams", "-show_format", "-of", "json", str(source)]))
            if start + duration > float(probe["format"]["duration"]) + 0.05:
                raise ValueError(f"Selected cut exceeds source duration: {row['title']}")
            inputs = ["-ss", str(start), "-i", str(source)]
            audio_input = inputs if any(s["codec_type"] == "audio" for s in probe["streams"]) else ["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]
        if row.get("dialogue_path"):
            dialogue = Path(row["dialogue_path"]).resolve(strict=True)
            if row["kind"] != "Video" or not dialogue.is_relative_to(assets):
                raise ValueError("Dialogue must be a local workspace audio asset for a video")
            # Alternate audio starts at the cut boundary, not at the video's source in-point.
            audio_input = ["-i", str(dialogue)]
        run(["ffmpeg", "-y", "-v", "error", *inputs, "-an", "-vf", f"fps={fps},scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1", "-frames:v", str(frames), "-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-pix_fmt", "yuv420p", str(candidate)])
        run(["ffmpeg", "-y", "-v", "error", *audio_input, "-vn", "-af", f"aresample=48000,apad,atrim=end_sample={frames * 48000 // fps}", "-ac", "2", "-c:a", "pcm_s16le", str(audio)])
        clips.append((candidate, 0, frames))
        audio_segments.append(audio)
        rows.append({**row, "frames": frames, "retained_seconds": duration})
    master = output.parent / "native-audio.wav"
    with wave.open(str(master), "wb") as destination:
        destination.setnchannels(2)
        destination.setsampwidth(2)
        destination.setframerate(48000)
        for path in audio_segments:
            with wave.open(str(path), "rb") as source:
                destination.writeframes(source.readframes(source.getnframes()))
    result = assembly.assemble_frame_spans(clips, master, output, fps=fps, width=width, height=height)
    manifest = {"output": str(output), "assembly": result, "clips": rows, "native_audio_preserved": not any(row.get("dialogue_path") for row in rows)}
    output.with_suffix(".timeline.json").write_text(json.dumps(manifest, indent=2) + "\n")
    return manifest


if __name__ == "__main__":
    try:
        print(json.dumps({"ok": True, **export(json.load(sys.stdin))}))
    except Exception as error:
        print(json.dumps({"ok": False, "error": str(error)}))
        sys.exit(1)
