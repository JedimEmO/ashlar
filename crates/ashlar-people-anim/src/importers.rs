//! Generic, format-agnostic animation IR (`GenericMotionClip`) with pure-Rust importers
//! for **BVH** and **glTF 2.0 / GLB** alongside SMPL/ARDY `.npz` [`Motion`] takes.

use ashlar_people::{BoneRole, infer_bone_role};
use glam::{Quat, Vec3};

use crate::clip::{Clip, FRAMES_PER_SECOND};
use crate::motion::{Joint, Motion};
use crate::pose::Pose;
use crate::rig::Rig;
use crate::stand::curl_fingers;

/// Why an external animation file could not be imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// Invalid or truncated BVH text.
    #[error("invalid BVH file: {0}")]
    Bvh(String),
    /// Invalid or unsupported glTF/GLB binary or JSON.
    #[error("invalid glTF animation: {0}")]
    Gltf(String),
    /// Animation contains no frames or no matching bones.
    #[error("animation holds no usable frames")]
    Empty,
}

/// Format-agnostic animation clip with named bones, hierarchy, rest offsets, and uniform
/// sampled frames.
///
/// Serves as the common IR between `.npz` motion-model takes, `.bvh` mocap files, and
/// `.glb` / `.gltf` authored animations.
#[derive(Clone, Debug)]
pub struct GenericMotionClip {
    /// Clip name.
    pub name: String,
    /// Sample rate in frames per second.
    pub fps: f32,
    /// Number of sampled frames.
    pub frame_count: usize,
    /// Bone names in topological order (parent before child).
    pub bone_names: Vec<String>,
    /// Parent index per bone, or `None` for roots.
    pub bone_parents: Vec<Option<usize>>,
    /// Rest offset of each bone from its parent in source meters.
    pub rest_offsets: Vec<Vec3>,
    /// Rest local rotation of each bone.
    pub rest_rotations: Vec<Quat>,
    /// Flat row-major local delta rotations (`frame * bone_count + bone`),
    /// expressed as bind-relative character deltas (`world_delta_parent^-1 * world_delta_bone`).
    pub local_rotations: Vec<Quat>,
    /// Root bone translations per frame in meters.
    pub root_translations: Vec<Vec3>,
    /// Optional `[left_heel, left_toe, right_heel, right_toe]` foot contact flags per frame.
    pub foot_contacts: Option<Vec<[bool; 4]>>,
}

impl GenericMotionClip {
    /// Converts a 27-joint `.npz` [`Motion`] take into the generic animation IR.
    #[must_use]
    pub fn from_motion(name: impl Into<String>, motion: &Motion) -> Self {
        let bone_names: Vec<String> = Joint::ALL.iter().map(|j| j.name().to_owned()).collect();
        let bone_parents: Vec<Option<usize>> = Joint::ALL
            .iter()
            .map(|j| j.parent().map(|p| p as usize))
            .collect();
        let rest_offsets: Vec<Vec3> = Joint::ALL.iter().map(|&j| motion.rest_offset(j)).collect();
        let rest_rotations = vec![Quat::IDENTITY; Joint::ALL.len()];
        let frame_count = motion.frames.len();
        let mut local_rotations = Vec::with_capacity(frame_count * Joint::ALL.len());
        let mut root_translations = Vec::with_capacity(frame_count);
        for frame in &motion.frames {
            root_translations.push(frame.positions[Joint::Hips as usize]);
            for joint in Joint::ALL {
                let world = frame.rotations[joint as usize];
                let local = match joint.parent() {
                    Some(p) => (frame.rotations[p as usize].inverse() * world).normalize(),
                    None => world,
                };
                local_rotations.push(local);
            }
        }
        Self {
            name: name.into(),
            fps: motion.fps,
            frame_count,
            bone_names,
            bone_parents,
            rest_offsets,
            rest_rotations,
            local_rotations,
            root_translations,
            foot_contacts: motion.foot_contacts.clone(),
        }
    }

    /// Number of bones in this source clip.
    #[must_use]
    pub fn bone_count(&self) -> usize {
        self.bone_names.len()
    }

    /// World-space bind-relative rotation of `bone` at `frame`.
    #[must_use]
    pub fn world_rotation(&self, frame: usize, bone: usize) -> Quat {
        let n = self.bone_count();
        let local = self.local_rotations[frame * n + bone];
        match self.bone_parents[bone] {
            Some(parent) => (self.world_rotation(frame, parent) * local).normalize(),
            None => local,
        }
    }
}

