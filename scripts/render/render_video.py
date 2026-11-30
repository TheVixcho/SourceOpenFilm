#!/usr/bin/env python3
"""Render a .blend scene in Blender and assemble video with ffmpeg."""

import argparse
import datetime
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

CONFIG_PATH = Path(__file__).resolve().parents[2] / "config" / "paths.json"


def load_config() -> dict:
    root = CONFIG_PATH.parents[1]
    target = CONFIG_PATH if CONFIG_PATH.is_file() else (root / "config" / "paths.example.json")
    with target.open("r", encoding="utf-8") as fh:
        cfg = json.load(fh)
    if cfg.get("project_root") in (".", "", None):
        cfg["project_root"] = str(root)
    return cfg


def ensure_safe_output(path: Path, project_root: Path) -> Path:
    resolved = path.resolve()
    root = project_root.resolve()
    if any(part.lower() == "steamapps" for part in resolved.parts):
        raise ValueError(f"Forbidden path under steamapps: {resolved}")
    if resolved != root and root not in resolved.parents:
        raise ValueError(f"Output must stay inside {root}: {resolved}")
    return resolved


def snake_case(text: str) -> str:
    return re.sub(r"[^a-zA-Z0-9]+", "_", text).strip("_").lower() or "render"


def build_postfx_filter(postfx_path: str | None, fps: int, n_frames: int) -> str | None:
    if not postfx_path:
        return None
    p = Path(postfx_path)
    if not p.is_file():
        return None
    try:
        data = json.loads(p.read_text(encoding="utf-8"))
    except Exception:
        return None
    if not data.get("enabled", False):
        return None
    fx = data.get("fx", data)
    parts: list[str] = []

    br = max(-1.0, min(1.0, float(fx.get("exposure", 0.0)) * 0.16))
    co = max(0.2, min(2.5, float(fx.get("contrast", 1.0))))
    sa = max(0.0, min(2.5, float(fx.get("saturation", 1.0))))
    if abs(br) > 0.005 or abs(co - 1.0) > 0.01 or abs(sa - 1.0) > 0.01:
        parts.append(f"eq=brightness={br:.3f}:contrast={co:.3f}:saturation={sa:.3f}")

    temp = max(-1.0, min(1.0, float(fx.get("temperature", 0.0))))
    if abs(temp) > 0.01:
        rs = max(-1.0, min(1.0, temp * 0.28))
        bs = max(-1.0, min(1.0, -temp * 0.28))
        parts.append(f"colorbalance=rs={rs:.3f}:bs={bs:.3f}:rm={rs * 0.6:.3f}:bm={bs * 0.6:.3f}")

    ca = max(0.0, min(1.0, float(fx.get("chromatic_aberration", 0.0))))
    if ca > 0.02:
        px = max(1, int(round(ca * 8)))
        parts.append(f"rgbashift=rh={px}:bh={-px}")

    bloom = max(0.0, min(1.0, float(fx.get("bloom", 0.0))))
    if bloom > 0.02:
        sigma = 3.0 + bloom * 10.0
        op = bloom * 0.50
        parts.append(f"split[b0][b1];[b1]gblur=sigma={sigma:.1f}[bg];[b0][bg]blend=all_mode=screen:all_opacity={op:.2f}")

    vig = max(0.0, min(1.0, float(fx.get("vignette", 0.0))))
    if vig > 0.02:
        parts.append(f"vignette=angle={0.25 + vig * 0.85:.3f}")

    grain = max(0.0, min(1.0, float(fx.get("grain", 0.0))))
    if grain > 0.02:
        parts.append(f"noise=alls={int(round(grain * 32))}:allf=t+u")

    lb = max(0.0, min(1.0, float(fx.get("letterbox", 0.0))))
    if lb > 0.01:
        frac = lb * 0.18
        parts.append(f"drawbox=x=0:y=0:w=iw:h=ih*{frac:.4f}:color=black@1:t=fill")
        parts.append(f"drawbox=x=0:y=ih*(1-{frac:.4f}):w=iw:h=ih*{frac:.4f}:color=black@1:t=fill")

    fi = max(0, int(fx.get("fade_in_frames", 0)))
    fo = max(0, int(fx.get("fade_out_frames", 0)))
    if fi > 0:
        parts.append(f"fade=t=in:st=0:d={fi / max(1, fps):.3f}")
    if fo > 0 and n_frames > 0:
        dur = fo / max(1, fps)
        st = max(0.0, (n_frames / max(1, fps)) - dur)
        parts.append(f"fade=t=out:st={st:.3f}:d={dur:.3f}")

    return ",".join(parts) if parts else None


