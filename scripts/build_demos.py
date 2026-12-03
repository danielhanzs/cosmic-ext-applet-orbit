#!/usr/bin/env python3
"""Automated demo recorder & GIF/WebP builder for Orbit (using Kooha + ffmpeg)."""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEMOS_DIR = ROOT / "data" / "demos"
TMP_DIR = ROOT / "target" / "demo-tmp"
MANIFEST_DEFAULT = ROOT / "target" / "demo-manifest.json"
README_PATH = ROOT / "README.md"
SITE_PATH = ROOT / "site" / "index.html"

START_MARKER = "<!-- DEMOS:START -->"
END_MARKER = "<!-- DEMOS:END -->"


@dataclass(frozen=True)
class CardSpec:
    name: str
    title: str
    caption: str
    preview: str | None  # None for interactive-only clips like desktop_stacks


CARDS: list[CardSpec] = [
    CardSpec("controls", "Quick tiles & sliders", "Tile ripple waves, sliders and sub-pages.", "dropdown,islands"),
    CardSpec("calendar", "Calendar & sky", "Seasonal backdrop, expanding month & agenda.", "dropdown,islands,calendar,weeks,weekends"),
    CardSpec("weather", "Weather & air quality", "Animated sky conditions, hourly bars & forecast.", "dropdown,islands,weather"),
    CardSpec("notifications", "Notifications", "Grouped history, snooze & inline actions.", "dropdown,islands"),
    CardSpec("island", "Dynamic island", "Live media controls, artwork & next meeting.", "dropdown,islands"),
    CardSpec("audio", "Sound & mixer", "Outputs, inputs & per-app volume sliders.", "dropdown,islands,audio"),
    CardSpec("system", "System monitor", "Live CPU & network curves, sensors & disks.", "dropdown,islands,system"),
    CardSpec("tasks", "Tasks & checklists", "Check-off animations & calendar task lists.", "dropdown,islands,tasks"),
    CardSpec("clocks", "Clocks, timers & alarms", "World clocks, live timers & alarm switches.", "dropdown,islands,clocks"),
    CardSpec("notes", "Quick note", "Always-saved scratchpad & markdown checklist.", "dropdown,islands,notes"),
    CardSpec("docker", "Docker Compose", "Running stacks & one-click container controls.", "dropdown,islands,docker"),
    CardSpec("services", "systemd services", "Live status, start/stop/restart & logs.", "dropdown,islands,services"),
    CardSpec("usage", "AI assistant usage", "Session & weekly meters, pace & 24h curve.", "dropdown,islands,usage,history"),
    CardSpec("ssh", "SSH hosts", "Saved hosts & quick terminal launch.", "dropdown,islands,ssh"),
    CardSpec("ports", "Open ports", "Listening sockets & owning processes.", "dropdown,islands,ports"),
    CardSpec("vms", "Virtual machines", "libvirt guests & power actions.", "dropdown,islands,vms"),
    CardSpec("phone", "Phone (KDE Connect)", "Battery, ping & quick clipboard share.", "dropdown,islands,phone"),
    CardSpec("desktop_stacks", "Desktop widget stacks", "Auto-height masonry stacks, drag & drop & overlap layers.", None),
]

CARD_BY_NAME = {c.name: c for c in CARDS}


