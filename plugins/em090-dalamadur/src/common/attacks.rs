//! Packed LMT markers from 4U 76C7B4, 771E60 and 8A1604. Entries in the
//! two channels are independent. A timed entry uses its own ETD start and
//! duration; a held entry is replaced or closed by an explicit marker.
use crate::common::playback::Window;
use mhgu_sdk::monster::{
    ActionId,
    context::{
        AttackChannel::{self, Primary as A, Secondary as B},
        MonsterContext,
    },
};

enum Event {
    Timed(u16),
    Hold(u16),
    Close,
    CloseAll,
}
use Event::{Close, Hold, Timed};

fn events(group: u8, clip: u16) -> &'static [(u16, AttackChannel, Event)] {
    match (group, clip) {
        (2, 2) => &[(168, A, Timed(66))],
        (2, 22) => &[(0, A, Timed(62)), (228, A, Timed(66))],
        (2, 42) => &[(208, A, Timed(66))],
        (2, 61) => &[
            (0, A, Timed(11)),
            (40, B, Hold(12)),
            (468, B, Close),
            (526, A, Hold(14)),
            (590, A, Close),
            (1320, A, Hold(56)),
            (1340, A, Hold(25)),
            (1440, A, Close),
        ],
        (2, 62) => &[
            (0, A, Timed(27)),
            (180, A, Hold(15)),
            (500, A, Close),
            (1280, A, Hold(16)),
            (1356, A, Close),
            (1420, A, Hold(26)),
            (1480, A, Close),
        ],
        (2, 63) => &[
            (0, A, Timed(17)),
            (200, B, Hold(29)),
            (264, B, Close),
            (1150, A, Hold(30)),
            (1250, A, Close),
            (1586, A, Hold(18)),
            (1750, A, Close),
            (2200, A, Hold(18)),
        ],
        (2, 64) => &[
            (0, A, Timed(19)),
            (40, B, Hold(67)),
            (590, B, Close),
            (1380, A, Hold(20)),
            (1550, A, Close),
            (2240, A, Hold(31)),
            (2266, A, Hold(32)),
            (2406, A, Close),
        ],
        (2, 65) => &[
            (0, A, Timed(37)),
            (200, A, Hold(65)),
            (200, B, Hold(38)),
            (220, A, Close),
            (276, B, Close),
            (340, A, Hold(23)),
            (520, A, Close),
        ],
        (2, 66) => &[
            (0, A, Timed(33)),
            (216, A, Hold(34)),
            (246, B, Hold(61)),
            (252, A, Hold(21)),
            (260, B, Close),
            (688, A, Close),
            (1470, A, Hold(35)),
            (1470, B, Hold(36)),
            (1556, A, Close),
            (1640, A, Event::CloseAll),
        ],
        (7, 513) => &[(0, A, Timed(47)), (250, B, Hold(10)), (320, B, Close)],
        (7, 516) => &[
            (0, A, Timed(7)),
            (0, B, Timed(48)),
            (208, A, Hold(58)),
            (318, A, Close),
        ],
        (7, 522) => &[(0, A, Timed(47))],
        (7, 533) => &[
            (0, A, Timed(2)),
            (0, B, Timed(42)),
            (290, A, Hold(59)),
            (356, A, Close),
            (386, A, Hold(55)),
            (418, A, Close),
        ],
        (7, 534 | 537 | 542 | 547) => &[(0, A, Timed(43))],
        (7, 536) => &[(0, A, Timed(4))],
        (7, 553 | 554) => &[
            (0, A, Timed(3)),
            (290, A, Timed(60)),
            (300, B, Hold(44)),
            (350, B, Close),
            (358, A, Close),
            (380, B, Hold(45)),
            (420, B, Close),
        ],
        (7, 555) => &[
            (0, A, Timed(57)),
            (84, B, Timed(49)),
            (144, B, Timed(57)),
            (166, B, Close),
            (170, B, Timed(50)),
            (200, B, Close),
        ],
        (7, 557) => &[
            (0, A, Timed(51)),
            (0, B, Timed(52)),
            (110, A, Hold(53)),
            (128, A, Close),
            (180, A, Hold(5)),
            (290, A, Close),
        ],
        (7, 559) => &[(0, A, Timed(49))],
        (7, 564) => &[
            (488, A, Hold(63)),
            (498, A, Close),
            (688, A, Hold(63)),
            (704, A, Close),
            (940, A, Hold(63)),
            (1112, A, Close),
        ],
        (7, 573) => &[
            (170, A, Hold(6)),
            (190, A, Close),
            (250, A, Hold(6)),
            (294, A, Close),
        ],
        (7, 613) => &[(0, A, Timed(1)), (0, B, Timed(7))],
        (7, 614) => &[(0, A, Timed(2))],
        (7, 616) => &[(0, A, Timed(21))],
        (7, 617) => &[(0, A, Timed(8))],
        (7, 623) => &[
            (420, A, Hold(5)),
            (444, A, Close),
            (730, A, Hold(5)),
            (756, A, Close),
            (1220, A, Hold(5)),
            (1300, A, Close),
        ],
        (7, 624) => &[(0, A, Timed(6))],
        (7, 633) => &[(0, A, Timed(3))],
        (7, 634) => &[(0, A, Timed(9))],
        (7, 653) => &[(0, A, Timed(4))],
        _ => &[],
    }
}

pub(crate) fn apply(ctx: &mut MonsterContext<'_>, action: ActionId, window: Window) {
    let Window {
        clip,
        prev: previous,
        sample,
    } = window;
    if clip == 0 {
        ctx.close_attacks();
        return;
    }
    // 76E374 -> 76E050: the same wind-up has three different reactions.
    // Select by the command, not just by the clip (also used by group 2).
    if action.group == 1 && (3..=11).contains(&action.slot) && matches!(clip, 2 | 22 | 42) {
        let crossed = |frame: f32| previous < frame && frame <= sample;
        if clip == 22 && crossed(0.) {
            ctx.open_attack(62);
        }
        if clip == 2 && crossed(135.) {
            ctx.open_sustained_attack_channel(B, 10);
        }
        if crossed(match clip {
            2 => 168.,
            22 => 228.,
            _ => 208.,
        }) {
            ctx.open_attack(match action.slot {
                3..=5 => 66,
                6..=8 => 46,
                _ => 1,
            });
        }
        if clip == 2 && crossed(185.) {
            ctx.close_attack_channel(B);
        }
    }
    if action.group == 7 {
        super::breath::fire_if_crossed(ctx, action.slot, clip, previous, sample);
        if clip == 613 && previous < 218. && sample >= 218. {
            ctx.world_attack_at(
                crate::pair(ctx).assets.tremor_row,
                [-805., 489., -1105.],
                1.,
                0.,
                sample - 218.,
            );
            ctx.shake_camera_at(6, [-1006., 1500., -1105.]);
        }
    }
    for &(marker, channel, ref event) in events(action.group, clip) {
        let mark = f32::from(marker);
        if previous < mark && mark <= sample {
            match *event {
                Timed(row) => ctx.open_attack_channel(channel, row, 0),
                Hold(row) => ctx.open_sustained_attack_channel(channel, row),
                Close => ctx.close_attack_channel(channel),
                Event::CloseAll => ctx.close_attacks(),
            }
        }
    }
}