/// Retargets any [`GenericMotionClip`] (from BVH, glTF, or NPZ) onto `rig` via semantic
/// [`BoneRole`] matching (with exact bone-name fallback), resampling to [`FRAMES_PER_SECOND`]
/// and applying finger curl + twist-bone distribution.
#[must_use]
pub fn retarget_generic(source: &GenericMotionClip, rig: &Rig, looped: bool) -> Option<Clip> {
    if source.frame_count == 0 || source.bone_count() == 0 || source.fps <= 0.0 {
        return None;
    }

    let source_roles: Vec<Option<BoneRole>> = source
        .bone_names
        .iter()
        .map(|n| infer_bone_role(n))
        .collect();

    // Map each target rig bone to its matching source bone index.
    let mut map: Vec<(usize, usize)> = Vec::new();
    for target_bone in 0..rig.len() {
        let role = rig.role(target_bone);
        let found = role
            .filter(|r| **r != BoneRole::Twist)
            .and_then(|r| source_roles.iter().position(|sr| sr.as_ref() == Some(r)))
            .or_else(|| {
                let target_name = rig.name(target_bone);
                source
                    .bone_names
                    .iter()
                    .position(|n| n.eq_ignore_ascii_case(target_name))
            });
        if let Some(src_bone) = found {
            map.push((target_bone, src_bone));
        }
    }
    if map.is_empty() {
        return None;
    }

    let first_root = source
        .root_translations
        .first()
        .copied()
        .unwrap_or(Vec3::ZERO);
    let last_root = source
        .root_translations
        .last()
        .copied()
        .unwrap_or(first_root);
    let duration = source.frame_count.saturating_sub(1) as f32 / source.fps;
    let seconds = duration.max(1.0 / source.fps);

    // Estimate leg-length scale from source pelvis height vs target rig hip height.
    let src_hip_y = first_root.y.abs();
    let scale = if src_hip_y > 0.25 {
        (rig.hip_height() / src_hip_y).clamp(0.4, 2.5)
    } else {
        1.0
    };

    let travel = if looped {
        let moved = last_root - first_root;
        Vec3::new(moved.x, 0.0, moved.z) / seconds
    } else {
        Vec3::ZERO
    };

    let src_poses: Vec<Pose> = (0..source.frame_count)
        .map(|frame| {
            let mut pose = Pose::bind(rig);
            let root = source
                .root_translations
                .get(frame)
                .copied()
                .unwrap_or(first_root);
            let carried = first_root + travel * (frame as f32 / source.fps);
            pose.pelvis_offset = (root - carried) * scale;
            // Apply mapped world deltas in topological order (target rig is parent-before-child).
            for &(target_bone, src_bone) in &map {
                let world_delta = source.world_rotation(frame, src_bone);
                pose.set_world(rig, target_bone, world_delta);
            }
            curl_fingers(rig, &mut pose);
            rig.apply_twist_bones(&mut pose);
            pose
        })
        .collect();

    let steps = (seconds * FRAMES_PER_SECOND).round().max(1.0) as usize;
    let count = if looped { steps } else { steps + 1 };
    let mut frames = Vec::with_capacity(count);
    for idx in 0..count {
        let t = idx as f32 / FRAMES_PER_SECOND;
        let at = (t * source.fps).clamp(0.0, (src_poses.len() - 1) as f32);
        let lo = at.floor() as usize;
        let hi = (lo + 1).min(src_poses.len() - 1);
        let mut p = src_poses[lo].blend(&src_poses[hi], at.fract());
        rig.apply_twist_bones(&mut p);
        frames.push(p);
    }

    Clip::new(source.name.clone(), frames, travel.length() * scale, looped)
}

