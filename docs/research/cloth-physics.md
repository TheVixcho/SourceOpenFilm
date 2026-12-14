# Deadlock cloth physics: how the game does it

Research notes for the Physics panel (`studio/src/viewport3d/cloth_sim.rs`).
Measured on Geist, Celeste (`unicorn`), Pocket and Paige (`bookworm`).

Confidence tags: **[data]** read or numerically checked on the game files,
**[VRF]** ValveResourceFormat source or docs, **[3rd]** third-party reverse
engineering (not verified here), **[guess]** inference.

## 1. Where cloth lives

Compiled `<hero>.vmdl_c`, block `PHYS`, key `m_pFeModel` (a "finite element"
particle model). It holds everything the runtime needs. **[data]**

Two read-only ways to get it with the bundled CLI (21.2):

```
Source2Viewer-CLI -i <pak01_dir.vpk> -f models/heroes_wip/geist/geist.vmdl_c -b PHYS      # compiled FeModel, KV3 text on stdout
Source2Viewer-CLI -i <pak01_dir.vpk> -f ...geist.vmdl_c -d -o <dir> --game <citadel dir>  # authored-style .vmdl + *_cloth_proxy*.dmx
```

The second form is already run by `scripts/extract/bodygroups.py`, so
`assets/_raw/<hero>/model.vmdl` has a `Softbody` block (`ClothParams`,
`ClothChain`, `ClothNode`, `ClothShape*`, `ClothEffect*`) for 38 heroes.
That file is VRF's *reconstruction*; VRF calls it experimental and not always
identical. **Load the compiled `PHYS` data, not the reconstruction.** **[VRF]**

What the exported `.glb` already has **[data]**:

- Rest positions of the joints that skin vertices (matches FeModel within 0.4 mm).
- It lacks all parameters, rods, colliders, and particles that skin no vertex:

| hero | FeModel particles | present in GLB |
|---|---|---|
| geist | 615 | 423 |
| unicorn | 542 | 276 |
| pocket | 245 | 186 |
| bookworm | 17 | 17 |

No existing sidecar (`bodygroups`, `npr_materials`) contains cloth data.

Coordinate conversion **[data]**: `glb = (fe.y, fe.z, fe.x) * 0.0254`;
quaternion `(x,y,z,w) -> (y,z,x,w)`. FeModel is inches, X forward, Z up.

## 2. FeModel fields that matter

`m_CtrlName[i]` names particle `i`. Names are body bones, chain bones
(`scarf_4_R`), sheet particles (`$cloth_m<mesh>p<n>`) and chain side particles
(`$cc<bone>_<n>`, which give a chain its orientation). The first
`m_nStaticNodes` follow animation; the rest are simulated. **[data]**

| field | meaning |
|---|---|
| `m_InitPose[i]` | rest `[pos(3), scale, quat(4)]`, model space |
| `m_CtrlOffsets`, `m_CtrlSoftOffsets` | animated *goal* of each `$` particle, skinned to 1-4 bones |
| `m_NodeIntegrator[i]` | `flAnimationForceAttraction`, `flAnimationVertexAttraction`, `flPointDamping`, `flGravity` |
| `m_Rods` | distance constraint: `nNode[2]`, `flMinDist`, `flMaxDist`, `flWeight0`, `flRelaxationFactor` |
| `m_NodeInvMasses`, `m_NodeCollisionRadii`, `m_DynNodeFriction` | per particle (radii and friction are indexed `i - m_nStaticNodes`) |
| `m_NodeBases` | how to rebuild a joint's rotation from four particles |
| `m_AnimStrayRadii` | maximum distance from the goal |
| `m_TaperedCapsuleRigids`, `m_SphereRigids`, `m_BoxRigids`, `m_CollisionPlanes` | colliders in a bone's local space, with `nCollisionMask` |
| `m_Effects` | named wind / stiffen effects |
| `m_Twists`, `m_LockToParent`, `m_ReverseOffsets`, `m_Ropes` | chain refinements (second phase) |

Verified relations (use them as the specification):

