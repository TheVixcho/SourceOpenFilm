//! Cloth physics for the `$cloth_*` joints.
//!
//! Deadlock skins its cloth to particle joints (`$cloth_m<mesh>p<n>`, all
//! children of the model root) that the game simulates at run time. `follow`
//! carries them rigidly with the body; this module makes them hang, swing and
//! flutter: a position-based (Verlet) simulation where every particle is
//! linked to its nearest neighbours of the same cloth mesh, the top band of
//! each mesh stays pinned to its carried position, the rest is pulled back to
//! it by a shape spring and pushed out of the body's capsules.
//!
//! The simulation runs in world space on the final joint matrices, so moving
//! the model (transform keys, walk clips) drags the cloth too. It is driven
//! by a monotonic clock: the timeline time in the Editor (deterministic for
//! export), wall time in the previews. Going back in time, or a jump, resets
//! it to the carried pose and lets it settle.

use super::NodeData;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Cloth physics settings of one model.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClothSettings {
    pub enabled: bool,
    /// 0 = carried rigidly (as without physics), 1 = fully simulated.
    pub influence: f32,
    /// Gravity multiplier (1 = 9.8 m/s²).
    pub gravity: f32,
    /// Pull back to the carried shape (0 = loose, 1 = rigid).
    pub stiffness: f32,
    /// Velocity lost per step (air drag).
    pub damping: f32,
    /// Top fraction of each cloth piece held to the body.
    pub pin_height: f32,
    /// Wind acceleration (m/s²).
    pub wind: f32,
    /// Wind direction around the vertical axis (degrees, 0 = +Z).
    pub wind_dir_deg: f32,
    /// Gusts and flutter on top of the steady wind (0..1).
    pub turbulence: f32,
    /// Push the cloth out of the body's capsules.
    pub collisions: bool,
}

impl Default for ClothSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            influence: 1.0,
            gravity: 1.0,
            stiffness: 0.15,
            damping: 0.06,
            pin_height: 0.18,
            wind: 0.0,
            wind_dir_deg: 0.0,
            turbulence: 0.35,
            collisions: true,
        }
    }
}

/// Material presets offered by the panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClothPreset {
    Silk,
    Cotton,
    Leather,
    Heavy,
}

impl ClothPreset {
    pub const ALL: [ClothPreset; 4] = [ClothPreset::Silk, ClothPreset::Cotton, ClothPreset::Leather, ClothPreset::Heavy];

    /// i18n key of the preset name.
    pub fn key(self) -> &'static str {
        match self {
            ClothPreset::Silk => "cloth_preset_silk",
            ClothPreset::Cotton => "cloth_preset_cotton",
            ClothPreset::Leather => "cloth_preset_leather",
            ClothPreset::Heavy => "cloth_preset_heavy",
        }
    }

    /// Material values of the preset; wind, collisions and influence are kept.
    pub fn apply(self, s: &mut ClothSettings) {
        let (gravity, stiffness, damping, pin_height) = match self {
            ClothPreset::Silk => (0.8, 0.04, 0.03, 0.12),
            ClothPreset::Cotton => (1.0, 0.15, 0.06, 0.18),
            ClothPreset::Leather => (1.1, 0.35, 0.12, 0.25),
            ClothPreset::Heavy => (1.4, 0.25, 0.2, 0.2),
        };
        s.gravity = gravity;
        s.stiffness = stiffness;
        s.damping = damping;
        s.pin_height = pin_height;
    }
}

/// Saved default of a model: `<model>.cloth.json` next to its `.glb`.
pub fn profile_path(glb: &Path) -> PathBuf {
    glb.with_extension("cloth.json")
}

/// The model's saved cloth settings, if any.
pub fn load_profile(glb: &Path) -> Option<ClothSettings> {
    let text = std::fs::read_to_string(profile_path(glb)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Save `s` as the model's default cloth settings.
pub fn save_profile(glb: &Path, s: &ClothSettings) -> Result<PathBuf, String> {
    let path = profile_path(glb);
    if path.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("steamapps")) {
        return Err("Refusing to write the cloth profile inside the game install.".into());
    }
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("Could not save {}: {e}", path.display()))?;
    Ok(path)
}

/// Number of cloth joints among `nodes`.
pub(super) fn cloth_joint_count(nodes: &[NodeData]) -> usize {
    nodes.iter().filter(|n| is_cloth(&n.name)).count()
}