/// Imports a standard Biovision Hierarchy (`.bvh`) motion-capture file into a
/// [`GenericMotionClip`].
///
/// Supports arbitrary joint hierarchies, arbitrary Euler channel orders (`XYZ`, `ZXY`,
/// `YXZ`, `ZYX`, `XZY`, `YZX`), root translation channels, and auto-converts centimetre
/// rigs (e.g. CMU / Mixamo BVH) to metres when root height exceeds 10 units.
///
/// # Errors
/// Returns [`ImportError::Bvh`] if the hierarchy or motion section is malformed.
#[allow(clippy::too_many_lines)]
pub fn from_bvh(name: impl Into<String>, text: &str) -> Result<GenericMotionClip, ImportError> {
    #[derive(Clone, Copy)]
    enum Channel {
        PosX,
        PosY,
        PosZ,
        RotX,
        RotY,
        RotZ,
    }

    let mut bone_names = Vec::new();
    let mut bone_parents = Vec::new();
    let mut rest_offsets = Vec::new();
    let mut bone_channels: Vec<Vec<Channel>> = Vec::new();

    let mut stack: Vec<Option<usize>> = Vec::new();
    let mut in_end_site = false;
    let mut lines = text.lines().peekable();
    let mut saw_motion = false;

    for raw_line in lines.by_ref() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("MOTION") {
            saw_motion = true;
            break;
        }
        if let Some(rest) = line
            .strip_prefix("ROOT ")
            .or_else(|| line.strip_prefix("JOINT "))
        {
            let jname = rest.trim().to_owned();
            let parent = stack.last().copied().flatten();
            let idx = bone_names.len();
            bone_names.push(jname);
            bone_parents.push(parent);
            rest_offsets.push(Vec3::ZERO);
            bone_channels.push(Vec::new());
            stack.push(Some(idx));
            in_end_site = false;
        } else if line.starts_with("End Site") {
            stack.push(None);
            in_end_site = true;
        } else if line == "{" {
            // Block opener; stack push happens on ROOT/JOINT/End Site.
        } else if line == "}" {
            stack.pop();
            in_end_site = stack.last().is_some_and(Option::is_none);
        } else if let Some(rest) = line.strip_prefix("OFFSET") {
            if !in_end_site && let Some(Some(cur)) = stack.last().copied() {
                let nums: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|t| t.parse::<f32>().ok())
                    .collect();
                if nums.len() >= 3 {
                    rest_offsets[cur] = Vec3::new(nums[0], nums[1], nums[2]);
                }
            }
        } else if let Some(rest) = line.strip_prefix("CHANNELS")
            && let Some(Some(cur)) = stack.last().copied()
        {
            let mut parts = rest.split_whitespace();
            let count: usize = parts
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| ImportError::Bvh("invalid CHANNELS count".into()))?;
            let mut chans = Vec::with_capacity(count);
            for token in parts.take(count) {
                let ch = match token {
                    "Xposition" => Channel::PosX,
                    "Yposition" => Channel::PosY,
                    "Zposition" => Channel::PosZ,
                    "Xrotation" => Channel::RotX,
                    "Yrotation" => Channel::RotY,
                    "Zrotation" => Channel::RotZ,
                    other => {
                        return Err(ImportError::Bvh(format!("unknown channel `{other}`")));
                    }
                };
                chans.push(ch);
            }
            bone_channels[cur] = chans;
        }
    }

    if !saw_motion || bone_names.is_empty() {
        return Err(ImportError::Bvh(
            "missing HIERARCHY or MOTION section".into(),
        ));
    }

    let mut frame_count: Option<usize> = None;
    let mut frame_time: Option<f32> = None;
    let mut rows: Vec<Vec<f32>> = Vec::new();

    for raw_line in lines {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Frames:") {
            frame_count = rest.trim().parse().ok();
        } else if let Some(rest) = line.strip_prefix("Frame Time:") {
            frame_time = rest.trim().parse().ok();
        } else {
            let vals: Vec<f32> = line
                .split_whitespace()
                .filter_map(|t| t.parse::<f32>().ok())
                .collect();
            if !vals.is_empty() {
                rows.push(vals);
            }
        }
    }

    let expected_frames = frame_count.unwrap_or(rows.len());
    let actual_frames = rows.len().min(expected_frames);
    if actual_frames == 0 {
        return Err(ImportError::Empty);
    }
    let dt = frame_time.unwrap_or(1.0 / 30.0);
    if !dt.is_finite() || dt <= 0.0 {
        return Err(ImportError::Bvh("invalid Frame Time".into()));
    }
    let fps = 1.0 / dt;
    let total_channels: usize = bone_channels.iter().map(Vec::len).sum();
    let bone_count = bone_names.len();

    // Auto-detect centimetre BVH files (root offset/position height > 10 units).
    let max_offset = rest_offsets
        .iter()
        .map(|v| v.length())
        .fold(0.0_f32, f32::max);
    let unit_scale = if max_offset > 10.0 { 0.01 } else { 1.0 };
    for off in &mut rest_offsets {
        *off *= unit_scale;
    }

    let mut local_rotations = Vec::with_capacity(actual_frames * bone_count);
    let mut root_translations = Vec::with_capacity(actual_frames);

    for row in rows.iter().take(actual_frames) {
        if row.len() < total_channels {
            return Err(ImportError::Bvh(format!(
                "frame row has {} values, expected {total_channels}",
                row.len()
            )));
        }
        let mut cursor = 0usize;
        let mut root_pos = rest_offsets[0];
        for (bone_idx, chans) in bone_channels.iter().enumerate() {
            let mut q = Quat::IDENTITY;
            let mut pos = Vec3::ZERO;
            let mut has_pos = false;
            for &ch in chans {
                let v = row[cursor];
                cursor += 1;
                match ch {
                    Channel::PosX => {
                        pos.x = v * unit_scale;
                        has_pos = true;
                    }
                    Channel::PosY => {
                        pos.y = v * unit_scale;
                        has_pos = true;
                    }
                    Channel::PosZ => {
                        pos.z = v * unit_scale;
                        has_pos = true;
                    }
                    Channel::RotX => q *= Quat::from_rotation_x(v.to_radians()),
                    Channel::RotY => q *= Quat::from_rotation_y(v.to_radians()),
                    Channel::RotZ => q *= Quat::from_rotation_z(v.to_radians()),
                }
            }
            if bone_idx == 0 && has_pos {
                root_pos = pos;
            }
            local_rotations.push(q.normalize());
        }
        root_translations.push(root_pos);
    }

    Ok(GenericMotionClip {
        name: name.into(),
        fps,
        frame_count: actual_frames,
        bone_names,
        bone_parents,
        rest_offsets,
        rest_rotations: vec![Quat::IDENTITY; bone_count],
        local_rotations,
        root_translations,
        foot_contacts: None,
    })
}