- **Goal points** **[data, error 0.000 on 1243 particles]**:
  `p = parent ⊗ vOffset`; then for each soft offset of that particle, in order:
  `p = lerp(p, parent2 ⊗ vOffset2, flAlpha)`.
  At runtime, per influence: `delta_bone = world * inverse(rest_world)`, applied
  to the rest point `InitPose[parent] ⊗ vOffset` converted to GLB space.
- **Joint rotation** **[data, median 0.000°, p90 0.11° on 996 nodes]**:
  `Y = norm(p[nNodeY1]-p[nNodeY0])`, `X = norm(x - Y*dot(x,Y))` with
  `x = p[nNodeX1]-p[nNodeX0]`, `Z = X × Y`,
  `q = quat(columns X,Y,Z) * qAdjust` (FeModel axes).
  Write `q * conj(q_init)` (axis-converted) onto the GLB rest rotation.
- **Goal strength** **[data, VRF]**: `flAnimationForceAttraction = goal_strength³`.
- **Goal damping** **[VRF, checked]**:
  `va = 1 - ((1-fa) / (sqrt((1-fa)*fa + d²) + d))² * fa`.
- **Gravity** **[data]**: `flGravity = 360 * gravity_z` in/s², so the default is
  9.14 m/s², with per-node scales (Pocket gun strap 4×, Geist fur 1.5×).
- **Rods** **[data: rest length inside [min,max] for every rod; VRF: weight is
  the first node's share]**:
  `corr = (len - clamp(len,min,max)) * relax; a += dir*corr*w0; b -= dir*corr*(1-w0)`.
- **Wind vectors** **[VRF, data]**: `Strength` is units/s; mph × 17.6.

## 3. Animation and simulation blend

- Static nodes follow animation exactly. Dynamic nodes are pulled to the goal
  point each step: `x = lerp(x, goal, ForceAttraction)`, and
  `velocity *= 1 - VertexAttraction`. This applies when
  `m_nDynamicNodeFlags & 0x80`, which all four heroes set. **[3rd]**
- Stray radius clamps the node to a sphere around its goal, scaled by
  `flRelaxationFactor`. **[guess from the name and fields]**
- Damping by `flPointDamping` is 0 on all four heroes. **[data]**
- Fixed step 1/60 s, also used to pre-settle new cloth. **[3rd]**
- Animations can drive cloth with `AE_CL_CLOTH_STIFFEN` (`Value`, `SpeedIn`,
  `SpeedOut`, `Length`, `VertexSet`) and `AE_CL_CLOTH_EFFECT`
  (`FeEffectName`, `peaktailend` envelope in seconds). **[data, CSDK fgd]**

## 4. Collision and wind

- Colliders are authored per hero on bones (below). `ClothShapeCapsule` has two
  end points and two radii. Celeste also has 60 collision planes on `spine_2`
  that flatten the ponytail against her back. **[data]**
- World/ground collision is game-data driven (`cloth_ground_plane`,
  `trace_raise`). **[CSDK fgd]**
- There is **no ambient wind**: `m_flWindage`, `m_flWindDrag` and the air drag
  defaults are 0 on all four heroes. Wind exists only as named effects. **[data]**
- Pocket's six directional effects (FeModel units/s, `AirToCloth 0.1`,
  `Choppiness 0.01`): FWD `[-0.337, 0.003, 0.103]` plus one vortex (0.88, cell
  32), BCK `[0.336,-0.002,-0.106]`, LEFT `[0.005,-0.340,-0.089]`, RIGHT
  `[-0.017,0.340,-0.089]`, UP `[-0.193,0.003,0.295]`, DWN `[-0.262,0.003,-0.235]`.
  They are subtle pose nudges (0.02 mph), not weather.
- Effect response: node velocity is pushed toward the air velocity by
  `min(1, |difference| * AirToCloth)`. **[3rd]**
- 10 extracted heroes have wind effects. Celeste has one `ClothEffectStiffen`
  (`portrait`, 50).

## 5. Pieces per hero (real values)

