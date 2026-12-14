//! Minimal BVH (Biovision Hierarchy) motion-capture reader.
//!
//! The rest pose of a BVH file is every joint at zero rotation, so a joint's
//! world rotation at frame `f` is also its rotation away from rest.

use glam::{Quat, Vec3};

#[derive(Debug)]
pub struct BvhJoint {
    pub name: String,
    pub parent: Option<usize>,
    pub offset: Vec3,
    /// Channel names in file order (`Xposition`, `Zrotation`, …).
    channels: Vec<String>,
}

#[derive(Debug)]
pub struct Bvh {
    pub joints: Vec<BvhJoint>,
    pub frame_time: f32,
    frames: Vec<Vec<f32>>,
}

/// World rotation and position of every joint at one frame.
pub struct BvhPose {
    pub rot: Vec<Quat>,
    pub pos: Vec<Vec3>,
}

impl Bvh {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut tok = text.split_whitespace();
        let mut joints: Vec<BvhJoint> = Vec::new();
        // `None` marks an "End Site" block, which holds only an offset.
        let mut stack: Vec<Option<usize>> = Vec::new();
        let mut pending: Option<Option<usize>> = None;
        let parent_of = |stack: &[Option<usize>]| stack.iter().rev().find_map(|j| *j);

        if tok.next() != Some("HIERARCHY") {
            return Err("Not a BVH file (missing HIERARCHY)".into());
        }
        loop {
            match tok.next().ok_or("BVH ended inside the hierarchy")? {
                "ROOT" | "JOINT" => {
                    let name = tok.next().ok_or("BVH joint without a name")?.to_string();
                    joints.push(BvhJoint {
                        name,
                        parent: parent_of(&stack),
                        offset: Vec3::ZERO,
                        channels: Vec::new(),
                    });
                    pending = Some(Some(joints.len() - 1));
                }
                "End" => {
                    tok.next(); // "Site"
                    pending = Some(None);
                }
                "{" => stack.push(pending.take().ok_or("Unexpected '{' in BVH")?),
                "}" => {
                    stack.pop().ok_or("Unbalanced '}' in BVH")?;
                }
                "OFFSET" => {
                    let v = [number(&mut tok)?, number(&mut tok)?, number(&mut tok)?];
                    if let Some(Some(i)) = stack.last() {
                        joints[*i].offset = Vec3::from(v);
                    }
                }
                "CHANNELS" => {
                    let n = number(&mut tok)? as usize;
                    let names: Vec<String> = (0..n).filter_map(|_| tok.next().map(String::from)).collect();
                    if let Some(Some(i)) = stack.last() {
                        joints[*i].channels = names;
                    }
                }
                "MOTION" => break,
                other => return Err(format!("Unexpected token '{other}' in BVH")),
            }
        }

        if tok.next() != Some("Frames:") {
            return Err("BVH is missing 'Frames:'".into());
        }
        let count = number(&mut tok)? as usize;
        if tok.next() != Some("Frame") || tok.next() != Some("Time:") {
            return Err("BVH is missing 'Frame Time:'".into());
        }
        let frame_time = number(&mut tok)?;
        let width: usize = joints.iter().map(|j| j.channels.len()).sum();
        if joints.is_empty() || width == 0 || !(frame_time > 0.0) {
            return Err("BVH has no joints, channels or frame time".into());
        }
        let mut frames = Vec::new();
        'read: for _ in 0..count {
            let mut row = Vec::with_capacity(width);
            for _ in 0..width {
                match tok.next() {
                    Some(t) => row.push(t.parse::<f32>().map_err(|_| format!("Bad number '{t}' in BVH"))?),
                    None => break 'read,
                }
            }
            frames.push(row);
        }
        if frames.is_empty() {
            return Err("BVH has no motion frames".into());
        }
        Ok(Self { joints, frame_time, frames })
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn duration(&self) -> f32 {
        (self.frames.len().saturating_sub(1)) as f32 * self.frame_time
    }

    /// Forward kinematics for one frame.
    pub fn pose(&self, frame: usize) -> BvhPose {
        let row = &self.frames[frame.min(self.frames.len() - 1)];
        let mut at = 0;
        let mut rot: Vec<Quat> = Vec::with_capacity(self.joints.len());
        let mut pos: Vec<Vec3> = Vec::with_capacity(self.joints.len());
        for joint in &self.joints {
            let mut local = Quat::IDENTITY;
            let mut translation = Vec3::ZERO;
            let mut has_position = false;
            for channel in &joint.channels {
                let v = row[at];
                at += 1;
                match channel.to_ascii_lowercase().as_str() {
                    "xposition" => (translation.x, has_position) = (v, true),
                    "yposition" => (translation.y, has_position) = (v, true),
                    "zposition" => (translation.z, has_position) = (v, true),
                    "xrotation" => local *= Quat::from_rotation_x(v.to_radians()),
                    "yrotation" => local *= Quat::from_rotation_y(v.to_radians()),
                    "zrotation" => local *= Quat::from_rotation_z(v.to_radians()),
                    _ => {}
                }
            }
            let offset = if has_position { translation } else { joint.offset };
            match joint.parent {
                Some(p) => {
                    pos.push(pos[p] + rot[p] * offset);
                    rot.push((rot[p] * local).normalize());
                }
                None => {
                    pos.push(offset);
                    rot.push(local.normalize());
                }
            }
        }
        BvhPose { rot, pos }
    }

    /// Many converted captures (cgspeed's CMU set among them) prepend a
    /// near-rest calibration frame; returns where the motion starts. It shows
    /// up as a jump no body can make between two consecutive samples.
    pub fn first_motion_frame(&self) -> usize {
        if self.frames.len() < 3 {
            return 0;
        }
        let (first, second) = (self.pose(0), self.pose(1));
        let jump = first.rot.iter().zip(&second.rot).map(|(a, b)| a.angle_between(*b)).fold(0.0, f32::max);
        usize::from(jump > 45.0_f32.to_radians())
    }

    /// Joint positions with every rotation at zero, the root at the origin.
    pub fn rest_positions(&self) -> Vec<Vec3> {
        let mut pos: Vec<Vec3> = Vec::with_capacity(self.joints.len());
        for joint in &self.joints {
            match joint.parent {
                Some(p) => pos.push(pos[p] + joint.offset),
                None => pos.push(Vec3::ZERO),
            }
        }
        pos
    }
}

fn number<'a>(tok: &mut impl Iterator<Item = &'a str>) -> Result<f32, String> {
    let t = tok.next().ok_or("BVH ended early")?;
    t.parse().map_err(|_| format!("Bad number '{t}' in BVH"))
}
