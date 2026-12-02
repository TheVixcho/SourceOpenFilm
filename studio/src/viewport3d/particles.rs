//! 3D particle emitters, multi-layer `.vpcf` JSON asset parsing, local VFX discovery,
//! and deterministic CPU-to-GPU billboard simulation.

use super::*;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ParticleEmitter {
    pub name: String,
    pub vpk_path: Option<String>,
    pub sprite_png: Option<String>,
    pub enabled: bool,
    pub pos: [f32; 3],
    pub color: [f32; 3],
    pub scale: f32,
    pub count: u32,
    pub speed: f32,
    pub gravity: f32,
    pub lifetime: f32,
    pub spread: f32,
    pub additive: bool,
    pub start_frame: i32,
    pub end_frame: i32,
    /// Overall size multiplier: scales the particle sprites *and* the volume
    /// they travel through (speed/gravity), around `pos`.
    #[serde(default = "default_fx_size")]
    pub size: f32,
}

fn default_fx_size() -> f32 {
    1.0
}

impl ParticleEmitter {
    pub fn preset(kind: &str, start_frame: i32, end_frame: i32) -> Self {
        match kind {
            "sparks" => Self {
                name: "Sparks Burst".to_string(),
                vpk_path: None,
                sprite_png: None,
                enabled: true,
                pos: [0.0, 1.2, 0.0],
                color: [1.0, 0.65, 0.22],
                scale: 0.14,
                count: 40,
                speed: 2.4,
                gravity: -2.2,
                lifetime: 1.1,
                spread: 1.0,
                additive: true,
                start_frame,
                end_frame,
                size: 1.0,
            },
            "smoke" => Self {
                name: "Smoke Plume".to_string(),
                vpk_path: None,
                sprite_png: None,
                enabled: true,
                pos: [0.0, 0.3, 0.0],
                color: [0.72, 0.76, 0.82],
                scale: 0.42,
                count: 32,
                speed: 0.9,
                gravity: 0.75,
                lifetime: 2.2,
                spread: 0.55,
                additive: false,
                start_frame,
                end_frame,
                size: 1.0,
            },
            "embers" => Self {
                name: "Fire Embers".to_string(),
                vpk_path: None,
                sprite_png: None,
                enabled: true,
                pos: [0.0, 0.4, 0.0],
                color: [1.0, 0.36, 0.12],
                scale: 0.12,
                count: 48,
                speed: 1.2,
                gravity: 1.1,
                lifetime: 1.9,
                spread: 0.7,
                additive: true,
                start_frame,
                end_frame,
                size: 1.0,
            },
            _ => Self {
                name: "Mystic Aura".to_string(),
                vpk_path: None,
                sprite_png: None,
                enabled: true,
                pos: [0.0, 1.0, 0.0],
                color: [0.35, 0.82, 1.0],
                scale: 0.18,
                count: 36,
                speed: 0.8,
                gravity: 0.35,
                lifetime: 1.8,
                spread: 0.85,
                additive: true,
                start_frame,
                end_frame,
                size: 1.0,
            },
        }
    }
}

/// One visual emitter layer parsed from a Deadlock `.vpcf_c` definition (or custom sprite).
#[derive(Clone, Debug)]
pub struct LocalParticleLayer {
    pub name: String,
    pub vpk_path: Option<String>,
    pub sprite_png: Option<PathBuf>,
    pub color: [f32; 3],
    pub scale: f32,
    pub count: u32,
    pub speed: f32,
    pub gravity: f32,
    pub lifetime: f32,
    pub additive: bool,
}