Pieces are connected components of the rod graph over dynamic nodes. FeModel
does not name them; names below are chain names, or **[guess]** from the driving
bones. `g` = goal strength (0 loose, 1 follows animation). Radii in inches.

**Lady Geist**: 615 particles, 26 static, 3337 rods.

| piece | dynamic | g (mean) | gravity | radius | notes |
|---|---|---|---|---|---|
| long dress / shawl sheet `$cloth_m0` | 579 | 0.15-1.00 (0.76) | 1× | 0.15-2.4 | leg driven, friction 1; over half the particles have g = 1 |
| `fur_Lft` chain | 6 | 0.25-0.50 | 1.5× | 1.0 | friction 0.8, motion_bias 0.25 |
| `earring_R` | 2 | 0.10 | 1× | 0.3 | |

Also static/short chains `feather`, `lock` (g 0.02, stray 0.8).
Colliders: capsules `spine_2` (6.0-7.8), `clavicle_R` (3.0-4.5), both
`leg_upper` (4.4-5.5), `arm_lower_R` (4.1-4.4); spheres `head` 4.3, `spine_2`
5.5; two boxes on `head`.

**Celeste** (`unicorn`): 542 particles, 139 static, 5386 rods.

| piece | dynamic | g | gravity | radius | stray |
|---|---|---|---|---|---|
| coat/skirt sheets `$cloth_m1`, `$cloth_m2` (L/R) | 98 + 98 | 0.30 | 1× | 1.0 | 0-1.2 |
| `ponytail` | 84 | 0.10 | 1× | 1.0 | 4-16 |
| `hair_ribbon` L, R | 20 + 20 | 0.10-0.60 | 1× | 0.25 | 1-4 |
| `hair_tress` R | 16 | 0.20-0.60 | 1× | 0.5 | 1-2 |
| arm sheets `$cloth_m0` L, R | 6 + 6 | 0.00 | 1× | 0 | 2 |
| `earring` L, R | 4 + 4 | 0.40 | 1× | 0.2-0.4 | |
| `wrist_dangle` a, b | 3 + 2 | 0.40-0.80 | 1× | 0 | 1.5 |
| `necklace` | 2 | 0.30 | 1× | 1.0 | |

19 tapered capsules (pelvis 7-8, spine_0 7-7.5, legs 3-7, arms 3.5-4, head
4.5-5.5), mask 7.

**Pocket**: 245 particles, 64 static, 1009 rods.

| piece | dynamic | g (mean) | gravity | radius |
|---|---|---|---|---|
| coat sheet `$cloth_m0` (spine driven) | 119 | 0.31-1.00 (0.61) | 1× | 0-3 |
| `scarf` L, R | 14 + 14 | 0.20-0.60 | 1× | 1.5-2.5 |
| `gun_strap` | 12 | 0.40 | 4× | 2.0 |
| `hair` L, R | 2 + 2 | 0.375 | 1× | 0.45 |
| `necktie` L, R | 2 + 2 | 0.45 | 1× | 0.1 |

Colliders: capsules on arms (3.4-4.1), `spine_0` (8.2-9.4), legs (4.7-5.3),
`neck_0` 4.7, `hand_R` (3.5-4.7); spheres `pelvis` 8.2, `head` 5.6.

**Paige** (`bookworm`): 17 particles, 10 static, 11 rods, **no `$cloth` joints**.

| chain | dynamic | g | friction |
|---|---|---|---|
| `bookmark` | 3 | 0.10-0.90 (stray 2-8) | 0-0.1 |
| `necklace` | 2 | 0.60-0.95 | 1.0 |
| `hair` | 2 | 0.60-0.80 | 0.1 |

Capsules on legs; spheres `pelvis` 5.5, `head` 6.4, three on `spine_3`; a box on
`book_cover_0_R`.

## 6. Gaps in the current `cloth_sim.rs` (as of this research)

1. Only `$cloth*` names are simulated, so chains (scarf, ponytail, hair,
   straps) never move and Paige reports "no cloth joints".
2. Particles come from the GLB: a third of the sheet particles are missing on
   Geist and Celeste (5% on Pocket).
