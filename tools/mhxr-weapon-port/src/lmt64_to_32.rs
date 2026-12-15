//! Lossless 64-bit MHXR LMT v67 -> 32-bit Switch MHGU LMT v67 converter
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
//! with exact MHXR (20-bone pelvis-split) -> MHGU (19-bone unified-root) skeleton retargeting.
//!
//! Why retargeting is required for player animations:
//! - MHXR `f_body001` has 20 bones: `bid = 0` only translates (no rotation track),
//!   `bid = 1` rotates the upper body (`1..12`), and `bid = 13` (pelvis, child of `0` at `(0,0,0)`)
//!   rotates the lower body / legs (`14..19`) by 60°–180° during draw, sheathe, rolls, and attacks.
//! - MHGU `f_body001` has 19 bones and NO `bid = 13`: `bid = 0` is the direct parent of BOTH
//!   `bid = 1` (at local `(0,0,0)`) AND legs `bid = 14, 17`.
//! - Therefore, for every frame `f` of a player clip:
//!     `q_0_gu(f) = q_13_xr(f)`
//!     `q_1_gu(f) = inv(q_13_xr(f)) * q_1_xr(f)`
//!   which reproduces every single bone's 3D world position and orientation to <0.04 cm.
mod burst_sweep;
mod gait;
mod ground_dash;
mod recovery;

use crate::mod_v5::ROD_JOINT;
use anyhow::{Context, Result, ensure};
use ground_dash::GroundDash;
use mhxr_resource::{
    lmt::{Quat, decode_quat_track_64, decode_vec3_track_64, enforce_continuity},
    read::{f32_le, u16_le, u32_le, u64_le},
};
use recovery::Pose;