struct GltfRotTrack {
    bone: usize,
    times: Vec<f32>,
    values: Vec<Quat>,
    step: bool,
}

struct GltfTransTrack {
    times: Vec<f32>,
    values: Vec<Vec3>,
    step: bool,
}

fn visit_gltf_joint(
    n: usize,
    node_parent: &[Option<usize>],
    joint_set: &[bool],
    visited: &mut [bool],
    ordered: &mut Vec<usize>,
) {
    if visited[n] || !joint_set[n] {
        return;
    }
    visited[n] = true;
    if let Some(p) = node_parent[n] {
        visit_gltf_joint(p, node_parent, joint_set, visited, ordered);
    }
    ordered.push(n);
}

/// Imports every animation clip inside a binary `.glb` (glTF 2.0) buffer into
/// [`GenericMotionClip`]s.
///
/// Extracts node hierarchy, skin/joint bind poses, rotation & root translation channels,
/// and resamples to uniform `sample_fps` (e.g. `30.0`).
///
/// # Errors
/// Returns [`ImportError::Gltf`] if the GLB framing, JSON, or buffer accessors are invalid.
#[allow(clippy::too_many_lines)]
pub fn from_gltf(bytes: &[u8], sample_fps: f32) -> Result<Vec<GenericMotionClip>, ImportError> {
    if !sample_fps.is_finite() || sample_fps <= 0.0 {
        return Err(ImportError::Gltf("sample_fps must be positive".into()));
    }
    let (json_bytes, bin_bytes) = parse_glb_chunks(bytes)?;
    let doc: serde_json::Value = serde_json::from_slice(json_bytes)
        .map_err(|e| ImportError::Gltf(format!("JSON parse: {e}")))?;

    let nodes = doc
        .get("nodes")
        .and_then(|v| v.as_array())
        .ok_or_else(|| ImportError::Gltf("missing nodes array".into()))?;
    let accessors = doc
        .get("accessors")
        .and_then(|v| v.as_array())
        .ok_or_else(|| ImportError::Gltf("missing accessors array".into()))?;
    let buffer_views = doc
        .get("bufferViews")
        .and_then(|v| v.as_array())
        .ok_or_else(|| ImportError::Gltf("missing bufferViews array".into()))?;
    let animations = doc
        .get("animations")
        .and_then(|v| v.as_array())
        .ok_or_else(|| ImportError::Gltf("no animations in glTF".into()))?;

    // Build parent table for all glTF nodes.
    let mut node_parent = vec![None; nodes.len()];
    for (p_idx, node) in nodes.iter().enumerate() {
        if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
            for ch in children {
                if let Some(c_idx) = ch.as_u64().and_then(|u| usize::try_from(u).ok())
                    && c_idx < node_parent.len()
                {
                    node_parent[c_idx] = Some(p_idx);
                }
            }
        }
    }

    // Collect skin joints if present, otherwise all nodes referenced by animations.
    let mut joint_nodes: Vec<usize> = doc
        .get("skins")
        .and_then(|v| v.as_array())
        .and_then(|s| s.first())
        .and_then(|s| s.get("joints"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_u64().and_then(|u| usize::try_from(u).ok()))
                .filter(|&i| i < nodes.len())
                .collect()
        })
        .unwrap_or_default();
    if joint_nodes.is_empty() {
        joint_nodes = (0..nodes.len()).collect();
    }

    // Topologically order joint_nodes (parent before child).
    let mut ordered_nodes = Vec::with_capacity(joint_nodes.len());
    let mut visited = vec![false; nodes.len()];
    let joint_set: Vec<bool> = {
        let mut s = vec![false; nodes.len()];
        for &j in &joint_nodes {
            s[j] = true;
        }
        s
    };
    for &j in &joint_nodes {
        visit_gltf_joint(
            j,
            &node_parent,
            &joint_set,
            &mut visited,
            &mut ordered_nodes,
        );
    }

    let mut node_to_bone = vec![None; nodes.len()];
    for (bone_idx, &n_idx) in ordered_nodes.iter().enumerate() {
        node_to_bone[n_idx] = Some(bone_idx);
    }

    let bone_count = ordered_nodes.len();
    let mut bone_names = Vec::with_capacity(bone_count);
    let mut bone_parents = Vec::with_capacity(bone_count);
    let mut rest_offsets = Vec::with_capacity(bone_count);
    let mut rest_rotations = Vec::with_capacity(bone_count);
    for &n_idx in &ordered_nodes {
        let node = &nodes[n_idx];
        let bname = node
            .get("name")
            .and_then(|v| v.as_str())
            .map_or_else(|| format!("node_{n_idx}"), str::to_owned);
        bone_names.push(bname);
        bone_parents.push(node_parent[n_idx].and_then(|p| node_to_bone[p]));
        let t = node
            .get("translation")
            .and_then(|v| v.as_array())
            .filter(|a| a.len() >= 3)
            .map_or(Vec3::ZERO, |a| {
                Vec3::new(
                    a[0].as_f64().unwrap_or(0.0) as f32,
                    a[1].as_f64().unwrap_or(0.0) as f32,
                    a[2].as_f64().unwrap_or(0.0) as f32,
                )
            });
        let r = node
            .get("rotation")
            .and_then(|v| v.as_array())
            .filter(|a| a.len() >= 4)
            .map_or(Quat::IDENTITY, |a| {
                Quat::from_xyzw(
                    a[0].as_f64().unwrap_or(0.0) as f32,
                    a[1].as_f64().unwrap_or(0.0) as f32,
                    a[2].as_f64().unwrap_or(0.0) as f32,
                    a[3].as_f64().unwrap_or(1.0) as f32,
                )
                .normalize()
            });
        rest_offsets.push(t);
        rest_rotations.push(r);
    }

    // Compute world bind rotations so we can convert glTF local rotations into bind-relative
    // character deltas matching `GenericMotionClip::local_rotations`.
    let mut bind_world_rots = vec![Quat::IDENTITY; bone_count];
    for i in 0..bone_count {
        let p = bone_parents[i].map_or(Quat::IDENTITY, |p| bind_world_rots[p]);
        bind_world_rots[i] = (p * rest_rotations[i]).normalize();
    }

    let mut clips = Vec::new();
    for (anim_i, anim) in animations.iter().enumerate() {
        let anim_name = anim
            .get("name")
            .and_then(|v| v.as_str())
            .map_or_else(|| format!("clip_{anim_i}"), str::to_owned);
        let Some(channels) = anim.get("channels").and_then(|v| v.as_array()) else {
            continue;
        };
        let Some(samplers) = anim.get("samplers").and_then(|v| v.as_array()) else {
            continue;
        };

        let mut rot_tracks: Vec<GltfRotTrack> = Vec::new();
        let mut root_track: Option<GltfTransTrack> = None;
        let mut max_time = 0.0_f32;

        for ch in channels {
            let Some(target) = ch.get("target") else {
                continue;
            };
            let Some(node_idx) = target
                .get("node")
                .and_then(serde_json::Value::as_u64)
                .and_then(|u| usize::try_from(u).ok())
            else {
                continue;
            };
            let Some(bone) = node_to_bone.get(node_idx).copied().flatten() else {
                continue;
            };
            let Some(path) = target.get("path").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(sampler_idx) = ch
                .get("sampler")
                .and_then(serde_json::Value::as_u64)
                .and_then(|u| usize::try_from(u).ok())
            else {
                continue;
            };
            let Some(sampler) = samplers.get(sampler_idx) else {
                continue;
            };
            let step = sampler
                .get("interpolation")
                .and_then(|v| v.as_str())
                .is_some_and(|s| s == "STEP");
            let input_acc = sampler
                .get("input")
                .and_then(serde_json::Value::as_u64)
                .and_then(|u| usize::try_from(u).ok())
                .ok_or_else(|| ImportError::Gltf("missing sampler input".into()))?;
            let output_acc = sampler
                .get("output")
                .and_then(serde_json::Value::as_u64)
                .and_then(|u| usize::try_from(u).ok())
                .ok_or_else(|| ImportError::Gltf("missing sampler output".into()))?;

            let times = read_f32_accessor(accessors, buffer_views, bin_bytes, input_acc, 1)?;
            if let Some(&last_t) = times.last() {
                max_time = max_time.max(last_t);
            }
            match path {
                "rotation" => {
                    let raw = read_f32_accessor(accessors, buffer_views, bin_bytes, output_acc, 4)?;
                    let values: Vec<Quat> = raw
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|q| Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize())
                        .collect();
                    if values.len() == times.len() && !times.is_empty() {
                        rot_tracks.push(GltfRotTrack {
                            bone,
                            times,
                            values,
                            step,
                        });
                    }
                }
                "translation" if bone == 0 || bone_parents[bone].is_none() => {
                    let raw = read_f32_accessor(accessors, buffer_views, bin_bytes, output_acc, 3)?;
                    let values: Vec<Vec3> = raw
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|p| Vec3::new(p[0], p[1], p[2]))
                        .collect();
                    if values.len() == times.len() && !times.is_empty() {
                        root_track = Some(GltfTransTrack {
                            times,
                            values,
                            step,
                        });
                    }
                }
                _ => {}
            }
        }

        if rot_tracks.is_empty() && root_track.is_none() {
            continue;
        }
        let frame_count = ((max_time * sample_fps).round() as usize).max(1) + 1;
        let mut local_rotations = Vec::with_capacity(frame_count * bone_count);
        let mut root_translations = Vec::with_capacity(frame_count);
        let mut frame_locals = vec![Quat::IDENTITY; bone_count];

        for f in 0..frame_count {
            let t = (f as f32 / sample_fps).min(max_time);
            frame_locals.copy_from_slice(&rest_rotations);
            for track in &rot_tracks {
                frame_locals[track.bone] =
                    sample_quat_track(&track.times, &track.values, t, track.step);
            }
            // Convert full local rotations into bind-relative character deltas.
            let mut posed_world = vec![Quat::IDENTITY; bone_count];
            for i in 0..bone_count {
                let p = bone_parents[i].map_or(Quat::IDENTITY, |p| posed_world[p]);
                posed_world[i] = (p * frame_locals[i]).normalize();
            }
            for i in 0..bone_count {
                let world_delta = (posed_world[i] * bind_world_rots[i].inverse()).normalize();
                let parent_delta = bone_parents[i].map_or(Quat::IDENTITY, |p| {
                    (posed_world[p] * bind_world_rots[p].inverse()).normalize()
                });
                local_rotations.push((parent_delta.inverse() * world_delta).normalize());
            }
            let root_pos = root_track
                .as_ref()
                .map_or(rest_offsets.first().copied().unwrap_or(Vec3::ZERO), |rt| {
                    sample_vec3_track(&rt.times, &rt.values, t, rt.step)
                });
            root_translations.push(root_pos);
        }

        clips.push(GenericMotionClip {
            name: anim_name,
            fps: sample_fps,
            frame_count,
            bone_names: bone_names.clone(),
            bone_parents: bone_parents.clone(),
            rest_offsets: rest_offsets.clone(),
            rest_rotations: rest_rotations.clone(),
            local_rotations,
            root_translations,
            foot_contacts: None,
        });
    }

    if clips.is_empty() {
        return Err(ImportError::Empty);
    }
    Ok(clips)
}