impl LocalParticleLayer {
    pub fn parse_from_json(
        val: &serde_json::Value,
        fallback_name: &str,
        fallback_sprite: Option<PathBuf>,
    ) -> Self {
        let color = val
            .get("color")
            .and_then(|c| c.as_array())
            .map(|a| {
                [
                    a.first().and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                    a.get(1).and_then(|v| v.as_f64()).unwrap_or(0.7) as f32,
                    a.get(2).and_then(|v| v.as_f64()).unwrap_or(0.3) as f32,
                ]
            })
            .unwrap_or([1.0, 0.72, 0.35]);
        let name = val
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_name)
            .to_string();
        let vpk_path = val
            .get("vpk_path")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let sprite_png = val
            .get("sprite_png")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or(fallback_sprite);
        Self {
            name,
            vpk_path,
            sprite_png,
            color,
            scale: (val.get("radius").and_then(|v| v.as_f64()).unwrap_or(0.14) as f32)
                .clamp(0.03, 1.5),
            count: (val.get("max_particles").and_then(|v| v.as_u64()).unwrap_or(40) as u32)
                .clamp(4, 220),
            speed: (val.get("rate").and_then(|v| v.as_f64()).unwrap_or(20.0) as f32 * 0.08)
                .clamp(0.4, 5.0),
            gravity: val.get("gravity").and_then(|v| v.as_f64()).unwrap_or(-0.5) as f32,
            lifetime: (val.get("lifetime").and_then(|v| v.as_f64()).unwrap_or(1.6) as f32)
                .clamp(0.1, 10.0),
            additive: val.get("additive").and_then(|v| v.as_bool()).unwrap_or(true),
        }
    }

    pub fn to_emitter(&self, pos: [f32; 3], end_frame: i32) -> ParticleEmitter {
        ParticleEmitter {
            name: self.name.clone(),
            vpk_path: self.vpk_path.clone(),
            sprite_png: self.sprite_png.as_ref().map(|p| p.display().to_string()),
            enabled: true,
            pos,
            color: self.color,
            scale: self.scale,
            count: self.count,
            speed: self.speed,
            gravity: self.gravity,
            lifetime: self.lifetime,
            spread: 0.75,
            additive: self.additive,
            start_frame: 1,
            end_frame,
            size: 1.0,
        }
    }
}

/// Extracted Deadlock VFX or user custom particle asset stored under `assets/particles/<name>/`.
#[derive(Clone, Debug)]
pub struct LocalParticleAsset {
    pub name: String,
    pub vpk_path: Option<String>,
    pub dir: PathBuf,
    pub sprite_png: Option<PathBuf>,
    pub color: [f32; 3],
    pub scale: f32,
    pub count: u32,
    pub speed: f32,
    pub gravity: f32,
    pub lifetime: f32,
    pub additive: bool,
    pub layers: Vec<LocalParticleLayer>,
}

impl LocalParticleAsset {
    pub fn parse_from_json(
        val: &serde_json::Value,
        fallback_name: &str,
        dir: PathBuf,
    ) -> Self {
        let fallback_sprite = first_png_in_tree(&dir);
        let root_layer = LocalParticleLayer::parse_from_json(val, fallback_name, fallback_sprite);
        let layers: Vec<LocalParticleLayer> = val
            .get("layers")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .enumerate()
                    .map(|(i, item)| {
                        LocalParticleLayer::parse_from_json(
                            item,
                            &format!("{}_{}", root_layer.name, i + 1),
                            None,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            name: root_layer.name,
            vpk_path: root_layer.vpk_path,
            dir,
            sprite_png: root_layer.sprite_png,
            color: root_layer.color,
            scale: root_layer.scale,
            count: root_layer.count,
            speed: root_layer.speed,
            gravity: root_layer.gravity,
            lifetime: root_layer.lifetime,
            additive: root_layer.additive,
            layers,
        }
    }

    pub fn from_custom_sprite(png_path: PathBuf) -> Self {
        let name = png_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom_vfx")
            .to_string();
        let dir = png_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            name,
            vpk_path: None,
            dir,
            sprite_png: Some(png_path),
            color: [1.0, 1.0, 1.0],
            scale: 0.24,
            count: 36,
            speed: 1.4,
            gravity: -0.25,
            lifetime: 1.6,
            additive: true,
            layers: Vec::new(),
        }
    }

    pub fn to_emitters(&self, pos: [f32; 3], end_frame: i32) -> Vec<ParticleEmitter> {
        if !self.layers.is_empty() {
            return self
                .layers
                .iter()
                .map(|ly| ly.to_emitter(pos, end_frame))
                .collect();
        }
        vec![ParticleEmitter {
            name: self.name.clone(),
            vpk_path: self.vpk_path.clone(),
            sprite_png: self.sprite_png.as_ref().map(|p| p.display().to_string()),
            enabled: true,
            pos,
            color: self.color,
            scale: self.scale,
            count: self.count,
            speed: self.speed,
            gravity: self.gravity,
            lifetime: self.lifetime,
            spread: 0.75,
            additive: self.additive,
            start_frame: 1,
            end_frame,
            size: 1.0,
        }]
    }
}

pub(super) fn first_png_in_tree(dir: &Path) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    let mut found = Vec::new();
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("png"))
                .unwrap_or(false)
            {
                found.push(p);
            }
        }
    }
    found.sort();
    found.into_iter().next()
}