3. Links are 4 nearest neighbours; the game's rods are available exactly.
4. Joints are only translated, not rotated (affects skinning).
5. Pinning by height and one global stiffness replace authored static nodes and
   per-node goal strength (Geist's dress would be far too loose).
6. Goals come from nearest-bone rigid carry (`follow.rs`) instead of the game's
   skin offsets.
7. Capsules are a hard-coded generic set.

## 7. Recommendation

**Data.** In `scripts/extract/`, parse `m_pFeModel` from `-b PHYS` output into
`<model>.femodel.json` beside the `.glb` (git-ignored with `assets/`). Do not
use `<model>.cloth.json`: it is already the user's settings profile. Extract on
model extraction plus a `refresh-cloth` subcommand; imported skins need their
own FeModel. Binary `#[...]` blobs in the dump are hull data, outside
`m_pFeModel`. Keep the present heuristic only as fallback when the sidecar is
missing.

**Solver** (fixed 1/60 s, scaled by model scale):

1. Goals: `$` particles from skin offsets; named bones from their animated pose.
2. Static nodes = goal.
3. Dynamic: Verlet with `flGravity`, then wind.
4. Animation attraction (section 3).
5. Rods, a few iterations (start with 2-4 and tune; the game's count is unknown).
6. Stray radius, then tapered capsule / sphere / box / plane collision with the
   node radius, friction on contact.
7. Positions and `m_NodeBases` rotations into the joint matrices.

Pre-settle on restart (already done) and pre-roll from before the current frame
when scrubbing or exporting, so results do not depend on where playback began.
Second phase: twists, lock-to-parent, clip `AE_CL_CLOTH_*` events.

**Cannot be reproduced exactly:** Valve's solver (`vphysics2.dll`) is closed, so
solve order, iteration count, local-space inertia (`local_force`,
`local_rotation`), capsule tunnelling handling, vortex noise and world traces are
approximations.

**UI.** Default preset "Game" = authored values, all modifiers neutral.

- Presets: Game, Floaty, Heavy, Stiff, Storm; each only sets modifiers.
- Wind: direction dial, strength (m/s), gustiness, "relative to camera / world";
  separate "use game wind effects" toggle. User wind is our addition.
- Per piece (rows built from the components; merge L/R): on/off, "hold shape"
  as a *bias added to goal strength* before cubing (mirrors ModelDoc's
  `goal_strength_bias`), gravity multiplier, damping bias, wind amount.
- Advanced: collisions on/off, collider scale, show particles and colliders.
- Save as `{ global, pieces: { "<name>": overrides } }` in `<model>.cloth.json`.

## 8. Sources and licences

| source | licence | reuse |
|---|---|---|
| [ValveResourceFormat](https://github.com/ValveResourceFormat/ValveResourceFormat) (`FeModel.cs`, `IO/Extract/Cloth/`, PR #1317) | MIT | code and formulas, with notice; compatible with this GPL-3.0 project |
| [VRF format support](https://s2v.app/ValveResourceFormat/guides/format-support.html) | project docs | facts; states there is no cloth solver in VRF |
| [Dotadex issue #31](https://github.com/S1nuxoff/Dotadex/issues/31) (Dota 2 FeModel solver notes) | no licence confirmed | ideas only, no code; its claims are unverified |
| [S&box cloth wiki](https://wiki.facepunch.com/sbox/Cloth_Physics), [Valve wiki](https://developer.valvesoftware.com/wiki/Cloth_Simulation) | not checked (both fetches failed: 404 and 403; seen only as search snippets) | background only |
| `Reduced_CSDK_13` `game/core/models_base.fgd`, ModelDoc settings | Valve SDK, proprietary | parameter names and meanings only; ship nothing |
| Game files | Valve | read locally at runtime, never committed |

The CSDK holds no hero `.vmdl` sources and no solver documentation beyond the
animation event definitions.

If the implementation uses this, add to the in-app credits
(`app/settings_ui/about.rs`): VRF scope now includes cloth format and formulas;
Dotadex as consulted (solver behaviour, no code).