fn is_cloth(name: &str) -> bool {
    name.starts_with("$cloth")
}

/// Cloth mesh of a particle joint: `$cloth_m0p12` → `$cloth_m0`.
fn mesh_key(name: &str) -> &str {
    match name.rfind('p') {
        Some(i) if i > "$cloth".len() && name[i + 1..].chars().all(|c| c.is_ascii_digit()) && i + 1 < name.len() => &name[..i],
        _ => name,
    }
}

/// Body capsules: bone, bone ending the segment, radius in model units.
const BODY: [(&str, &str, f32); 13] = [
    ("pelvis", "spine_1", 0.13),
    ("spine_1", "spine_3", 0.14),
    ("spine_3", "neck_0", 0.12),
    ("neck_0", "head", 0.06),
    ("leg_upper_L", "leg_lower_L", 0.09),
    ("leg_upper_R", "leg_lower_R", 0.09),
    ("leg_lower_L", "ankle_L", 0.065),
    ("leg_lower_R", "ankle_R", 0.065),
    ("arm_upper_L", "arm_lower_L", 0.055),
    ("arm_upper_R", "arm_lower_R", 0.055),
    ("arm_lower_L", "hand_L", 0.045),
    ("arm_lower_R", "hand_R", 0.045),
    ("ankle_L", "ball_L", 0.05),
];

/// Neighbours linked to each particle.
const LINKS_PER_PARTICLE: usize = 4;
/// Fixed simulation step (seconds).
const STEP: f32 = 1.0 / 120.0;
/// Most steps per frame; a slower frame runs in slow motion instead of exploding.
const MAX_STEPS: usize = 12;
/// A time jump longer than this restarts the simulation.
const MAX_GAP: f32 = 0.5;
/// Steps run after a restart so the cloth starts hanging, not in its bind shape.
const SETTLE_STEPS: usize = 90;
const ITERATIONS: usize = 4;

struct Particle {
    node: usize,
    /// Height in its cloth mesh, 0 = lowest particle, 1 = highest.
    height: f32,
    pos: Vec3,
    prev: Vec3,
    /// Flutter phase.
    phase: f32,
    /// Body capsules close enough to touch: index into `bodies`, radius.
    colliders: Vec<(usize, f32)>,
}

/// Simulation state of one model instance.
#[derive(Default)]
pub(super) struct ClothSim {
    signature: (usize, usize),
    particles: Vec<Particle>,
    links: Vec<(u32, u32)>,
    /// Body capsules: (bone, end bone).
    bodies: Vec<(usize, usize)>,
    /// Carried positions of the previous frame.
    targets: Vec<Vec3>,
    last_t: Option<f32>,
}

fn translation(m: &Mat4) -> Vec3 {
    m.w_axis.truncate()
}

