//! Source decisions for em155's ordinary bearing, band, and target branches.
//! The owning host supplies committed inputs for the same action instance and
//! original controller phase, and commits the resulting request once.

#[derive(Clone, Copy)]
pub enum ChoiceInput {
    /// Original 8168C518 argument, committed +B24 bearing minus current yaw.
    Bearing { relative: u16 },
    /// Source +AB3 and +A1A on the phase-one update.
    Band { inhibited: bool, band: u8 },
}

/// 8168C518 has asymmetric endpoints: 0x4000 matches, 0xC000 does not.
pub const fn source_side(relative: u16) -> bool {
    relative.wrapping_sub(0x4000) < 0x8000
}

/// Call on phase one, after the preceding source tick committed v686.
/// Returns the original (group, slot, request mode) tuple.
pub const fn choose(source: (u8, u8), input: ChoiceInput) -> Option<(u8, u8, u8)> {
    match (source, input) {
        // 81B4F940 and 8108EA1C share the native bearing split and mode 0.
        ((3, 42), ChoiceInput::Bearing { relative }) => {
            Some((3, if source_side(relative) { 43 } else { 44 }, 0))
        }
        ((3, 79), ChoiceInput::Bearing { relative }) => {
            Some((3, if source_side(relative) { 80 } else { 81 }, 0))
        }
        ((3, 82), ChoiceInput::Band { inhibited: false, band }) => {
            Some((3, match band { 1 => 83, 2 => 84, _ => 85 }, 4))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionStart {
    pub clip: u16,
    pub start_argument: u8,
    pub blend_argument: u8,
}

/// Source v670 request for a leaf's phase-zero playback. Zero arguments use
/// the matching bank record defaults. The owner also commits the phase-zero
/// side effects before advancing the original motion controller.
pub const fn opening(source: (u8, u8)) -> Option<MotionStart> {
    let clip = match source {
        (3, 43 | 80) => 52, // 8108EA86 dispatches the 3:43 handler at v193.
        (3, 44 | 81) => 41, // 8108EA92 dispatches the 3:44 handler at v194.
        (3, 58) => 49,
        (3, 59) => 54,
        (3, 83..=85) => 22, // 8108EF74/8E/A8 all call 8108EB0E.
        _ => return None,
    };
    Some(MotionStart { clip, start_argument: 0, blend_argument: 0 })
}

/// Auxiliary motion flags and heading are still updated until this source
/// controller condition passes, including while +516 is nonzero.
pub fn projectile_turn_latched(controller_open: bool, source_frame: f32) -> bool {
    controller_open && source_frame >= 50.0
}

/// Resolve the family 147 projectile row at the real M41/M52 F118 callback.
/// The F80 attached contacts and surface-dependent landing run separately.
pub const fn projectile_row(source: (u8, u8), clip: u16) -> Option<u8> {
    match (source, clip) {
        ((3, 43), 52) | ((3, 44), 41) => Some(31),
        ((3, 80), 52) | ((3, 81), 41) => Some(81),
        _ => None,
    }
}

/// Gate the shared v666 recovery edge using same-instance playback. For
/// M41/M52, retain the F118 dispatch receipt before releasing the action.
pub fn recovery_ready(
    source: (u8, u8),
    clip: u16,
    motion_finished: bool,
    projectile_submitted: bool,
) -> bool {
    motion_finished
        && (matches!((source, clip), ((3, 59), 54))
            || (projectile_row(source, clip).is_some() && projectile_submitted))
}

/// Use the outcome from the matching original check. 57/60 and 83–85
/// require qualification, retarget and point publication, while M49 uses
/// 81B4B25E's held-target check and +528 update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetOutcome {
    /// The route's original target check and any failure side effects completed.
    Ineligible,
    /// The route's original target check and its required writes completed.
    Committed,
}

/// Shared 5000-unit qualifier. 81B4A81C also checks this limit in Thumb,
/// then runs A44C/A734 before publishing the branch outcome.
pub fn target_157_in_range(action: (u8, u8), original_distance: f32) -> bool {
    action == (2, 157) && (0.0..=5000.0).contains(&original_distance)
}

/// Source 81B4FEDE / 81B505C0 share 8173331C at sample 160 and +AB3.
/// Phase zero preserves current playback. Phase two retries with fresh target
/// qualification and only +AB3 as the timing gate.
pub fn target_continuation(
    source: (u8, u8),
    phase: u8,
    controller_open: bool,
    source_frame: f32,
    inhibited: bool,
    target: Option<TargetOutcome>,
) -> Option<(u8, u8, u8)> {
    let fallback = match source {
        (3, 57) => 59,
        (3, 60) => 13,
        _ => return None,
    };
    let ready = match phase {
        1 => controller_open && source_frame >= 160.0,
        2 => true,
        _ => false,
    };
    if ready && !inhibited {
        Some((3, if target? == TargetOutcome::Committed { 58 } else { fallback }, 4))
    } else {
        None
    }
}

/// M49 checks 81B4B25E on real completion. The successful phase-two retry
/// resubmits 3:10 without running the completion test again.
pub fn m49_continuation(
    phase: u8,
    inhibited: bool,
    motion_finished: bool,
    target: Option<TargetOutcome>,
) -> Option<(u8, u8, u8)> {
    match phase {
        1 if !inhibited && motion_finished => {
            Some((3, if target? == TargetOutcome::Committed { 10 } else { 11 }, 4))
        }
        2 if !inhibited => Some((3, 10, 4)),
        _ => None,
    }
}

/// +470 initial manual motion from row22 +0x10/+0x14/+0x18 for 3:83–85.
pub const fn pursuit_initial_stride(source: (u8, u8)) -> Option<f32> {
    match source {
        (3, 83) => Some(0.0),
        (3, 84) => Some(5.0),
        (3, 85) => Some(10.0),
        _ => None,
    }
}

/// Phase two of 8108EB0E: after the M22 C94 threshold was committed in
/// phase one, the original 81733142 window crosses F108 before M25 starts.
pub fn pursuit_followup(
    source: (u8, u8),
    controller_open: bool,
    previous_frame: f32,
    source_frame: f32,
) -> Option<MotionStart> {
    (matches!(source, (3, 83..=85))
        && controller_open
        && previous_frame <= 108.0
        && source_frame > 108.0)
        .then_some(MotionStart { clip: 25, start_argument: 34, blend_argument: 20 })
}

/// Phase three crosses M25 F160; phase four rechecks the same target path.
/// The host must also execute the real M22/M25 movement and attack events.
pub fn pursuit_continuation(
    phase: u8,
    controller_open: bool,
    previous_frame: f32,
    source_frame: f32,
    inhibited: bool,
    target: Option<TargetOutcome>,
) -> Option<(u8, u8, u8)> {
    let ready = match phase {
        3 => controller_open && previous_frame <= 160.0 && source_frame > 160.0,
        4 => true,
        _ => false,
    };
    if ready && !inhibited {
        Some((3, if target? == TargetOutcome::Committed { 58 } else { 59 }, 4))
    } else {
        None
    }
}