def main() -> int:
    parser = argparse.ArgumentParser(description="Blender + ffmpeg renderer for SourceOpenFilm")
    parser.add_argument("--blend", required=True, help="Path to .blend project")
    parser.add_argument("--fps", type=int, default=None, help="Output FPS (24, 30, 60)")
    parser.add_argument("--format", choices=["mp4", "webm", "mov", "png", "jpg"], default="mp4")
    parser.add_argument("--start", type=int, default=None, help="Start frame")
    parser.add_argument("--end", type=int, default=None, help="End frame")
    parser.add_argument("--single-frame", type=int, default=None, help="Render a single frame image")
    parser.add_argument("--jpg-quality", type=int, default=92, help="JPG quality 60-100 (social export)")
    parser.add_argument("--transparent", action="store_true", help="Render frames with transparent film")
    parser.add_argument("--postfx-json", default=None, help="Optional JSON with VideoPostFx settings")
    args = parser.parse_args()

    cfg = load_config()
    project_root = Path(cfg["project_root"])
    blender = cfg["blender"]
    ffmpeg = cfg["ffmpeg"]
    fps = args.fps or int(cfg.get("default_fps", 30))

    blend_path = Path(args.blend).resolve()
    if not blend_path.is_file():
        print(f".blend file not found: {blend_path}", file=sys.stderr)
        return 1

    proj_name = snake_case(blend_path.stem)
    frames_dir = ensure_safe_output(project_root / "renders" / "frames" / proj_name, project_root)
    video_dir = ensure_safe_output(project_root / "renders" / "video", project_root)
    logs_dir = ensure_safe_output(project_root / "logs", project_root)
    video_dir.mkdir(parents=True, exist_ok=True)
    logs_dir.mkdir(parents=True, exist_ok=True)

    if frames_dir.exists() and args.single_frame is None:
        shutil.rmtree(frames_dir)
    frames_dir.mkdir(parents=True, exist_ok=True)

    frame_pattern = str(frames_dir / "frame_####")
    blend_cmd = [blender, "-b", str(blend_path), "-o", frame_pattern, "-F", "PNG"]
    # Transparent film: render RGBA PNG frames with no backdrop. Applied via a
    # tiny expression so we don't need a separate .py file.
    if args.transparent:
        blend_cmd.extend([
            "--python-expr",
            "import bpy; bpy.context.scene.render.film_transparent=True; "
            "bpy.context.scene.render.image_settings.color_mode='RGBA'",
        ])
    if args.single_frame is not None:
        blend_cmd.extend(["-f", str(args.single_frame)])
    else:
        if args.start is not None:
            blend_cmd.extend(["-s", str(args.start)])
        if args.end is not None:
            blend_cmd.extend(["-e", str(args.end)])
        blend_cmd.append("-a")

    stamp = datetime.datetime.now().strftime("%Y-%m-%d_%H%M%S")
    log_path = logs_dir / f"{stamp}_render_{proj_name}.log"

    b_proc = subprocess.run(blend_cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
    log_content = f"BLENDER_CMD: {' '.join(blend_cmd)}\nRETURN: {b_proc.returncode}\n\n{b_proc.stdout}\n{b_proc.stderr}\n"
    if b_proc.returncode != 0:
        log_path.write_text(log_content, encoding="utf-8")
        print(f"Blender render failed (see {log_path})", file=sys.stderr)
        return b_proc.returncode

    if args.single_frame is not None or args.format in ("png", "jpg"):
        log_path.write_text(log_content, encoding="utf-8")
        # For JPG we convert the rendered PNG frame to a quality JPG for sharing.
        if args.format == "jpg":
            images_dir = ensure_safe_output(project_root / "renders" / "images", project_root)
            images_dir.mkdir(parents=True, exist_ok=True)
            pngs = sorted(frames_dir.glob("frame_*.png"))
            if not pngs:
                print("No frame was rendered to convert to JPG.", file=sys.stderr)
                return 1
            if args.single_frame is not None:
                src_png = frames_dir / f"frame_{args.single_frame:04d}.png"
                if not src_png.is_file():
                    src_png = pngs[-1]
            else:
                src_png = pngs[-1]
            out_jpg = ensure_safe_output(
                images_dir / f"{proj_name}_f{args.single_frame or 0}.jpg", project_root
            )
            # Map 60-100 quality to ffmpeg's -q:v scale (2=best .. 31=worst).
            q = max(60, min(100, args.jpg_quality))
            qv = round(2 + (100 - q) / 40 * 29)
            # Flatten any alpha onto white so social JPGs are not black.
            conv = [
                ffmpeg, "-y", "-i", str(src_png),
                "-filter_complex", "color=c=white[bg];[bg][0]scale2ref[bg][v];[bg][v]overlay=shortest=1",
                "-q:v", str(qv), str(out_jpg),
            ]
            cp = subprocess.run(conv, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
            if cp.returncode != 0:
                conv2 = [ffmpeg, "-y", "-i", str(src_png), "-q:v", str(qv), str(out_jpg)]
                cp = subprocess.run(conv2, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
            log_path.write_text(
                log_content + f"\nJPG_CONV_RETURN: {cp.returncode}\n{cp.stderr}\n", encoding="utf-8"
            )
            if cp.returncode != 0:
                print(f"JPG conversion failed (see {log_path})", file=sys.stderr)
                return cp.returncode
            print(f"IMAGE_OK:{out_jpg}")
            return 0
        print(f"FRAMES_OK:{frames_dir}")
        return 0

    out_video = ensure_safe_output(video_dir / f"{proj_name}_{fps}fps.{args.format}", project_root)
    n_frames = len(list(frames_dir.glob("frame_*.png")))
    vf_chain = build_postfx_filter(args.postfx_json, fps, n_frames)
    ff_cmd = [
        ffmpeg,
        "-y",
        "-framerate",
        str(fps),
        "-i",
        str(frames_dir / "frame_%04d.png"),
    ]
    if vf_chain:
        ff_cmd.extend(["-vf", vf_chain])
    if args.format == "mp4":
        ff_cmd.extend(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18"])
    elif args.format == "webm":
        ff_cmd.extend(["-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0"])
    elif args.format == "mov":
        ff_cmd.extend(["-c:v", "prores_ks", "-profile:v", "3"])
    ff_cmd.append(str(out_video))

    f_proc = subprocess.run(ff_cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
    log_content += f"\nFFMPEG_CMD: {' '.join(ff_cmd)}\nRETURN: {f_proc.returncode}\n\n{f_proc.stdout}\n{f_proc.stderr}\n"
    log_path.write_text(log_content, encoding="utf-8")

    if f_proc.returncode != 0:
        print(f"ffmpeg encoding failed (see {log_path})", file=sys.stderr)
        return f_proc.returncode

    print(f"VIDEO_OK:{out_video}")
    print(f"LOG:{log_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