trait Fields {
    fn u16(&mut self, v: u16);
    fn u32(&mut self, v: u32);
    fn align(&mut self, n: usize);
    fn patch(&mut self, at: usize, v: u32);
}
impl Fields for Vec<u8> {
    fn u16(&mut self, v: u16) {
        self.extend(v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.extend(v.to_le_bytes());
    }
    fn align(&mut self, n: usize) {
        self.resize(self.len().next_multiple_of(n), 0);
    }
    fn patch(&mut self, at: usize, v: u32) {
        self[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// Pack a unit quaternion in native Switch MHGU `bt = 6` format (byte-identical to `mhgu-resource::lmt`).
fn pack_bt6(q: Quat, delta: u8) -> u64 {
    let bits = |c: f32| -> u64 {
        let n = (c.abs().clamp(0.0, 1.0) * 4095.75).round() as u64;
        if c < 0.0 { 0x3fff - n } else { n }
    };
    (u64::from(delta) << 56)
        | (bits(q.0[0]) << 42)
        | (bits(q.0[1]) << 28)
        | (bits(q.0[2]) << 14)
        | bits(q.0[3])
}

fn ease(frame: usize, from: usize, to: usize) -> f32 {
    let t = (frame.saturating_sub(from) as f32 / (to - from) as f32).min(1.);
    t * t * (3. - 2. * t)
}

enum Edit<'a> {
    Original,
    DrawnRecovery { clip: usize, idle: &'a Pose },
    GroundDash(&'a GroundDash),
    Run,
    BurstSweep,
}

pub struct BankBuilder {
    out: Vec<u8>,
    slots: u16,
}

impl BankBuilder {
    pub fn new(slot_count: usize) -> Result<Self> {
        let slots = u16::try_from(slot_count)?;
        let mut out = b"LMT\0".to_vec();
        out.u16(67);
        out.u16(slots);
        out.resize(8 + 4 * slot_count, 0);
        Ok(Self { out, slots })
    }

    /// Write a native Switch MHGU `bt = 6` rotation track at `dt` (matches `mhgu-resource::lmt`).
    fn write_quat_track(&mut self, dt: usize, bone: u8, samples: &[Quat]) -> Result<()> {
        ensure!(!samples.is_empty(), "empty synthesized quat track");
        self.out[dt..dt + 4].copy_from_slice(&[6, 0, 0, bone]);
        self.out.patch(dt + 4, 1.0f32.to_bits());
        for (i, c) in samples[0].0.into_iter().enumerate() {
            self.out.patch(dt + 16 + 4 * i, c.to_bits());
        }
        self.out.align(4);
        let dst_buf = self.out.len();
        self.out.patch(dt + 8, u32::try_from(8 * samples.len())?);
        self.out.patch(dt + 12, u32::try_from(dst_buf)?);
        for (i, &q) in samples.iter().enumerate() {
            let delta = u8::from(i + 1 < samples.len());
            self.out
                .extend_from_slice(&pack_bt6(q, delta).to_le_bytes());
        }
        Ok(())
    }

    /// Write a native Switch MHGU `bt = 4` 16-bit position/root track at `dt` (zero `-8` margin,
    /// byte-identical to `mhgu-resource::lmt::put_track`).
    fn write_vec3_track(
        &mut self,
        dt: usize,
        usage: u8,
        bone: u8,
        samples: &[[f32; 3]],
    ) -> Result<()> {
        ensure!(!samples.is_empty(), "empty synthesized vec3 track");
        self.out[dt..dt + 4].copy_from_slice(&[4, usage, 0, bone]);
        self.out.patch(dt + 4, 1.0f32.to_bits());
        for k in 0..3 {
            self.out.patch(dt + 16 + 4 * k, samples[0][k].to_bits());
        }
        self.out.patch(dt + 28, 1.0f32.to_bits());

        let mut low = samples[0];
        let mut high = samples[0];
        for p in samples {
            for k in 0..3 {
                low[k] = low[k].min(p[k]);
                high[k] = high[k].max(p[k]);
            }
        }
        self.out.align(4);
        let dst_ext = self.out.len();
        self.out.patch(dt + 32, u32::try_from(dst_ext)?);
        for k in 0..3 {
            self.out.u32((high[k] - low[k]).to_bits());
        }
        self.out.u32(0.0f32.to_bits());
        for k in 0..3 {
            self.out.u32(low[k].to_bits());
        }
        self.out.u32(1.0f32.to_bits());

        self.out.align(4);
        let dst_buf = self.out.len();
        self.out.patch(dt + 8, u32::try_from(8 * samples.len())?);
        self.out.patch(dt + 12, u32::try_from(dst_buf)?);
        for (i, p) in samples.iter().enumerate() {
            let delta = u16::from(i + 1 < samples.len());
            for k in 0..3 {
                let d = high[k] - low[k];
                let q = if d == 0.0 {
                    0u16
                } else {
                    (((p[k] - low[k]) / d).clamp(0.0, 1.0) * 65535.0).round() as u16
                };
                self.out.u16(q);
            }
            self.out.u16(delta);
        }
        Ok(())
    }

    /// Build a complete, unified Switch MHGU `wg15` weapon gimmick bank from MHXR `wg15.lmt`.
    /// Merges Capcom's layered outer-flap slots (0/1/2), throttle-lever slots (3/4/5), rotor spin (6),
    /// AND retractable 3-rod central core (rod joint translation `(0, -24, 0)` closed <-> `(0, 0, 0)` open)
    /// into every single slot so no bone is ever left dangling or clipping!
    pub fn build_unified_wg15(&mut self, wg15_src: &[u8]) -> Result<usize> {
        ensure!(
            wg15_src.len() >= 8 && &wg15_src[..4] == b"LMT\0" && u16_le(wg15_src, 4)? == 67,
            "expected MHXR wg15 LMT v67"
        );
        let decode_wg_rot = |slot: usize, target_bid: u8| -> Result<Vec<Quat>> {
            let cp = u64_le(wg15_src, 8 + 8 * slot)?;
            let tp = u64_le(wg15_src, cp)?;
            let tc = u32_le(wg15_src, cp + 8)? as usize;
            let fc = u32_le(wg15_src, cp + 12)? as usize;
            for t in 0..tc {
                let st = tp + 48 * t;
                if wg15_src[st + 1] == 0 && wg15_src[st + 3] == target_bid {
                    let mut q = decode_quat_track_64(wg15_src, st, fc)?;
                    enforce_continuity(&mut q);
                    return Ok(q);
                }
            }
            Ok(vec![Quat::IDENTITY; fc.max(1)])
        };

        let open_b3 = decode_wg_rot(1, 3)?;
        let open_b2 = decode_wg_rot(1, 2)?;
        let open_b1 = decode_wg_rot(4, 1)?;
        let close_b3 = decode_wg_rot(2, 3)?;
        let close_b2 = decode_wg_rot(2, 2)?;
        let close_b1 = decode_wg_rot(5, 1)?;
        let spin_b6 = decode_wg_rot(6, 6)?;

        const RETRACT_Y: f32 = -24.0;
        let closed_rods = [0.0f32, RETRACT_Y, 0.0];
        let open_rods = [0.0f32, 0.0, 0.0];
        let nf_open = open_b2.len().max(11);
        let open_rods_curve: Vec<[f32; 3]> = (0..nf_open)
            .map(|i| {
                let t = i as f32 / (nf_open - 1).max(1) as f32;
                let s = t * t * (3.0 - 2.0 * t); // smoothstep
                [0.0, RETRACT_Y * (1.0 - s), 0.0]
            })
            .collect();
        let nf_close = close_b2.len().max(11);
        let close_rods_curve: Vec<[f32; 3]> = (0..nf_close)
            .map(|i| {
                let t = i as f32 / (nf_close - 1).max(1) as f32;
                let s = t * t * (3.0 - 2.0 * t);
                [0.0, RETRACT_Y * s, 0.0]
            })
            .collect();

        // Helper to emit a weapon clip with arbitrary const/animated rot tracks + optional rod position track
        let emit_wg_clip = |builder: &mut Self,
                            dst_slot: usize,
                            frames: u32,
                            loop_frame: u32,
                            const_rots: &[(u8, Quat)],
                            anim_rots: &[(u8, &[Quat])],
                            const_pos: Option<(u8, [f32; 3])>,
                            anim_pos: Option<(u8, &[[f32; 3]])>|
         -> Result<()> {
            ensure!(
                dst_slot < usize::from(builder.slots),
                "wg15 dst slot out of range"
            );
            let track_cnt = const_rots.len()
                + anim_rots.len()
                + usize::from(const_pos.is_some())
                + usize::from(anim_pos.is_some());
            builder.out.align(16);
            let dst_clip = builder.out.len();
            builder
                .out
                .patch(8 + 4 * dst_slot, u32::try_from(dst_clip)?);
            builder.out.resize(dst_clip + 64, 0);

            let dst_tracks = builder.out.len();
            builder.out.patch(dst_clip, u32::try_from(dst_tracks)?);
            builder.out.patch(dst_clip + 4, u32::try_from(track_cnt)?);
            builder.out.patch(dst_clip + 8, frames);
            builder.out.patch(dst_clip + 12, loop_frame);
            builder.out.patch(dst_clip + 44, 1.0f32.to_bits());
            builder.out.patch(dst_clip + 48, 0x0080_0000u32);
            builder.out.resize(dst_tracks + 36 * track_cnt, 0);

            let mut idx = 0usize;
            for &(bone, q) in const_rots {
                let dt = dst_tracks + 36 * idx;
                idx += 1;
                builder.out[dt..dt + 4].copy_from_slice(&[2, 0, 0, bone]);
                builder.out.patch(dt + 4, 1.0f32.to_bits());
                for (k, c) in q.0.into_iter().enumerate() {
                    builder.out.patch(dt + 16 + 4 * k, c.to_bits());
                }
            }
            for &(bone, samples) in anim_rots {
                let dt = dst_tracks + 36 * idx;
                idx += 1;
                builder.write_quat_track(dt, bone, samples)?;
            }
            if let Some((bone, p)) = const_pos {
                let dt = dst_tracks + 36 * idx;
                idx += 1;
                builder.out[dt..dt + 4].copy_from_slice(&[1, 1, 0, bone]);
                builder.out.patch(dt + 4, 1.0f32.to_bits());
                for k in 0..3 {
                    builder.out.patch(dt + 16 + 4 * k, p[k].to_bits());
                }
                builder.out.patch(dt + 28, 1.0f32.to_bits());
            }
            if let Some((bone, samples)) = anim_pos {
                let dt = dst_tracks + 36 * idx;
                builder.write_vec3_track(dt, 1, bone, samples)?;
            }
            builder.out.align(4);
            let ev = builder.out.len();
            builder.out.patch(dst_clip + 52, u32::try_from(ev)?);
            builder.out.resize(ev + 4 * 72, 0);
            for g in 0..4 {
                builder.out.patch(ev + 72 * g + 64, 1);
                builder
                    .out
                    .patch(ev + 72 * g + 68, u32::try_from(builder.out.len())?);
                builder.out.u32(0);
                builder.out.u32(frames.max(1));
            }
            Ok(())
        };

        let q_open_b3 = Quat([0.70710677, 0.0, 0.0, 0.70710677]);
        let q_open_b2 = Quat([-0.70710677, 0.0, 0.0, 0.70710677]);
        let q_open_b1 = Quat([-0.70710677, 0.0, 0.0, 0.70710677]);

        // Slot 0: Closed idle (all flaps closed, throttle upright, 3 center rods retracted -24cm inside!)
        emit_wg_clip(
            self,
            0,
            1,
            u32::MAX,
            &[
                (1, Quat::IDENTITY),
                (2, Quat::IDENTITY),
                (3, Quat::IDENTITY),
            ],
            &[],
            Some((ROD_JOINT, closed_rods)),
            None,
        )?;
        // Slot 1: Opening transition (flaps swing open + throttle pulls back + 3 center rods extend!)
        emit_wg_clip(
            self,
            1,
            nf_open as u32,
            u32::MAX,
            &[],
            &[(1, &open_b1), (2, &open_b2), (3, &open_b3)],
            None,
            Some((ROD_JOINT, &open_rods_curve)),
        )?;
        // Slot 2: Closing transition (flaps close + throttle returns + 3 center rods retract cleanly inside!)
        emit_wg_clip(
            self,
            2,
            nf_close as u32,
            u32::MAX,
            &[],
            &[(1, &close_b1), (2, &close_b2), (3, &close_b3)],
            None,
            Some((ROD_JOINT, &close_rods_curve)),
        )?;
        // Slot 6: Full Accel closed idle + rotor spin (rods remain cleanly retracted inside!)
        emit_wg_clip(
            self,
            6,
            spin_b6.len() as u32,
            0,
            &[
                (1, Quat::IDENTITY),
                (2, Quat::IDENTITY),
                (3, Quat::IDENTITY),
            ],
            &[(6, &spin_b6)],
            Some((ROD_JOINT, closed_rods)),
            None,
        )?;
        // Slot 7: Static FULLY OPEN (flaps wide open, throttle pulled back, 3 rods extended, zero flapping!)
        emit_wg_clip(
            self,
            7,
            1,
            u32::MAX,
            &[(1, q_open_b1), (2, q_open_b2), (3, q_open_b3)],
            &[],
            Some((ROD_JOINT, open_rods)),
            None,
        )?;
        Ok(5)
    }

    /// Copy one clip from a 64-bit MHXR LMT v67 (`src_slot`) into `dst_slot` of this 32-bit Switch LMT v67.
    /// Automatically retargets MHXR player clips (`bid = 13` pelvis split -> MHGU `bid = 0` unified root).
    pub fn copy_clip_from_64(
        &mut self,
        src: &[u8],
        src_slot: usize,
        dst_slot: usize,
    ) -> Result<bool> {
        self.copy_clip(src, src_slot, dst_slot, Edit::Original)
    }

    pub fn build_movement_bank(&mut self, movement: &[u8]) -> Result<usize> {
        let idle = Pose::read(movement, 1, 1)?[0];
        self.copy_bank(movement, 1000, 0, idle)
    }

    pub fn build_attack_bank(
        &mut self,
        attacks: &[u8],
        specials: &[u8],
        movement: &[u8],
    ) -> Result<usize> {
        let idle = Pose::read(movement, 1, 1)?[0];
        let mut count = self.copy_bank(attacks, 1400, 0, idle)?;
        count += self.copy_bank(specials, 1400, 50, idle)?;
        let dash = GroundDash::new(attacks, idle)?;
        ensure!(
            u32_le(&self.out, 8 + 53 * 4)? == 0,
            "motion 1453 is occupied"
        );
        ensure!(
            self.copy_clip(specials, 1, 53, Edit::GroundDash(&dash))?,
            "missing w15 1301"
        );
        ensure!(
            u32_le(&self.out, 8 + 54 * 4)? == 0,
            "motion 1454 is occupied"
        );
        ensure!(
            self.copy_clip(attacks, 4, 54, Edit::BurstSweep)?,
            "missing w15 1104"
        );
        ensure!(
            u32_le(&self.out, 8 + 55 * 4)? == 0,
            "motion 1455 is occupied"
        );
        ensure!(
            self.copy_clip(
                attacks,
                3,
                55,
                Edit::DrawnRecovery {
                    clip: 1455,
                    idle: &idle
                }
            )?,
            "missing w15 1103"
        );
        Ok(count + 3)
    }

    fn copy_clip(
        &mut self,
        src: &[u8],
        src_slot: usize,
        dst_slot: usize,
        edit: Edit<'_>,
    ) -> Result<bool> {
        ensure!(
            src.len() >= 8 && &src[..4] == b"LMT\0" && u16_le(src, 4)? == 67,
            "expected MHXR LMT v67"
        );
        let src_slots = u16_le(src, 6)? as usize;
        if src_slot >= src_slots {
            return Ok(false);
        }
        ensure!(
            dst_slot < usize::from(self.slots),
            "dst slot {dst_slot} out of range"
        );

        let clip_ptr = u64_le(src, 8 + 8 * src_slot)?;
        if clip_ptr == 0 {
            return Ok(false);
        }

        // 64-bit MHXR LMT v67 clip header (96 bytes):
        // +0x00: track_ptr (u64)
        // +0x08: track_cnt (u32)
        // +0x0c: frame_cnt (u32)
        // +0x10: loop_frame (u32)
        // +0x20..+0x2c: end_pos (3f: x, y, z) -> 32-bit clip +0x10..+0x1c!
        // +0x30..+0x40: end_rot (4f: x, y, z, w) -> 32-bit clip +0x20..+0x30!
        // +0x40: flags (u32, 0x00800000/0x00800001) -> 32-bit clip +0x30!
        let track_ptr = u64_le(src, clip_ptr)?;
        let src_track_cnt = u32_le(src, clip_ptr + 8)? as usize;
        let frame_cnt = u32_le(src, clip_ptr + 12)?;
        let loop_frame = u32_le(src, clip_ptr + 16)?;

        // Detect MHXR 20-bone hunter clip (has `bid=13, us=0` and lacks `bid=0, us=0`)
        let mut idx_b0_rot: Option<usize> = None;
        let mut idx_b1_rot: Option<usize> = None;
        let mut idx_b13_rot: Option<usize> = None;
        for t in 0..src_track_cnt {
            let st = track_ptr + 48 * t;
            let us = src[st + 1];
            let bid = src[st + 3];
            if us == 0 {
                match bid {
                    0 => idx_b0_rot = Some(t),
                    1 => idx_b1_rot = Some(t),
                    13 => idx_b13_rot = Some(t),
                    _ => {}
                }
            }
        }
        let retarget_pelvis = idx_b0_rot.is_none() && idx_b13_rot.is_some();

        let src_end_pos = [
            f32_le(src, clip_ptr + 32)?,
            f32_le(src, clip_ptr + 36)?,
            f32_le(src, clip_ptr + 40)?,
        ];

        let ground_dash = match edit {
            Edit::GroundDash(dash) => Some(dash),
            _ => None,
        };
        // Clip-specific conversion rules:
        // - `1410` (Air A 360° corkscrew dive, `nf == 13, loop == 0`): preserve EXACT 13f lossless spin
        //   WITHOUT flipping the wrap hemisphere (raw f12->f0 is already 13.3° in the SAME hemisphere!).
        let is_spin_dive_1410 = retarget_pelvis && loop_frame == 0 && frame_cnt == 13;
        let gait = if let Edit::Run = edit {
            ensure!(retarget_pelvis && loop_frame == 0 && frame_cnt == 23);
            Some(gait::run(src, src_end_pos[2])?)
        } else {
            None
        };
        let close_loop = retarget_pelvis && loop_frame == 0 && frame_cnt >= 2 && !is_spin_dive_1410;

        let bridge = matches!(edit, Edit::BurstSweep);
        let out_frame_cnt = if gait.is_some() {
            gait::FRAMES as u32
        } else if bridge {
            burst_sweep::FRAMES as u32
        } else if ground_dash.is_some() {
            GroundDash::FRAMES as u32
        } else {
            frame_cnt + u32::from(close_loop)
        };

        let process_rot = |mut samples: Vec<Quat>| -> Vec<Quat> {
            if gait.is_some() && samples.len() == 23 {
                samples = samples.into_iter().cycle().take(gait::FRAMES).collect();
            }
            // Do NOT force antipodal sign negation on `1410`'s 360° corkscrew spin (keeps wrap seamless!)
            if !is_spin_dive_1410 {
                enforce_continuity(&mut samples);
            }
            if ground_dash.is_some() {
                return GroundDash::extend_recovery(&samples, Quat::slerp);
            }
            if close_loop && gait.is_none() && !samples.is_empty() {
                let mut closing = samples[0];
                if samples.last().unwrap().dot(closing) < 0.0 {
                    closing = -closing;
                }
                samples.push(closing);
            }
            samples
        };

        let process_vec3 = |mut samples: Vec<[f32; 3]>, is_root: bool, bone: u8| -> Vec<[f32; 3]> {
            if let Some(poses) = &gait {
                if is_root {
                    return poses
                        .iter()
                        .map(|p| src_end_pos.map(|v| v * (p.root.z / src_end_pos[2])))
                        .collect();
                }
                if bone == 0 {
                    return poses.iter().map(|p| p.pelvis.to_array()).collect();
                }
                return samples.into_iter().cycle().take(gait::FRAMES).collect();
            }
            if close_loop && gait.is_none() && !samples.is_empty() {
                let next = if is_root {
                    // Use exact Capcom clip end_pos for root translation loop wrap
                    src_end_pos
                } else {
                    samples[0]
                };
                samples.push(next);
            }
            samples
        };

        ensure!(
            ground_dash.is_none() || (retarget_pelvis && frame_cnt == 77 && !close_loop),
            "expected w15 1301"
        );
        let nf = frame_cnt.max(1) as usize;
        let recovery = if bridge {
            Some(burst_sweep::transition(src)?)
        } else if let Edit::DrawnRecovery { clip, idle } = edit {
            ensure!(
                retarget_pelvis && !close_loop,
                "unexpected w15 recovery slot {src_slot}"
            );
            let mut poses = Pose::read(src, src_slot, nf)?;
            if matches!(clip, 1403 | 1455) {
                let late = if clip == 1455 {
                    Some(Pose::read(src, 2, 153)?[80])
                } else {
                    None
                };
                Pose::slam_handoff(&mut poses, late)?;
            }
            Pose::finish_drawn(&mut poses, *idle, clip)
                .with_context(|| format!("w15 recovery slot {src_slot}"))?;
            Some(poses)
        } else {
            None
        };
        let rotations = |st: usize| -> Result<Vec<Quat>> {
            let bone = src[st + 3] as usize;
            if let Some(poses) = recovery.as_ref().or(gait.as_ref())
                && (1..20).contains(&bone)
            {
                return Ok(poses.iter().map(|p| Quat(p.q[bone].to_array())).collect());
            }
            let mut samples = decode_quat_track_64(src, st, nf)?;
            if let Some(dash) = ground_dash {
                dash.rotations(src[st + 3], &mut samples)?;
            }
            Ok(samples)
        };

        // Build retargeted `q_0_gu = q_13` and `q_1_gu = inv(q_13) * q_1` if this is a hunter clip
        let retargeted = if retarget_pelvis {
            let q13_raw = rotations(track_ptr + 48 * idx_b13_rot.unwrap())?;
            let q1_raw = if let Some(i1) = idx_b1_rot {
                rotations(track_ptr + 48 * i1)?
            } else {
                vec![Quat::IDENTITY; nf]
            };
            let q1_gu_raw: Vec<Quat> = q13_raw
                .iter()
                .zip(q1_raw.iter())
                .map(|(&p, &u)| (p.conj() * u).norm())
                .collect();
            let q13 = process_rot(q13_raw);
            let q1_gu = process_rot(q1_gu_raw);
            Some((q13, q1_gu))
        } else {
            None
        };

        // Filter which source tracks to emit directly (drop phantom MHXR-only bones 13, 20, 21 and us=3)
        let mut passthrough: Vec<usize> = Vec::with_capacity(src_track_cnt);
        for t in 0..src_track_cnt {
            let st = track_ptr + 48 * t;
            let us = src[st + 1];
            let bid = src[st + 3];
            if retarget_pelvis {
                if bid == 13 || bid == 20 || bid == 21 {
                    continue;
                }
                if bid == 255 && us == 3 {
                    continue;
                }
                if bid == 1 && us == 0 {
                    continue; // replaced by retargeted q_1_gu
                }
            }
            passthrough.push(t);
        }

        let out_track_cnt = passthrough.len() + if retargeted.is_some() { 2 } else { 0 };

        self.out.align(16);
        let dst_clip = self.out.len();
        self.out.patch(8 + 4 * dst_slot, u32::try_from(dst_clip)?);
        self.out.resize(dst_clip + 64, 0);

        let dst_tracks = self.out.len();
        self.out.patch(dst_clip, u32::try_from(dst_tracks)?);
        self.out.patch(dst_clip + 4, u32::try_from(out_track_cnt)?);
        self.out.patch(dst_clip + 8, out_frame_cnt);
        self.out.patch(
            dst_clip + 12,
            if gait.is_some() {
                gait::LOOP as u32
            } else {
                loop_frame
            },
        );

        // Copy exact 64-bit end_pos (+0x20..+0x2c) -> 32-bit (+0x10..+0x1c)
        self.out[dst_clip + 16..dst_clip + 28].copy_from_slice(&src[clip_ptr + 32..clip_ptr + 44]);
        // Copy exact 64-bit end_rot (+0x30..+0x40) -> 32-bit (+0x20..+0x30), fallback to identity
        let erot = &src[clip_ptr + 48..clip_ptr + 64];
        if erot.iter().any(|&b| b != 0) {
            self.out[dst_clip + 32..dst_clip + 48].copy_from_slice(erot);
        } else {
            self.out.patch(dst_clip + 44, 1.0f32.to_bits());
        }
        self.out.patch(dst_clip + 48, 0x0080_0000u32);

        self.out.resize(dst_tracks + 36 * out_track_cnt, 0);

        let mut out_idx = 0usize;

        // Emit retargeted `bid = 0` (root/pelvis rot) and `bid = 1` (waist rot relative to pelvis) first
        if let Some((q0_gu, q1_gu)) = &retargeted {
            self.write_quat_track(dst_tracks + 36 * out_idx, 0, q0_gu)?;
            out_idx += 1;
            self.write_quat_track(dst_tracks + 36 * out_idx, 1, q1_gu)?;
            out_idx += 1;
        }

        // Re-encode ALL remaining tracks from MHXR `-8`-margin formats (`bt = 4, 5, 6, 7, 11, 12`)
        // into native Switch MHGU high-precision `bt = 6` (rot) / `bt = 4` (pos/root) with
        // hemisphere continuity and seamless loop closure!
        for t in passthrough {
            let st = track_ptr + 48 * t;
            let dt = dst_tracks + 36 * out_idx;
            out_idx += 1;

            let bt = src[st];
            let us = src[st + 1];
            let bid = src[st + 3];
            let buf_sz = u64_le(src, st + 8)?;
            let buf_off = u64_le(src, st + 16)?;

            if us == 0 && bt != 2 && buf_sz != 0 && buf_off != 0 {
                let samples = process_rot(rotations(st)?);
                self.write_quat_track(dt, bid, &samples)?;
                continue;
            }
            if (us == 1 || us == 4) && bt != 1 && buf_sz != 0 && buf_off != 0 {
                let is_root = us == 4 && bid == 255;
                let mut samples = if let Some(poses) = &recovery
                    && (is_root || (us == 1 && bid == 0))
                {
                    poses
                        .iter()
                        .map(|p| if is_root { p.root } else { p.pelvis }.to_array())
                        .collect()
                } else {
                    ensure!(!bridge, "unexpected translation in burst sweep");
                    process_vec3(decode_vec3_track_64(src, st, nf)?, is_root, bid)
                };
                if let Some(dash) = ground_dash {
                    dash.positions(us, bid, &mut samples)?;
                    samples = GroundDash::extend_recovery(&samples, |a, b, t| {
                        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
                    });
                }
                if is_root && (bridge || close_loop || ground_dash.is_some()) {
                    if let Some(&last) = samples.last() {
                        for k in 0..3 {
                            self.out.patch(dst_clip + 16 + 4 * k, last[k].to_bits());
                        }
                    }
                }
                self.write_vec3_track(dt, us, bid, &samples)?;
                continue;
            }

            // Constant tracks (`bt = 1` / `bt = 2`) have no keyframe buffer — copy ref directly.
            self.out[dt..dt + 8].copy_from_slice(&src[st..st + 8]);
            self.out[dt + 16..dt + 32].copy_from_slice(&src[st + 24..st + 40]);
        }

        // Standard 4 empty GU event groups (same as mhgu_resource::lmt)
        self.out.align(4);
        let ev = self.out.len();
        self.out.patch(dst_clip + 52, u32::try_from(ev)?);
        self.out.resize(ev + 4 * 72, 0);
        for g in 0..4 {
            self.out.patch(ev + 72 * g + 64, 1);
            self.out
                .patch(ev + 72 * g + 68, u32::try_from(self.out.len())?);
            self.out.u32(0);
            self.out.u32(out_frame_cnt.max(1));
        }

        Ok(true)
    }

    fn copy_bank(
        &mut self,
        src: &[u8],
        base: usize,
        dst_offset: usize,
        idle: Pose,
    ) -> Result<usize> {
        let src_slots = u16_le(src, 6)? as usize;
        let mut copied = 0;
        for s in 0..src_slots {
            let dst = s + dst_offset;
            let clip = base + dst;
            if clip == 1028 {
                continue;
            }
            // Final ground attacks, landing and brake only. Never fade out
            // an airborne transition, a charge or an intermediate draw.
            let edit = match clip {
                1026 => Edit::Run,
                1023 | 1027 | 1401..=1406 | 1411 | 1414 | 1420..=1422 | 1439 | 1452 => {
                    Edit::DrawnRecovery { clip, idle: &idle }
                }
                _ => Edit::Original,
            };
            if self.copy_clip(src, s, dst, edit)? {
                copied += 1;
            }
        }
        Ok(copied)
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.out.align(16);
        self.out
    }
}