fn parse_glb_chunks(bytes: &[u8]) -> Result<(&[u8], &[u8]), ImportError> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err(ImportError::Gltf("missing glTF magic header".into()));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(ImportError::Gltf(format!(
            "unsupported glTF version {version}"
        )));
    }
    let mut cursor = 12usize;
    let mut json_chunk: Option<&[u8]> = None;
    let mut bin_chunk: Option<&[u8]> = None;
    while cursor + 8 <= bytes.len() {
        let len = u32::from_le_bytes([
            bytes[cursor],
            bytes[cursor + 1],
            bytes[cursor + 2],
            bytes[cursor + 3],
        ]) as usize;
        let kind = u32::from_le_bytes([
            bytes[cursor + 4],
            bytes[cursor + 5],
            bytes[cursor + 6],
            bytes[cursor + 7],
        ]);
        cursor += 8;
        let end = cursor
            .checked_add(len)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| ImportError::Gltf("truncated GLB chunk".into()))?;
        match kind {
            0x4E4F_534A => json_chunk = Some(&bytes[cursor..end]),
            0x004E_4942 => bin_chunk = Some(&bytes[cursor..end]),
            _ => {}
        }
        cursor = end;
    }
    let json = json_chunk.ok_or_else(|| ImportError::Gltf("missing JSON chunk".into()))?;
    Ok((json, bin_chunk.unwrap_or(&[])))
}

