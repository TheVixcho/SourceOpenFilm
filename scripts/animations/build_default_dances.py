#!/usr/bin/env python3
"""Generate SourceOpenFilm's bundled social-media style dance loops.

Writes original, looping `.sofanim.json` dances into `assets/default_animations/`.
Every pose is built from the program's own Character-Space pose values (the same
calibrated values used by the other default animations), so the dances work on
any standard Deadlock hero rig. Symmetric values on `_L` / `_R` bones produce a
mirrored pose (the Animator mirrors Character-Space automatically).

Usage:  python3 scripts/animations/build_default_dances.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT_DIR = ROOT / "assets" / "default_animations"
FPS = 30

# ── Arm poses: (upper, lower) Character-Space rotations in degrees ──────────
REST = ([-6.1, -1.3, 18.9], [-1.6, 7.5, 52.5])
OVERHEAD = ([-117.6, 19.7, 59.9], [-16.3, 4.4, 85.8])
PUMP_UP = ([-112.3, 19.7, 60.3], [-15.6, 4.8, 84.2])
WAVE_HIGH = ([-116.5, 66.0, 91.6], [-40.3, 8.2, 86.9])
WAVE_MID = ([-80.1, 62.4, 58.7], [6.0, -5.1, 85.6])
BENT_FWD = ([-32.3, 66.5, 28.7], [-17.1, 1.7, 84.9])
SIDE_OUT = ([-83.7, 11.3, 68.4], [-18.7, 0.5, 89.5])
SIDE_T = ([-86.0, 4.7, 68.9], [-17.1, 1.7, 84.9])
REACH_FWD = ([-64.8, 48.0, 57.4], [9.5, 1.6, 18.8])
CHEER_A = ([-89.3, 40.6, 61.9], [-12.8, 6.0, 77.6])
CHEER_B = ([-99.6, 6.6, 58.6], [-12.8, 6.0, 77.6])
GROOVE_IN = ([-8.3, 56.0, 18.9], [-3.7, 19.2, 55.8])
GROOVE_OUT = ([-61.5, 25.5, 45.6], [-21.9, 14.6, 85.2])
LOW_SWING = ([-31.7, 34.1, 33.2], [-13.2, 18.0, 70.8])
DOWN_STRAIGHT = ([-3.0, 7.7, 5.8], [-5.6, 0.3, 17.1])

# ── Leg poses: (upper, lower) ───────────────────────────────────────────────
STAND = ([-0.9, 0.7, -5.9], [1.6, -1.3, 10.8])
SOFT = ([-2.0, -4.8, -10.5], [2.7, -2.0, 17.7])
SQUAT = ([-7.3, -1.3, -34.0], [10.6, -2.9, 61.4])
STEP_UP = ([3.8, 6.3, -32.0], [7.3, -3.3, 43.5])
PLANT = ([-8.9, -2.0, -15.2], [7.3, -3.3, 43.5])
STRAIGHT = ([0.6, -6.9, -0.8], [0.0, 0.0, 0.0])

FACE_KEYS = [
    "smile", "mouth_open", "mouth_pucker", "brow_up", "brow_furrow", "blink_l", "blink_r",
    "squint", "cheek_puff", "sneer", "eye_gaze_x", "eye_gaze_y", "smile_l", "smile_r",
    "brow_l", "brow_r", "jaw_shift", "mouth_shift", "upper_lip_up", "lower_lip_dn",
]


def face(**kw):
    out = {k: 0.0 for k in FACE_KEYS}
    out.update(kw)
    return out


def key(rot, pos=(0.0, 0.0, 0.0)):
    return {"rot_deg": [round(v, 2) for v in rot], "pos_offset": [round(v, 4) for v in pos]}


class Dance:
    def __init__(self, slug, name, description, total_frames):
        self.slug = slug
        self.name = name
        self.description = description
        self.total = total_frames
        self.bones = {}
        self.faces = {}

    def set(self, frame, bone, rot, pos=(0.0, 0.0, 0.0)):
        self.bones.setdefault(bone, {})[str(frame)] = key(rot, pos)

    def arms(self, frame, left, right):
        self.set(frame, "arm_upper_L", left[0])
        self.set(frame, "arm_lower_L", left[1])
        self.set(frame, "arm_upper_R", right[0])
        self.set(frame, "arm_lower_R", right[1])

    def legs(self, frame, left, right):
        self.set(frame, "leg_upper_L", left[0])
        self.set(frame, "leg_lower_L", left[1])
        self.set(frame, "leg_upper_R", right[0])
        self.set(frame, "leg_lower_R", right[1])

    def body(self, frame, pelvis=(0, 0, 0), pelvis_pos=(0, 0, 0), spine=(0, 0, 0), head=(0, 0, 0),
             clav_l=(0, 0, 0), clav_r=(0, 0, 0)):
        self.set(frame, "pelvis", pelvis, pelvis_pos)
        self.set(frame, "spine_1", spine)
        self.set(frame, "head", head)
        self.set(frame, "clavicle_L", clav_l)
        self.set(frame, "clavicle_R", clav_r)

    def face(self, frame, **kw):
        self.faces[str(frame)] = face(**kw)

    def close_loop(self):
        """Copy frame 1 onto the last frame so the loop is seamless."""
        for track in self.bones.values():
            if "1" in track:
                track[str(self.total)] = track["1"]
        if "1" in self.faces:
            self.faces[str(self.total)] = self.faces["1"]

    def write(self):
        self.close_loop()
        doc = {
            "format": "sourceopenfilm_anim",
            "version": 1,
            "name": self.name,
            "author": "SourceOpenFilm Default Pack",
            "description": self.description,
            "category": "FullBody",
            "target_hero": "Deadlock Standard Rig",
            "tags": ["default", "dance", "social", "loop"],
            "fps": FPS,
            "total_frames": self.total,
            "looping": True,
            "easing": "Smooth",
            "base_anim": None,
            "bone_keyframes": {b: dict(sorted(t.items(), key=lambda kv: int(kv[0]))) for b, t in self.bones.items()},
            "facial_keyframes": dict(sorted(self.faces.items(), key=lambda kv: int(kv[0]))),
        }
        OUT_DIR.mkdir(parents=True, exist_ok=True)
        path = OUT_DIR / f"default_{self.slug}.sofanim.json"
        path.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
        return path


def bounce_clap():
    d = Dance("bounce_clap", "Default: Bounce & Clap",
              "Knee bounce on every beat with forward claps and a head nod. Easy crowd-pleaser loop.", 97)
    beat = 8
    for i, f in enumerate(range(1, 97, beat)):
        down = i % 2 == 1
        clap = i % 4 in (1, 3)
        d.legs(f, SQUAT if down else SOFT, SQUAT if down else SOFT)
        d.body(f, pelvis=(4 if down else 0, 0, 0), pelvis_pos=(0, -0.09 if down else -0.01, 0),
               spine=(6 if down else 0, 0, 0), head=(10 if down else -4, 0, 0))
        d.arms(f, REACH_FWD if clap else BENT_FWD, REACH_FWD if clap else BENT_FWD)
    d.face(1, smile=0.6, brow_up=0.2)
    d.face(33, smile=0.8, mouth_open=0.25, squint=0.2)
    d.face(65, smile=0.7, brow_up=0.35)
    return d


def arm_wave_flow():
    d = Dance("arm_wave_flow", "Default: Arm Wave Flow",
              "Arms open to the sides and a wave rolls from one hand to the other while the hips sway.", 121)
    seq = [
        (1, SIDE_T, SIDE_T, 0),
        (13, WAVE_MID, SIDE_OUT, -1),
        (25, WAVE_HIGH, SIDE_T, -1),
        (37, SIDE_T, SIDE_T, 0),
        (49, SIDE_OUT, WAVE_MID, 1),
        (61, SIDE_T, WAVE_HIGH, 1),
        (73, SIDE_T, SIDE_T, 0),
        (85, CHEER_A, CHEER_B, -1),
        (97, CHEER_B, CHEER_A, 1),
        (109, SIDE_OUT, SIDE_OUT, 0),
    ]
    for f, l, r, lean in seq:
        d.arms(f, l, r)
        d.legs(f, SOFT, SOFT)
        d.body(f, pelvis=(0, 6 * lean, 4 * lean), pelvis_pos=(0.04 * lean, -0.03, 0),
               spine=(0, -4 * lean, -6 * lean), head=(0, 8 * lean, 4 * lean),
               clav_l=(0, 10 if lean < 0 else 0, 0), clav_r=(0, 10 if lean > 0 else 0, 0))
    d.face(1, smile=0.5, brow_up=0.15)
    d.face(25, smile=0.7, eye_gaze_x=-0.4)
    d.face(61, smile=0.7, eye_gaze_x=0.4)
    d.face(97, smile=0.9, mouth_open=0.2)
    return d


def hype_jump():
    d = Dance("hype_jump", "Default: Hype Jump",
              "Alternating fist pumps, a crouch and a big two-arm jump. High-energy celebration loop.", 91)
    d.arms(1, REST, REST); d.legs(1, STAND, STAND); d.body(1)
    d.arms(9, PUMP_UP, REST); d.legs(9, SOFT, SOFT); d.body(9, pelvis_pos=(0, -0.04, 0), head=(-6, 0, 0))
    d.arms(17, REST, PUMP_UP); d.legs(17, SOFT, SOFT); d.body(17, pelvis_pos=(0, -0.04, 0), head=(-6, 0, 0))
    d.arms(25, PUMP_UP, REST); d.legs(25, SOFT, SOFT); d.body(25, pelvis_pos=(0, -0.04, 0), head=(-6, 0, 0))
    d.arms(33, REST, PUMP_UP); d.legs(33, SOFT, SOFT); d.body(33, pelvis_pos=(0, -0.04, 0), head=(-6, 0, 0))
    # Crouch, jump, land.
    d.arms(43, LOW_SWING, LOW_SWING); d.legs(43, SQUAT, SQUAT)
    d.body(43, pelvis=(10, 0, 0), pelvis_pos=(0, -0.14, 0), spine=(14, 0, 0), head=(10, 0, 0))
    d.arms(53, OVERHEAD, OVERHEAD); d.legs(53, STRAIGHT, STRAIGHT)
    d.body(53, pelvis=(-4, 0, 0), pelvis_pos=(0, 0.16, 0), spine=(-8, 0, 0), head=(-12, 0, 0))
    d.arms(63, CHEER_A, CHEER_B); d.legs(63, SQUAT, SQUAT)
    d.body(63, pelvis=(6, 0, 0), pelvis_pos=(0, -0.1, 0), spine=(8, 0, 0), head=(4, 0, 0))
    d.arms(77, PUMP_UP, PUMP_UP); d.legs(77, SOFT, SOFT); d.body(77, pelvis_pos=(0, -0.02, 0), head=(-10, 0, 0))
    d.face(1, smile=0.5)
    d.face(43, brow_furrow=0.3, squint=0.4, smile=0.3)
    d.face(53, mouth_open=0.7, brow_up=0.8, smile=0.4)
    d.face(77, smile=0.9, mouth_open=0.35, squint=0.3)
    return d


def shoulder_shimmy():
    d = Dance("shoulder_shimmy", "Default: Shoulder Shimmy Step",
              "Quick alternating shoulder shimmy with bent arms and small side steps.", 97)
    for i, f in enumerate(range(1, 97, 6)):
        left = i % 2 == 0
        step_l = (i // 2) % 2 == 0
        d.arms(f, BENT_FWD, BENT_FWD)
        d.legs(f, STEP_UP if (step_l and left) else SOFT, STEP_UP if (not step_l and left) else SOFT)
        sway = 1 if step_l else -1
        d.body(f, pelvis=(0, 4 * sway, 3 * sway), pelvis_pos=(0.03 * sway, -0.03, 0),
               spine=(0, 8 if left else -8, 0), head=(0, -5 if left else 5, 0),
               clav_l=(0, 14 if left else 0, 0), clav_r=(0, 0 if left else 14, 0))
    d.face(1, smile=0.6, squint=0.3)
    d.face(49, smile=0.75, smile_l=0.2, brow_l=0.3)
    return d


def point_and_pose():
    d = Dance("point_and_pose", "Default: Point & Pose",
              "Point up, switch sides, reach out and finish on a confident pose.", 109)
    steps = [
        (1, REST, REST, SOFT, SOFT, (0, 0, 0), (0, 0, 0)),
        (13, REST, OVERHEAD, SOFT, PLANT, (0, -8, 4), (-14, -8, 0)),
        (25, REST, OVERHEAD, SOFT, PLANT, (0, -8, 4), (-14, -8, 0)),
        (37, OVERHEAD, REST, PLANT, SOFT, (0, 8, -4), (-14, 8, 0)),
        (49, OVERHEAD, REST, PLANT, SOFT, (0, 8, -4), (-14, 8, 0)),
        (61, REACH_FWD, REACH_FWD, SQUAT, SQUAT, (8, 0, 0), (6, 0, 0)),
        (73, SIDE_OUT, DOWN_STRAIGHT, SOFT, STEP_UP, (0, 10, 6), (0, 12, 6)),
        (89, SIDE_OUT, DOWN_STRAIGHT, SOFT, STEP_UP, (0, 10, 6), (0, 12, 6)),
    ]
    for f, al, ar, ll, lr, pelvis, head in steps:
        d.arms(f, al, ar)
        d.legs(f, ll, lr)
        dip = -0.1 if ll is SQUAT else -0.02
        d.body(f, pelvis=pelvis, pelvis_pos=(0, dip, 0), spine=(0, pelvis[1] * 0.6, 0), head=head)
    d.face(1, smile=0.4)
    d.face(13, smile=0.7, eye_gaze_y=0.5, brow_up=0.3)
    d.face(37, smile=0.7, eye_gaze_y=0.5, brow_up=0.3)
    d.face(73, smile_r=0.6, smile=0.3, squint=0.35, brow_r=0.3)
    return d


def side_shuffle():
    d = Dance("side_shuffle", "Default: Side Shuffle Groove",
              "Light side-to-side shuffle with swinging arms and a bouncy groove. Loops cleanly.", 97)
    for i, f in enumerate(range(1, 97, 6)):
        phase = i % 4
        right = phase in (0, 1)
        lift = phase in (0, 2)
        sway = 1 if right else -1
        d.legs(f, STEP_UP if (lift and not right) else PLANT if not right else SOFT,
               STEP_UP if (lift and right) else PLANT if right else SOFT)
        d.arms(f, GROOVE_OUT if right else GROOVE_IN, GROOVE_IN if right else GROOVE_OUT)
        d.body(f, pelvis=(0, 10 * sway, 4 * sway), pelvis_pos=(0.07 * sway, -0.05 if lift else -0.02, 0),
               spine=(4, -6 * sway, -4 * sway), head=(0, 8 * sway, 0))
    d.face(1, smile=0.65, brow_up=0.15)
    d.face(49, smile=0.8, mouth_open=0.15, eye_gaze_x=0.3)
    return d


if __name__ == "__main__":
    for build in (bounce_clap, arm_wave_flow, hype_jump, shoulder_shimmy, point_and_pose, side_shuffle):
        p = build().write()
        print("wrote", p.relative_to(ROOT))