def find_ffmpeg() -> list[str]:
    if shutil.which("ffmpeg"):
        return ["ffmpeg"]
    info = subprocess.run(
        ["flatpak", "info", "io.github.seadve.Kooha"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    if info.returncode == 0:
        return [
            "flatpak",
            "run",
            f"--filesystem={ROOT}",
            "--filesystem=host",
            "--command=ffmpeg",
            "io.github.seadve.Kooha",
        ]
    raise SystemExit("ffmpeg not found (install ffmpeg or Kooha Flatpak).")


def find_orbit_bin() -> Path:
    candidates = [
        Path.home() / ".local" / "bin" / "cosmic-ext-applet-orbit",
        ROOT / "target" / "release" / "cosmic-ext-applet-orbit",
        ROOT / "target" / "debug" / "cosmic-ext-applet-orbit",
    ]
    for c in candidates:
        if c.is_file() and os.access(c, os.X_OK):
            return c
    if found := shutil.which("cosmic-ext-applet-orbit"):
        return Path(found)
    raise SystemExit("cosmic-ext-applet-orbit binary not found. Run ./install.sh or cargo build --release.")


def run_ffmpeg(ffmpeg_cmd: list[str], args: list[str]) -> None:
    res = subprocess.run([*ffmpeg_cmd, "-y", "-hide_banner", "-loglevel", "error", *args])
    if res.returncode != 0:
        raise SystemExit(f"ffmpeg failed with exit code {res.returncode}: {' '.join(args)}")


def parse_ppm_dimensions_and_magenta_crop(ppm_path: Path, require_lines: bool = False) -> str | None:
    data = ppm_path.read_bytes()
    if not data.startswith(b"P6"):
        return None
    idx = 2
    tokens: list[bytes] = []
    n = len(data)
    while len(tokens) < 3 and idx < n:
        while idx < n and data[idx] in b" \t\r\n":
            idx += 1
        if idx < n and data[idx] == ord("#"):
            while idx < n and data[idx] != ord("\n"):
                idx += 1
            continue
        start = idx
        while idx < n and data[idx] not in b" \t\r\n":
            idx += 1
        if idx > start:
            tokens.append(data[start:idx])
    if len(tokens) < 3:
        return None
    width, height, maxval = int(tokens[0]), int(tokens[1]), int(tokens[2])
    if maxval != 255:
        return None
    # Single whitespace byte after maxval before binary RGB payload.
    idx += 1
    payload = data[idx : idx + width * height * 3]
    if len(payload) < width * height * 3:
        return None

    min_x, min_y = width, height
    max_x, max_y = -1, -1
    hits = 0
    row_counts = [0] * height
    col_counts = [0] * width
    row_stride = width * 3
    for y in range(height):
        row = payload[y * row_stride : (y + 1) * row_stride]
        strict_row = 0
        for x in range(width):
            off = x * 3
            r, g, b = row[off], row[off + 1], row[off + 2]
            # A recording's magenta is not the screen's: VP8 gave (228, 0, 240).
            if r >= 210 and g <= 30 and b >= 210:
                strict_row += 1
                col_counts[x] += 1
            if r >= 210 and g <= 45 and b >= 210:
                hits += 1
                if x < min_x:
                    min_x = x
                if x > max_x:
                    max_x = x
                if y < min_y:
                    min_y = y
                if y > max_y:
                    max_y = y
        row_counts[y] = strict_row

    mag_rows = [y for y, c in enumerate(row_counts) if c >= 120]
    mag_cols = [x for x, c in enumerate(col_counts) if c >= 120]
    if len(mag_rows) >= 2 and len(mag_cols) >= 2:
        min_x, max_x = min(mag_cols), max(mag_cols)
        min_y, max_y = min(mag_rows), max(mag_rows)
    elif require_lines or hits < 50 or max_x <= min_x or max_y <= min_y:
        return None

    # Inset by 5px to strip the 4px #ff00ff preview frame cleanly.
    inset = 5
    cx = min(min_x + inset, width - 2)
    cy = min(min_y + inset, height - 2)
    cw = max(64, (max_x - min_x + 1) - inset * 2)
    ch = max(64, (max_y - min_y + 1) - inset * 2)
    cw = min(cw, width - cx) & ~1
    ch = min(ch, height - cy) & ~1
    if cw < 64 or ch < 64:
        return None
    return f"{cw}:{ch}:{cx}:{cy}"


def detect_magenta_crop(
    ffmpeg_cmd: list[str], video_path: Path, seek_sec: float, require_lines: bool = False
) -> str | None:
    TMP_DIR.mkdir(parents=True, exist_ok=True)
    probe = TMP_DIR / "probe.ppm"
    if probe.exists():
        probe.unlink()
    run_ffmpeg(
        ffmpeg_cmd,
        ["-ss", f"{seek_sec:.3f}", "-i", str(video_path), "-vframes", "1", "-f", "image2", "-vcodec", "ppm", str(probe)],
    )
    if not probe.is_file():
        return None
    crop = parse_ppm_dimensions_and_magenta_crop(probe, require_lines=require_lines)
    probe.unlink(missing_ok=True)
    return crop


def find_first_magenta_time(ffmpeg_cmd: list[str], video_path: Path, max_sec: float = 240.0) -> float | None:
    t = 0.0
    hit: float | None = None
    while t <= max_sec:
        if detect_magenta_crop(ffmpeg_cmd, video_path, t, require_lines=True):
            hit = t
            break
        t += 2.0
    if hit is None:
        return None
    start = hit
    for step in range(1, 10):
        probe_t = hit - step * 0.25
        if probe_t < 0:
            break
        if detect_magenta_crop(ffmpeg_cmd, video_path, probe_t, require_lines=True):
            start = probe_t
        else:
            break
    return start


def popup_span(ffmpeg_cmd: list[str], video_path: Path, around: float, crop: str) -> tuple[float, float] | None:
    """From when to when the popup shows near `around`, to a tenth of a second.

    Each preview takes its own time to start, so a clip cut by the clock alone
    misses the cards coming in or ends on the bare desktop. Looked for in the
    popup's own column of the video only, squeezed to 8 pixels across: a row
    of the frame's magenta is there while the popup is. It starts once the
    popup is as tall as `crop` has it: a card whose content comes later grows
    it, and until then the desktop and the frame's line show inside the crop.
    """
    w, _, x, y = (int(v) for v in crop.split(":"))
    frames = TMP_DIR / "span"
    shutil.rmtree(frames, ignore_errors=True)
    frames.mkdir(parents=True)
    start = max(0.0, around - 1.5)
    run_ffmpeg(
        ffmpeg_cmd,
        ["-ss", f"{start:.3f}", "-t", "7.5", "-i", str(video_path), "-vf", f"fps=10,crop={w}:ih:{x}:0,scale=8:ih:flags=area", str(frames / "%03d.ppm")],
    )
    # Each frame's first magenta row: the popup's top, if it's there.
    tops: list[int | None] = []
    for frame in sorted(frames.glob("*.ppm")):
        _, _, _, payload = frame.read_bytes().split(b"\n", 3)
        rows = (payload[i : i + 24] for i in range(0, len(payload), 24))
        magenta = (all(r[p] >= 200 and r[p + 1] <= 50 and r[p + 2] >= 200 for p in range(0, 24, 3)) for r in rows)
        tops.append(next((i for i, m in enumerate(magenta) if m), None))
    shutil.rmtree(frames, ignore_errors=True)
    first = next((i for i, top in enumerate(tops) if top is not None), None)
    if first is None:
        return None
    last = first
    # A frame or two without it while the popup grows is not its end.
    for i in range(first, len(tops)):
        if tops[i] is not None:
            last = i
        elif i - last > 3:
            break
    # The crop is 5 in from the frame's top.
    full = next((i for i in range(first, last + 1) if tops[i] is not None and abs(tops[i] - (y - 5)) <= 4), first)
    # Grown: the frame after, the first drawn at that size.
    if full > first:
        full = min(full + 1, last)
    return start + full / 10, start + last / 10


def encode_clip(
    ffmpeg_cmd: list[str],
    video_path: Path,
    name: str,
    start: float,
    duration: float,
    crop: str | None,
) -> tuple[Path, Path]:
    DEMOS_DIR.mkdir(parents=True, exist_ok=True)
    TMP_DIR.mkdir(parents=True, exist_ok=True)

    gif_out = DEMOS_DIR / f"{name}.gif"
    webp_out = DEMOS_DIR / f"{name}.webp"
    palette = TMP_DIR / f"{name}-palette.png"

    crop_prefix = f"crop={crop}," if crop else ""
    gif_vf = f"fps=15,{crop_prefix}scale='min(420,iw)':-2:flags=lanczos"
    webp_vf = f"fps=24,{crop_prefix}scale='min(440,iw)':-2:flags=lanczos"

    time_args = ["-ss", f"{start:.3f}", "-t", f"{duration:.3f}", "-i", str(video_path)]

    # 2-pass optimized palette GIF for GitHub README.
    run_ffmpeg(ffmpeg_cmd, [*time_args, "-vf", f"{gif_vf},palettegen=stats_mode=diff", str(palette)])
    run_ffmpeg(
        ffmpeg_cmd,
        [
            *time_args,
            "-i",
            str(palette),
            "-lavfi",
            f"{gif_vf}[x];[x][1:v]paletteuse=dither=bayer:bayer_scale=3",
            str(gif_out),
        ],
    )
    palette.unlink(missing_ok=True)

    # Full 24-bit animated WebP for website.
    run_ffmpeg(
        ffmpeg_cmd,
        [
            *time_args,
            "-vf",
            webp_vf,
            "-vcodec",
            "libwebp_anim",
            "-lossless",
            "0",
            "-q:v",
            "78",
            "-loop",
            "0",
            str(webp_out),
        ],
    )
    return gif_out, webp_out


def replace_marker_block(path: Path, inner: str) -> None:
    text = path.read_text(encoding="utf-8")
    pattern = re.compile(rf"{re.escape(START_MARKER)}.*?{re.escape(END_MARKER)}", re.DOTALL)
    replacement = f"{START_MARKER}\n{inner}{END_MARKER}" if inner else f"{START_MARKER}\n{END_MARKER}"
    if not pattern.search(text):
        raise SystemExit(f"Markers {START_MARKER} .. {END_MARKER} not found in {path}")
    updated = pattern.sub(lambda _: replacement, text, count=1)
    path.write_text(updated, encoding="utf-8")


def cmd_sync_docs(_args: argparse.Namespace) -> None:
    DEMOS_DIR.mkdir(parents=True, exist_ok=True)
    gifs = [c for c in CARDS if (DEMOS_DIR / f"{c.name}.gif").is_file()]
    webps = [c for c in CARDS if (DEMOS_DIR / f"{c.name}.webp").is_file()]

    # README.md: collapsible 3-column GIF gallery.
    if gifs:
        rows: list[str] = ["<details>", "<summary><b>Card animations &amp; demos (GIF)</b></summary>", "", "<table>"]
        for i in range(0, len(gifs), 3):
            rows.append("<tr>")
            for c in gifs[i : i + 3]:
                rows.append(
                    f'<td align="center">\n'
                    f'<img src="data/demos/{c.name}.gif" width="260" alt="{c.title}: {c.caption}">\n'
                    f"<br><sub><b>{c.title}</b></sub>\n"
                    f"</td>"
                )
            rows.append("</tr>")
        rows.extend(["</table>", "", "</details>", ""])
        readme_block = "\n".join(rows)
    else:
        readme_block = ""
    replace_marker_block(README_PATH, readme_block)

    # site/index.html: animated WebP cards section.
    if webps:
        cards_html = "\n".join(
            f'        <figure class="demo-card reveal">\n'
            f'          <img src="demos/{c.name}.webp" alt="{c.title}: {c.caption}" loading="lazy">\n'
            f"          <figcaption><strong>{c.title}</strong><span>{c.caption}</span></figcaption>\n"
            f"        </figure>"
            for c in webps
        )
        site_block = (
            '  <section id="demos">\n'
            '    <div class="wrap">\n'
            "      <h2>Cards in motion</h2>\n"
            '      <p class="sub">Every card animates smoothly with live data and your COSMIC accent.</p>\n'
            '      <div class="demo-grid">\n'
            f"{cards_html}\n"
            "      </div>\n"
            "    </div>\n"
            "  </section>\n"
        )
    else:
        site_block = ""
    replace_marker_block(SITE_PATH, site_block)
    print(f"Synced docs: {len(gifs)} GIF(s) in README.md, {len(webps)} WebP(s) in site/index.html.")


def find_latest_recording() -> Path:
    candidates: list[Path] = []
    for folder in (Path.home() / "Videos" / "Kooha", Path.home() / "Videos"):
        if folder.is_dir():
            for ext in ("*.webm", "*.mp4", "*.mkv"):
                candidates.extend(p for p in folder.glob(ext) if p.is_file())
    if not candidates:
        raise SystemExit("No Kooha recordings found in ~/Videos/Kooha or ~/Videos.")
    return max(candidates, key=lambda p: p.stat().st_mtime)


def cmd_record(args: argparse.Namespace) -> None:
    orbit = find_orbit_bin()
    selected: list[CardSpec] = []
    if args.cards:
        for name in args.cards:
            spec = CARD_BY_NAME.get(name)
            if not spec or spec.preview is None:
                valid = ", ".join(c.name for c in CARDS if c.preview is not None)
                raise SystemExit(f"Unknown or non-preview card '{name}'. Recordable cards: {valid}")
            selected.append(spec)
    else:
        selected = [c for c in CARDS if c.preview is not None]

    # Launch Kooha if not already running.
    kooha_running = subprocess.run(["pgrep", "-f", "io.github.seadve.Kooha"], stdout=subprocess.DEVNULL).returncode == 0
    if not kooha_running:
        subprocess.Popen(
            ["flatpak", "run", "io.github.seadve.Kooha"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

    if args.auto_start is not None:
        if args.auto_start > 0:
            print(f"Waiting {args.auto_start:.1f}s before starting card sequence...")
            time.sleep(args.auto_start)
    else:
        print("1. In Kooha, choose format: WebM (VP8/VP9) or MP4.")
        print("2. Select the monitor this terminal is on (the popups open on the focused one) and click Record.")
        print("   Then leave the mouse and keyboard alone until it says Done: a click closes a popup.")
        input("3. As soon as Kooha's countdown finishes and recording starts, press [Enter] here... ")

    t0 = time.monotonic()
    clips: list[dict[str, object]] = []
    for i, spec in enumerate(selected, 1):
        print(f"[{i}/{len(selected)}] Recording '{spec.name}' ({spec.preview})...")
        env = os.environ.copy()
        env["LC_ALL"] = "en_GB.UTF-8"
        env["ORBIT_PREVIEW"] = spec.preview or ""
        proc = subprocess.Popen(
            [str(orbit)],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        launch_t = time.monotonic()
        # ORBIT_PREVIEW waits 5.0s before opening the popup; capture entrance + live motion.
        time.sleep(5.1)
        clip_start = max(0.0, launch_t + 5.0 - t0)
        time.sleep(3.9)
        clip_duration = 3.8
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
        clips.append({"name": spec.name, "start": round(clip_start, 3), "duration": clip_duration})
        time.sleep(0.9)

    MANIFEST_DEFAULT.parent.mkdir(parents=True, exist_ok=True)
    MANIFEST_DEFAULT.write_text(json.dumps({"clips": clips}, indent=2) + "\n", encoding="utf-8")
    print(f"\nDone! Stop Kooha now and run:")
    print(f"  ./scripts/record-demos.sh build ~/Videos/<your-kooha-file>.webm")


def cmd_build(args: argparse.Namespace) -> None:
    ffmpeg_cmd = find_ffmpeg()
    video = Path(args.video).expanduser().resolve() if args.video else find_latest_recording().resolve()
    manifest = Path(args.manifest).expanduser().resolve()
    if not video.is_file():
        raise SystemExit(f"Video file not found: {video}")
    if not manifest.is_file():
        raise SystemExit(f"Manifest not found: {manifest}")

    data = json.loads(manifest.read_text(encoding="utf-8"))
    clips = data.get("clips", [])
    if not clips:
        raise SystemExit(f"No clips in manifest: {manifest}")

    if args.offset is not None:
        offset = float(args.offset)
    else:
        # By where the first popup shows: Enter comes a second or two after
        # Kooha starts, and a clip cut that much early opens on the desktop.
        first_start = float(clips[0]["start"])
        first_hit = find_first_magenta_time(ffmpeg_cmd, video)
        if first_hit is None:
            raise SystemExit(f"Could not find any Orbit preview frame (#ff00ff border) in {video}")
        offset = max(0.0, first_hit - first_start)
        print(f"Auto-aligned recording offset: +{offset:.2f}s (first card frame at {first_hit:.2f}s)")

    prev_crop: str | None = None
    for entry in clips:
        name = entry["name"]
        start = float(entry["start"]) + offset
        duration = float(entry["duration"])
        crop = args.crop
        if not crop:
            for probe_t in (start + duration * 0.5, start + 0.8, start + max(0.2, duration - 0.8)):
                crop = detect_magenta_crop(ffmpeg_cmd, video, probe_t, require_lines=True)
                if crop:
                    break
        if not crop:
            crop = prev_crop
        if crop:
            prev_crop = crop
            if span := popup_span(ffmpeg_cmd, video, start, crop):
                start, duration = span[0], min(duration, span[1] - span[0])
        gif_out, webp_out = encode_clip(ffmpeg_cmd, video, name, start, duration, crop)
        print(f"Encoded {name}: {gif_out.name} ({gif_out.stat().st_size // 1024} KB), {webp_out.name} ({webp_out.stat().st_size // 1024} KB), crop={crop}")

    cmd_sync_docs(args)


def cmd_convert(args: argparse.Namespace) -> None:
    ffmpeg_cmd = find_ffmpeg()
    video = Path(args.video).expanduser().resolve()
    if not video.is_file():
        raise SystemExit(f"Video file not found: {video}")
    start = float(args.start)
    duration = float(args.duration)
    crop = None if args.no_crop else (args.crop or detect_magenta_crop(ffmpeg_cmd, video, start + duration * 0.5))
    gif_out, webp_out = encode_clip(ffmpeg_cmd, video, args.name, start, duration, crop)
    print(f"Encoded {args.name}: {gif_out.name} ({gif_out.stat().st_size // 1024} KB), {webp_out.name} ({webp_out.stat().st_size // 1024} KB), crop={crop}")
    if not args.no_sync:
        cmd_sync_docs(args)


def main() -> None:
    parser = argparse.ArgumentParser(description="Record and convert Orbit card animations (Kooha + ffmpeg).")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_rec = sub.add_parser("record", help="Play ORBIT_PREVIEW cards in sequence while Kooha records.")
    p_rec.add_argument(
        "--auto-start",
        type=float,
        default=None,
        help="Wait N seconds and start immediately without waiting for Enter.",
    )
    p_rec.add_argument("cards", nargs="*", help="Optional subset of card names to record.")
    p_rec.set_defaults(func=cmd_record)

    p_build = sub.add_parser("build", help="Split a recorded Kooha video using the manifest into GIF + WebP.")
    p_build.add_argument(
        "video",
        nargs="?",
        default=None,
        help="Path to the recorded WebM/MP4/MKV file from Kooha (defaults to newest in ~/Videos/Kooha or ~/Videos).",
    )
    p_build.add_argument("--manifest", default=str(MANIFEST_DEFAULT), help="Manifest JSON generated by 'record'.")
    p_build.add_argument("--crop", help="Manual ffmpeg crop W:H:X:Y (overrides magenta auto-crop).")
    p_build.add_argument("--offset", type=float, default=None, help="Manual start offset in seconds into the recording.")
    p_build.set_defaults(func=cmd_build)

    p_conv = sub.add_parser("convert", help="Convert a single Kooha clip (e.g. desktop_stacks) into GIF + WebP.")
    p_conv.add_argument("video", help="Path to the Kooha WebM/MKV clip.")
    p_conv.add_argument("name", help="Output demo name (e.g. desktop_stacks, weather, calendar).")
    p_conv.add_argument("--start", type=float, default=0.0, help="Start offset in seconds (default: 0).")
    p_conv.add_argument("--duration", type=float, default=4.5, help="Duration in seconds (default: 4.5).")
    p_conv.add_argument("--crop", help="Manual ffmpeg crop W:H:X:Y.")
    p_conv.add_argument("--no-crop", action="store_true", help="Disable magenta auto-crop.")
    p_conv.add_argument("--no-sync", action="store_true", help="Skip updating README.md and site/index.html.")
    p_conv.set_defaults(func=cmd_convert)

    p_sync = sub.add_parser("sync-docs", help="Update README.md and site/index.html from data/demos/.")
    p_sync.set_defaults(func=cmd_sync_docs)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    # Ensure child preview processes don't linger on Ctrl+C.
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    main()