fn closest_on_segment(a: Vec3, b: Vec3, p: Vec3) -> Vec3 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-10 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl ClothSim {
    /// Simulate the cloth joints of `world` (final joint matrices, world
    /// space, cloth already carried by the body) up to time `t` (seconds).
    pub fn step(&mut self, s: &ClothSettings, nodes: &[NodeData], by_name: &HashMap<String, usize>, world: &mut [Mat4], t: f32) {
        if world.len() != nodes.len() {
            return;
        }
        let signature = (nodes.len(), cloth_joint_count(nodes));
        if signature.1 == 0 {
            return;
        }
        let targets: Vec<Vec3> = if self.signature == signature {
            self.particles.iter().map(|p| translation(&world[p.node])).collect()
        } else {
            Vec::new()
        };
        let gap = self.last_t.map(|last| t - last);
        let restart = self.signature != signature || !matches!(gap, Some(g) if (0.0..=MAX_GAP).contains(&g));
        // Model scale: physics in model units, so a scaled model behaves the same.
        let scale = by_name
            .get("pelvis")
            .map(|&i| world[i].x_axis.truncate().length())
            .filter(|s| *s > 1e-4)
            .unwrap_or(1.0);
        if restart {
            self.rebuild(nodes, by_name, world, scale, signature);
            self.last_t = Some(t);
            let targets: Vec<Vec3> = self.particles.iter().map(|p| translation(&world[p.node])).collect();
            for _ in 0..SETTLE_STEPS {
                self.substep(s, world, &targets, &targets, 1.0, scale, t);
            }
            self.targets = targets;
        } else {
            let dt = gap.unwrap_or(0.0);
            self.last_t = Some(t);
            if dt > 0.0 {
                let n = ((dt / STEP).ceil() as usize).clamp(1, MAX_STEPS);
                let from = std::mem::take(&mut self.targets);
                for k in 1..=n {
                    let f = k as f32 / n as f32;
                    let at = t - dt * (1.0 - f);
                    self.substep(s, world, &from, &targets, f, scale, at);
                }
            }
            self.targets = targets;
        }
        let influence = s.influence.clamp(0.0, 1.0);
        for (p, target) in self.particles.iter().zip(&self.targets) {
            let offset = (p.pos - *target) * influence;
            world[p.node] = Mat4::from_translation(offset) * world[p.node];
        }
    }

    /// Particles, links and colliders from the current (carried) pose.
    fn rebuild(&mut self, nodes: &[NodeData], by_name: &HashMap<String, usize>, world: &[Mat4], scale: f32, signature: (usize, usize)) {
        self.signature = signature;
        self.bodies = BODY
            .iter()
            .filter_map(|(a, b, _)| Some((*by_name.get(*a)?, *by_name.get(*b)?)))
            .collect();
        let radii: Vec<f32> = BODY
            .iter()
            .filter(|(a, b, _)| by_name.contains_key(*a) && by_name.contains_key(*b))
            .map(|(_, _, r)| r * scale)
            .collect();

        let cloth: Vec<usize> = (0..nodes.len()).filter(|&i| is_cloth(&nodes[i].name)).collect();
        let mut meshes: HashMap<&str, Vec<usize>> = HashMap::new();
        for (k, &n) in cloth.iter().enumerate() {
            meshes.entry(mesh_key(&nodes[n].name)).or_default().push(k);
        }
        let pos: Vec<Vec3> = cloth.iter().map(|&n| translation(&world[n])).collect();
        let mut height = vec![1.0; cloth.len()];
        let mut links = Vec::new();
        for members in meshes.values() {
            let (lo, hi) = members.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &k| (lo.min(pos[k].y), hi.max(pos[k].y)));
            for &k in members {
                height[k] = if hi - lo > 1e-4 { (pos[k].y - lo) / (hi - lo) } else { 1.0 };
                let mut near: Vec<(usize, f32)> = members.iter().filter(|&&o| o != k).map(|&o| (o, (pos[o] - pos[k]).length())).collect();
                near.sort_by(|a, b| a.1.total_cmp(&b.1));
                // Skip far "neighbours" of isolated particles (a different flap).
                let limit = near.first().map_or(0.0, |n| n.1 * 3.0);
                for &(o, d) in near.iter().take(LINKS_PER_PARTICLE) {
                    if d <= limit {
                        links.push(((k.min(o)) as u32, (k.max(o)) as u32));
                    }
                }
            }
        }
        links.sort_unstable();
        links.dedup();
        self.links = links;

        self.particles = cloth
            .iter()
            .enumerate()
            .map(|(k, &node)| {
                let p = pos[k];
                // Capsules near this particle; it may start closer than the
                // nominal radius (tight clothes), so never push it past its rest.
                let colliders = self
                    .bodies
                    .iter()
                    .zip(&radii)
                    .enumerate()
                    .filter_map(|(bi, (&(a, b), &r))| {
                        let d = (p - closest_on_segment(translation(&world[a]), translation(&world[b]), p)).length();
                        (d < r * 2.5).then_some((bi, r.min(d * 0.9)))
                    })
                    .collect();
                Particle { node, height: height[k], pos: p, prev: p, phase: (k as f32 * 2.399).fract() * std::f32::consts::TAU, colliders }
            })
            .collect();
    }

    /// One fixed step. Targets are blended from `from` to `to` by `f`.
    #[allow(clippy::too_many_arguments)]
    fn substep(&mut self, s: &ClothSettings, world: &[Mat4], from: &[Vec3], to: &[Vec3], f: f32, scale: f32, t: f32) {
        let target = |k: usize| from.get(k).map_or(to[k], |a| a.lerp(to[k], f));
        let pin_top = s.pin_height.clamp(0.0, 1.0);
        let pin = |p: &Particle| if pin_top <= 0.0 { 0.0 } else { smoothstep(1.0 - pin_top - 0.12, 1.0 - pin_top, p.height) };
        let gravity = Vec3::NEG_Y * 9.8 * s.gravity * scale;
        let yaw = s.wind_dir_deg.to_radians();
        let wind_dir = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let keep = 1.0 - s.damping.clamp(0.0, 1.0);
        let h2 = STEP * STEP;

        // Shape spring towards the carried position (1/s²): soft enough at
        // low stiffness for gravity and wind to show, rigid at 1.
        let spring = 20.0 + 4000.0 * s.stiffness.clamp(0.0, 1.0).powi(2);
        for (k, p) in self.particles.iter_mut().enumerate() {
            let gust = 1.0 + s.turbulence * (0.6 * (t * 1.7 + p.phase).sin() + 0.4 * (t * 4.3 + 1.3 * p.phase).sin());
            let accel = gravity + wind_dir * (s.wind * scale * gust) + (target(k) - p.pos) * spring;
            let v = (p.pos - p.prev) * keep;
            p.prev = p.pos;
            p.pos += v + accel * h2;
        }

        let inv_mass: Vec<f32> = self.particles.iter().map(|p| 1.0 - pin(p)).collect();
        for _ in 0..ITERATIONS {
            for &(a, b) in &self.links {
                let (a, b) = (a as usize, b as usize);
                let (wa, wb) = (inv_mass[a], inv_mass[b]);
                if wa + wb < 1e-5 {
                    continue;
                }
                let rest = (target(b) - target(a)).length();
                let d = self.particles[b].pos - self.particles[a].pos;
                let len = d.length();
                if len < 1e-7 {
                    continue;
                }
                let corr = d * ((len - rest) / (len * (wa + wb)));
                self.particles[a].pos += corr * wa;
                self.particles[b].pos -= corr * wb;
            }
        }

        // Pins.
        let reach = 0.5 * scale;
        for (k, p) in self.particles.iter_mut().enumerate() {
            let goal = target(k);
            let w = pin(p);
            p.pos = p.pos.lerp(goal, w);
            // Never further than half a metre: a joint that far is a glitch.
            let off = p.pos - goal;
            if off.length() > reach {
                p.pos = goal + off.normalize() * reach;
            }
        }

        if s.collisions {
            for p in &mut self.particles {
                for &(bi, r) in &p.colliders {
                    let (a, b) = self.bodies[bi];
                    let c = closest_on_segment(translation(&world[a]), translation(&world[b]), p.pos);
                    let d = p.pos - c;
                    let len = d.length();
                    if len < r && len > 1e-6 {
                        p.pos = c + d * (r / len);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    fn node(name: &str) -> NodeData {
        NodeData { name: name.into(), parent: None, base_t: Vec3::ZERO, base_r: Quat::IDENTITY, base_s: Vec3::ONE }
    }

    /// A 3×3 sheet hanging in front of a pelvis, top row at y = 1.
    fn sheet() -> (Vec<NodeData>, HashMap<String, usize>, Vec<Mat4>) {
        let mut nodes = vec![node("root"), node("pelvis"), node("spine_1")];
        let mut world = vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::Y), Mat4::from_translation(Vec3::Y * 1.3)];
        for row in 0..3 {
            for col in 0..3 {
                nodes.push(node(&format!("$cloth_m0p{}", row * 3 + col)));
                world.push(Mat4::from_translation(Vec3::new(col as f32 * 0.1, 1.0 - row as f32 * 0.1, 0.3)));
            }
        }
        let names = nodes.iter().enumerate().map(|(i, n)| (n.name.clone(), i)).collect();
        (nodes, names, world)
    }

    #[test]
    fn mesh_keys_group_particles() {
        assert_eq!(mesh_key("$cloth_m0p12"), "$cloth_m0");
        assert_eq!(mesh_key("$cloth_m10p3"), "$cloth_m10");
        assert_eq!(mesh_key("$cloth_cape"), "$cloth_cape");
    }

    #[test]
    fn the_top_stays_pinned_and_the_bottom_swings_back_when_the_body_moves() {
        let (nodes, names, rest) = sheet();
        let s = ClothSettings { enabled: true, wind: 0.0, ..Default::default() };
        let mut sim = ClothSim::default();
        let mut world = rest.clone();
        sim.step(&s, &nodes, &names, &mut world, 0.0);
        // Settled: pinned top row where it was, nothing exploded.
        for i in 3..6 {
            assert!((translation(&world[i]) - translation(&rest[i])).length() < 1e-3, "top row moved");
        }
        for m in &world {
            assert!(translation(m).is_finite());
        }
        // The body moves forward fast: the lower row trails behind.
        let step = Mat4::from_translation(Vec3::Z * 0.3);
        let mut moved: Vec<Mat4> = rest.iter().map(|m| step * *m).collect();
        sim.step(&s, &nodes, &names, &mut moved, 1.0 / 30.0);
        let bottom = translation(&moved[10]).z - translation(&(step * rest[10])).z;
        assert!(bottom < -0.01, "bottom should lag behind, got {bottom}");
        let top = translation(&moved[4]).z - translation(&(step * rest[4])).z;
        assert!(top.abs() < 1e-3, "top follows exactly, got {top}");
    }

    #[test]
    fn wind_pushes_the_loose_cloth() {
        let (nodes, names, rest) = sheet();
        // Blowing through the sheet (+Z); along its own plane it would only shear it.
        let s = ClothSettings { enabled: true, wind: 25.0, wind_dir_deg: 0.0, turbulence: 0.0, ..Default::default() };
        let mut sim = ClothSim::default();
        let mut world = rest.clone();
        sim.step(&s, &nodes, &names, &mut world, 0.0);
        let dz = translation(&world[10]).z - translation(&rest[10]).z;
        assert!(dz > 0.02, "wind along +Z, got {dz}");
        // The pinned top row stays.
        assert!((translation(&world[4]) - translation(&rest[4])).length() < 1e-3);
    }

    #[test]
    fn going_back_in_time_restarts() {
        let (nodes, names, rest) = sheet();
        let s = ClothSettings { enabled: true, ..Default::default() };
        let mut sim = ClothSim::default();
        let mut a = rest.clone();
        sim.step(&s, &nodes, &names, &mut a, 2.0);
        let mut b = rest.clone();
        sim.step(&s, &nodes, &names, &mut b, 0.0);
        let mut fresh = ClothSim::default();
        let mut c = rest.clone();
        fresh.step(&s, &nodes, &names, &mut c, 0.0);
        assert!(b.iter().zip(&c).all(|(x, y)| x.abs_diff_eq(*y, 1e-5)));
    }

    #[test]
    fn profiles_round_trip() {
        let dir = std::env::temp_dir().join(format!("sof_cloth_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let glb = dir.join("hero.glb");
        let s = ClothSettings { enabled: true, wind: 3.0, ..Default::default() };
        save_profile(&glb, &s).unwrap();
        assert_eq!(profile_path(&glb), dir.join("hero.cloth.json"));
        assert_eq!(load_profile(&glb), Some(s));
        std::fs::remove_dir_all(dir).ok();
    }
}

#[cfg(test)]
mod real_hero_tests {
    use super::super::*;
    use super::*;
    use std::path::Path;

    /// The archer's coat walks 2 m forward and turns: stays finite, bounded,
    /// and actually moves. `cargo test archer_cloth -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn archer_cloth_is_stable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let glb = root.join("assets/heroes/archer/archer.glb");
        if !glb.is_file() {
            return;
        }
        let cpu = load_cpu_scene(&glb, 32, false).expect("load");
        let s = ClothSettings { enabled: true, wind: 6.0, ..Default::default() };
        let mut sim = ClothSim::default();
        let mut max_off = 0.0f32;
        for f in 0..120 {
            let t = f as f32 / 30.0;
            let body = Mat4::from_rotation_translation(Quat::from_rotation_y(t * 0.8), Vec3::Z * (t * 1.5));
            let carried: Vec<Mat4> = cpu.static_world_mats.iter().map(|m| body * *m).collect();
            let mut world = carried.clone();
            sim.step(&s, &cpu.nodes, &cpu.node_by_name, &mut world, t);
            for (a, b) in world.iter().zip(&carried) {
                let d = (translation(a) - translation(b)).length();
                assert!(d.is_finite());
                max_off = max_off.max(d);
            }
        }
        println!("archer: max cloth offset {max_off:.3} m");
        assert!(max_off > 0.01 && max_off <= 0.5 + 1e-3, "{max_off}");
    }
}
