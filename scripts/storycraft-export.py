"""Normalize Storycraft's selected cut, preserving native audio, then use the
accepted creative-skills frame-span assembler for a verified movie export.
"""
import importlib.util
import json
import subprocess
import sys
import tempfile
import unicodedata
import wave
from fractions import Fraction
from pathlib import Path


def run(args, *, cwd=None):
    result = subprocess.run(args, capture_output=True, cwd=cwd)
    if result.returncode:
        raise RuntimeError(result.stderr.decode(errors="replace")[-1800:])
    return result.stdout


def assemble_with_exact_audio(assembly, clips, master, output, *, fps, width, height):
    # AAC can decode a padded final packet even when the timeline requests only
    # part of that packet. Keep the pinned assembler's picture checks, then mux
    # the sample-exact master losslessly for cuts containing intentional gaps.
    with tempfile.TemporaryDirectory(prefix="gap-assembly-", dir=output.parent) as tmp:
        picture = Path(tmp) / "picture.mp4"
        candidate = Path(tmp) / "exact.mp4"
        result = assembly.assemble_frame_spans(clips, None, picture, fps=fps, width=width, height=height)
        run(["ffmpeg", "-v", "error", "-i", str(picture), "-i", str(master),
             "-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "alac",
             "-video_track_timescale", str(fps * 1000), "-movie_timescale", "48000",
             "-movflags", "+faststart", str(candidate)])
        streams = json.loads(run(["ffprobe", "-v", "error", "-count_frames", "-show_streams",
                                  "-of", "json", str(candidate)]))["streams"]
        video, audio = streams
        frames = result["frames"]
        samples = frames * 48000 // fps
        if not (video["codec_type"] == "video" and int(video["nb_read_frames"]) == frames
                and (video["width"], video["height"]) == (width, height)
                and Fraction(video["avg_frame_rate"]) == fps
                and Fraction(video["time_base"]) * int(video["duration_ts"]) == Fraction(frames, fps)
                and audio["codec_name"] == "alac" and int(audio["sample_rate"]) == 48000
                and audio["channels"] == 2
                and Fraction(audio["time_base"]) * int(audio["duration_ts"]) == Fraction(samples, 48000)):
            raise ValueError("Black gap export did not preserve the exact picture and audio timeline")
        pcm = run(["ffmpeg", "-v", "error", "-xerror", "-i", str(candidate), "-map", "0:a:0",
                   "-vn", "-f", "s16le", "-"])
        if len(pcm) != samples * 4:
            raise ValueError("Black gap export did not decode to the expected audio sample count")
        run(["ffmpeg", "-v", "error", "-xerror", "-i", str(candidate), "-f", "null", "-"])
        candidate.replace(output)
        return {**result, "audio_samples": samples, "audio_codec": "alac"}


def locator_filters(cue, *, index, frames, width, height, workdir):
    """Use fixed filter syntax and literal UTF-8 text files (never interpolate copy)."""
    if cue is None:
        return ""
    place, date = cue.get("place"), cue.get("date")
    start, show = cue.get("offset_frames"), cue.get("show_frames")
    if not (isinstance(place, str) and 0 < len(place) <= 42
            and isinstance(date, str) and len(date) <= 32
            and all(unicodedata.category(c) != "Cc" for c in place + date)
            and type(start) is int and 0 <= start < 72
            and type(show) is int and 0 < show <= min(frames, 72 - start)):
        raise ValueError("Invalid scene locator")
    unit = min(height, width * 9 / 16)
    x, y = round(width * .065), round(height * .715)
    w, h = round(width * .53), max(5, round(unit * .139))
    enable = f"enable='lt(n,{show})'"
    filters = [
        f"drawbox=x={x}:y={y}:w={w}:h={h}:color=black@0.77:t=fill:{enable}",
        f"drawbox=x={x}:y={y}:w={max(1, round(unit * .004))}:h={h}:color=0x9f3238:t=fill:{enable}",
    ]
    lines = [("place", place, .024 if date else .044, .048, "serif", "0xe8dabe")]
    if date:
        lines.append(("date", date, .091, .025, "monospace", "0xc9b496"))
    for suffix, value, top, ratio, face, color in lines:
        name = f"locator-{index:03d}-{suffix}.txt"
        (workdir / name).write_text(value, encoding="utf-8")
        size = max(1, round(min(unit * ratio, width * .47 / max(12, len(value)))))
        left, baseline = x + max(1, round(unit * .022)), y + round(unit * top)
        filters.append(
            f"drawtext=font={face}:textfile={name}:expansion=none:fontcolor={color}:"
            f"fontsize={size}:x={left}:y={baseline}:{enable}"
        )
    return "," + ",".join(filters)


def export(spec):
    root = Path(spec["root"]).resolve(strict=True)
    assets = (root / "assets").resolve()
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
        frames = round(row["duration"] * fps)
        if frames <= 0:
            raise ValueError("Empty source range")
        duration, start = frames / fps, row["source_start"]
        candidate = output.parent / f"{index:03d}.mp4"
        audio = output.parent / f"{index:03d}.wav"
        silence = ["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]
        if row["kind"] == "BlackGap":
            if start != 0 or row.get("path") or row.get("dialogue_path"):
                raise ValueError("A black gap must not reference any source media")
            inputs = ["-f", "lavfi", "-i", f"color=c=black:s={width}x{height}:r={fps}"]
            audio_input = silence
        else:
            source = Path(row["path"]).resolve(strict=True)
            if not source.is_relative_to(assets) and not (
                row.get("local_export") is True
                and source.is_relative_to(root / "exports")
                and source.name == "trailer.mp4"
            ):
                raise ValueError("Selected source is outside workspace assets or local exports")
            if row["kind"] == "Image":
                inputs = ["-loop", "1", "-i", str(source)]
                audio_input = silence
            else:
                probe = json.loads(run(["ffprobe", "-v", "error", "-show_streams", "-show_format", "-of", "json", str(source)]))
                if start + duration > float(probe["format"]["duration"]) + 0.05:
                    raise ValueError(f"Selected cut exceeds source duration: {row['title']}")
                inputs = ["-ss", str(start), "-i", str(source)]
                audio_input = inputs if any(s["codec_type"] == "audio" for s in probe["streams"]) else silence
        if row.get("dialogue_path"):
            dialogue = Path(row["dialogue_path"]).resolve(strict=True)
            if row["kind"] != "Video" or not dialogue.is_relative_to(assets):
                raise ValueError("Dialogue must be a local workspace audio asset for a video")
            # Alternate audio starts at the cut boundary, not at the video's source in-point.
            audio_input = ["-i", str(dialogue)]
        locator = locator_filters(row.get("scene_locator"), index=index, frames=frames,
                                  width=width, height=height, workdir=output.parent)
        picture_filters = (
            f"fps={fps},scale={width}:{height}:force_original_aspect_ratio=decrease,"
            f"pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1{locator}"
        )
        run(["ffmpeg", "-y", "-v", "error", *inputs, "-an", "-vf", picture_filters,
             "-frames:v", str(frames), "-c:v", "libx264", "-preset", "veryfast",
             "-crf", "18", "-pix_fmt", "yuv420p", str(candidate)], cwd=output.parent)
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
    if any(row["kind"] == "BlackGap" for row in rows):
        result = assemble_with_exact_audio(assembly, clips, master, output, fps=fps, width=width, height=height)
    else:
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