fn read_f32_accessor(
    accessors: &[serde_json::Value],
    buffer_views: &[serde_json::Value],
    bin: &[u8],
    idx: usize,
    components: usize,
) -> Result<Vec<f32>, ImportError> {
    let acc = accessors
        .get(idx)
        .ok_or_else(|| ImportError::Gltf(format!("accessor {idx} out of range")))?;
    let comp_type = acc
        .get("componentType")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    if comp_type != 5126 {
        return Err(ImportError::Gltf(format!(
            "accessor {idx} uses non-f32 componentType {comp_type}"
        )));
    }
    let count = acc
        .get("count")
        .and_then(serde_json::Value::as_u64)
        .and_then(|u| usize::try_from(u).ok())
        .ok_or_else(|| ImportError::Gltf("missing accessor count".into()))?;
    let bv_idx = acc
        .get("bufferView")
        .and_then(serde_json::Value::as_u64)
        .and_then(|u| usize::try_from(u).ok())
        .ok_or_else(|| ImportError::Gltf("accessor missing bufferView".into()))?;
    let acc_off = acc
        .get("byteOffset")
        .and_then(serde_json::Value::as_u64)
        .and_then(|u| usize::try_from(u).ok())
        .unwrap_or(0);
    let bv = buffer_views
        .get(bv_idx)
        .ok_or_else(|| ImportError::Gltf(format!("bufferView {bv_idx} out of range")))?;
    let bv_off = bv
        .get("byteOffset")
        .and_then(serde_json::Value::as_u64)
        .and_then(|u| usize::try_from(u).ok())
        .unwrap_or(0);
    let stride = bv
        .get("byteStride")
        .and_then(serde_json::Value::as_u64)
        .and_then(|u| usize::try_from(u).ok())
        .unwrap_or(components * 4);
    let start = bv_off
        .checked_add(acc_off)
        .ok_or_else(|| ImportError::Gltf("accessor offset overflow".into()))?;
    let mut out = Vec::with_capacity(count * components);
    for i in 0..count {
        let base = start
            .checked_add(i * stride)
            .ok_or_else(|| ImportError::Gltf("stride overflow".into()))?;
        for c in 0..components {
            let off = base + c * 4;
            let bytes = bin
                .get(off..off + 4)
                .ok_or_else(|| ImportError::Gltf("accessor reads past BIN buffer".into()))?;
            out.push(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        }
    }
    Ok(out)
}

fn sample_quat_track(times: &[f32], values: &[Quat], t: f32, step: bool) -> Quat {
    if times.len() <= 1 || t <= times[0] {
        return values[0];
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return values[last];
    }
    let hi = times.partition_point(|&kt| kt < t).clamp(1, last);
    let lo = hi - 1;
    if step {
        return values[lo];
    }
    let span = (times[hi] - times[lo]).max(1e-6);
    values[lo].slerp(values[hi], ((t - times[lo]) / span).clamp(0.0, 1.0))
}

fn sample_vec3_track(times: &[f32], values: &[Vec3], t: f32, step: bool) -> Vec3 {
    if times.len() <= 1 || t <= times[0] {
        return values[0];
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return values[last];
    }
    let hi = times.partition_point(|&kt| kt < t).clamp(1, last);
    let lo = hi - 1;
    if step {
        return values[lo];
    }
    let span = (times[hi] - times[lo]).max(1e-6);
    values[lo].lerp(values[hi], ((t - times[lo]) / span).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    use super::*;

    fn rig() -> Rig {
        let pack = build_synthetic_pack();
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character");
        Rig::new(&person.skeleton).expect("rig")
    }

    #[test]
    fn bvh_importer_parses_hierarchy_and_retargets_to_rig() {
        let bvh = r"HIERARCHY
ROOT Hips
{
    OFFSET 0.0 95.0 0.0
    CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
    JOINT Spine
    {
        OFFSET 0.0 15.0 0.0
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT Head
        {
            OFFSET 0.0 45.0 0.0
            CHANNELS 3 Zrotation Xrotation Yrotation
            End Site
            {
                OFFSET 0.0 15.0 0.0
            }
        }
    }
}
MOTION
Frames: 3
Frame Time: 0.05
0.0 95.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0
0.0 95.0 5.0 0.0 0.0 10.0 0.0 5.0 0.0 0.0 0.0 15.0
0.0 95.0 10.0 0.0 0.0 20.0 0.0 10.0 0.0 0.0 0.0 30.0
";
        let generic = from_bvh("nod", bvh).expect("parses BVH");
        assert_eq!(generic.frame_count, 3);
        assert_eq!(generic.bone_count(), 3);
        assert!((generic.fps - 20.0).abs() < 1e-4);
        assert!(
            (generic.root_translations[0].y - 0.95).abs() < 1e-4,
            "cm auto-scaled to m"
        );

        let rig = rig();
        let clip = retarget_generic(&generic, &rig, false).expect("retargets");
        assert!(clip.frames().len() >= 4);
        let head = rig.head.expect("head");
        let last_head = clip.frames().last().expect("last").world(&rig, head);
        assert!(
            last_head.angle_between(Quat::IDENTITY) > 0.3,
            "head rotation transferred from BVH"
        );
    }

    #[test]
    fn gltf_importer_reads_glb_animation_and_retargets_to_rig() {
        // Build a minimal valid GLB with 2 nodes (pelvis -> head) and a 2-keyframe rotation track.
        let times = [0.0_f32, 0.5];
        let rots = [
            Quat::IDENTITY.to_array(),
            Quat::from_rotation_y(0.6).to_array(),
        ];
        let mut bin = Vec::new();
        for t in times {
            bin.extend_from_slice(&t.to_le_bytes());
        }
        let rot_off = bin.len();
        for q in rots {
            for c in q {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "nodes": [
                { "name": "pelvis", "translation": [0.0, 0.95, 0.0], "children": [1] },
                { "name": "head", "translation": [0.0, 0.60, 0.0] }
            ],
            "skins": [{ "joints": [0, 1] }],
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 8 },
                { "buffer": 0, "byteOffset": rot_off, "byteLength": 32 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" }
            ],
            "animations": [{
                "name": "look_left",
                "samplers": [{ "input": 0, "output": 1, "interpolation": "LINEAR" }],
                "channels": [{ "sampler": 0, "target": { "node": 1, "path": "rotation" } }]
            }]
        });
        let mut json_bytes = serde_json::to_vec(&json).expect("json");
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);

        let clips = from_gltf(&glb, 30.0).expect("imports glb");
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].name, "look_left");
        let rig = rig();
        let clip = retarget_generic(&clips[0], &rig, false).expect("retargets");
        let head = rig.head.expect("head");
        let end_angle = clip
            .frames()
            .last()
            .expect("last")
            .world(&rig, head)
            .angle_between(Quat::IDENTITY);
        assert!(
            (end_angle - 0.6).abs() < 0.05,
            "expected ~0.6 rad head turn from GLB, got {end_angle}"
        );
    }
}