/// Scan `assets/particles/` (plus any extra user-configured VFX dirs) for saved particle VFX.
pub fn scan_local_particles(root: &Path, extra_dirs: &[String]) -> Vec<LocalParticleAsset> {
    let mut out = Vec::new();
    let base = root.join("assets").join("particles");
    if let Ok(entries) = std::fs::read_dir(&base) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let dir_name = dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("particle")
                .to_string();
            let json_path = dir.join("particle.json");
            if let Ok(raw) = std::fs::read_to_string(&json_path) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    out.push(LocalParticleAsset::parse_from_json(&val, &dir_name, dir));
                    continue;
                }
            }
            if let Some(sprite) = first_png_in_tree(&dir) {
                out.push(LocalParticleAsset {
                    name: dir_name,
                    vpk_path: None,
                    dir,
                    sprite_png: Some(sprite),
                    color: [1.0, 0.72, 0.35],
                    scale: 0.16,
                    count: 40,
                    speed: 1.6,
                    gravity: -0.4,
                    lifetime: 1.5,
                    additive: true,
                    layers: Vec::new(),
                });
            }
        }
    }
    // Also discover user-supplied particle/sprite VFX placed inside added Sources folders
    for raw_folder in extra_dirs {
        let folder = PathBuf::from(raw_folder);
        let low = raw_folder.replace('\\', "/").to_lowercase();
        if !folder.is_dir() || (!low.contains("particle") && !low.contains("vfx")) {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(&folder) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|s| s.to_str())
                        .map(|s| matches!(s.to_lowercase().as_str(), "png" | "webp" | "jpg" | "jpeg" | "tga"))
                        .unwrap_or(false)
                {
                    if !out.iter().any(|a| a.sprite_png.as_ref() == Some(&p)) {
                        out.push(LocalParticleAsset::from_custom_sprite(p));
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}


#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct ParticleVertex {
    pub(super) pos: [f32; 3],
    pub(super) color: [f32; 4],
    pub(super) size: f32,
}


pub(super) fn hash_u32(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x as f32) / (u32::MAX as f32)
}

pub(super) fn simulate_emitter_particles(em: &ParticleEmitter, t_sec: f32, seed_base: u32) -> Vec<ParticleVertex> {
    let count = em.count.clamp(1, 256);
    let life = em.lifetime.max(0.15);
    let k = em.size.clamp(0.02, 20.0);
    let mut out = Vec::with_capacity(count as usize);

    for i in 0..count {
        let s = seed_base.wrapping_mul(1973) ^ (i + 1).wrapping_mul(9277);
        let r0 = hash_u32(s);
        let r1 = hash_u32(s.wrapping_add(11));
        let r2 = hash_u32(s.wrapping_add(29));
        let r3 = hash_u32(s.wrapping_add(53));

        let age = (t_sec + r0 * life) % life;
        let norm_age = age / life;

        let theta = r1 * std::f32::consts::TAU;
        let phi = (r2 * 2.0 - 1.0) * em.spread.clamp(0.05, 1.5);
        let spd = em.speed * k * (0.55 + 0.7 * r3);
        let vx = spd * phi.sin() * theta.cos();
        let vy = spd * phi.cos().abs();
        let vz = spd * phi.sin() * theta.sin();

        let px = em.pos[0] + vx * age;
        let py = em.pos[1] + vy * age + 0.5 * em.gravity * k * age * age;
        let pz = em.pos[2] + vz * age;

        let alpha = (1.0 - norm_age) * (norm_age * 5.0).min(1.0);
        let size = em.scale * k * (0.65 + 0.7 * (1.0 - norm_age));

        out.push(ParticleVertex {
            pos: [px, py, pz],
            color: [em.color[0], em.color[1], em.color[2], alpha.clamp(0.0, 1.0)],
            size,
        });
    }
    out
}

#[cfg(test)]
mod fx_size_tests {
    use super::*;

    #[test]
    fn size_scales_sprites_and_travel_around_emitter() {
        let base = ParticleEmitter::preset("sparks", 1, 10);
        let mut big = base.clone();
        big.size = 2.0;
        let a = simulate_emitter_particles(&base, 0.7, 3);
        let b = simulate_emitter_particles(&big, 0.7, 3);
        for (pa, pb) in a.iter().zip(&b) {
            assert!((pb.size - pa.size * 2.0).abs() < 1e-4);
            for c in 0..3 {
                let da = pa.pos[c] - base.pos[c];
                let db = pb.pos[c] - base.pos[c];
                assert!((db - da * 2.0).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn scene_fx_override_hides_and_scales() {
        let mut em = ParticleEmitter::preset("smoke", 1, 10);
        let n = em.count;
        let ov = SceneFxOverride { hidden: false, removed: false, size: 3.0, density: 0.5 };
        ov.apply(&mut em);
        assert!(em.enabled);
        assert!((em.size - 3.0).abs() < 1e-6);
        assert_eq!(em.count, ((n as f32) * 0.5).round() as u32);
        SceneFxOverride { removed: true, ..Default::default() }.apply(&mut em);
        assert!(!em.enabled);
    }
}
