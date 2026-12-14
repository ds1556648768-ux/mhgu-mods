//! Host-side comparison with the original ARM gate results from verify_program.py.
#[allow(dead_code)]
#[path = "../src/program.rs"]
mod program;

use mhfz_sdk::action::{BranchRules, Cursor, Time};
use mhgu_sdk::motion::MotionFrame;
use std::io::{self, BufRead};

#[cfg(test)]
#[test]
fn motion_end_completes_brake_but_keeps_sprint_open() {
    let pose = MotionFrame {
        frame: 9.,
        next: 10.,
        end: 10.,
        restart: 0.,
        blend: 0.,
        ended: false,
    };
    let brake = program::step(program::BRAKE, 0).unwrap();
    let sprint = program::step(program::SPRINT, 0).unwrap();
    assert!(!brake.complete(Time::default(), pose, false));
    for end in [
        MotionFrame {
            ended: true,
            ..pose
        },
        MotionFrame { frame: 10., ..pose },
    ] {
        assert!(brake.complete(Time::default(), end, false));
        assert!(!sprint.complete(Time::default(), end, false));
    }
}

fn main() {
    let data = include_bytes!("../target/assets/tonfa.ftfa");
    let word = |at| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    // Each probe isolates one original row, so there is no competing input.
    static RULES: BranchRules = BranchRules {
        order: &[
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
            24, 25,
        ],
        combo_override: None,
        art_commands: u32::MAX,
    };
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let values: Vec<u16> = line
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        if let [0, condition, form, stamina, ex, charged, allowed] = values[..] {
            assert_eq!(
                program::eligible(condition, form as u8, stamina != 0, ex != 0, charged != 0),
                allowed != 0,
                "{line}"
            );
            continue;
        }
        if let [3, id, index, boundary, cycle, frame, blend, finished] = values[..] {
            let wrapped = boundary == 2;
            let pose = MotionFrame {
                frame: frame.into(),
                next: frame.into(),
                end: 65535.,
                restart: 0.,
                blend: blend.into(),
                ended: boundary == 1,
            };
            let time = Time {
                cycles: cycle + u16::from(wrapped),
                ..Time::default()
            };
            let motion = program::step(id as u8, index as u8).unwrap();
            assert_eq!(
                motion.complete(time, pose, wrapped),
                finished != 0,
                "{line}"
            );
            continue;
        }
        if let [
            4,
            id,
            index,
            step,
            cycle,
            frame,
            blend,
            later_frame,
            later_blend,
            receive,
            execute,
        ] = values[..]
        {
            let field = 24 + 24 * id as usize;
            let start = word(field + 4) + 40 * index as usize;
            let row = &data[start..start + 40];
            let command = u16::from_le_bytes(row[4..6].try_into().unwrap());
            let target = u16::from_le_bytes(row[22..24].try_into().unwrap());
            let mut cursor = Cursor::new(id as u8, row, &[], &RULES);
            let press = Time {
                step: step as u8,
                cycles: cycle,
                frame: frame.into(),
                blend: blend.into(),
            };
            cursor.time = Time {
                frame: later_frame.into(),
                blend: later_blend.into(),
                ..press
            };
            let actual = cursor.branch_at_press_time(1 << command, |_| true, |_| Some(press));
            assert_eq!(
                cursor.pending_action(),
                (receive != 0).then_some(target),
                "{line}"
            );
            assert_eq!(
                actual,
                (receive != 0 && execute != 0).then_some(target),
                "{line}"
            );
            continue;
        }
        let [
            kind @ (1 | 2),
            id,
            index,
            step,
            cycle,
            frame,
            blend,
            receive,
            execute,
        ] = values[..]
        else {
            panic!("{line}")
        };
        let field = 16 + 24 * id as usize + 8 * kind as usize;
        let stride = if kind == 1 { 40 } else { 12 };
        let start = word(field + 4) + stride * index as usize;
        let row = &data[start..start + stride];
        let mut cursor = if kind == 1 {
            Cursor::new(id as u8, row, &[], &RULES)
        } else {
            Cursor::new(id as u8, &[], row, &RULES)
        };
        cursor.time.step = step as u8;
        cursor.time.cycles = cycle;
        cursor.time.frame = f32::from(frame);
        cursor.time.blend = f32::from(blend);
        if kind == 1 {
            let command = u16::from_le_bytes(row[4..6].try_into().unwrap());
            let target = u16::from_le_bytes(row[22..24].try_into().unwrap());
            assert_eq!(cursor.art_window(|_| true), execute != 0, "{line}");
            let actual = cursor.branch(1 << command, |_| true);
            assert_eq!(cursor.pending_action().is_some(), receive != 0, "{line}");
            assert_eq!(
                actual,
                (receive != 0 && execute != 0).then_some(target),
                "{line}"
            );
        } else {
            let expected = (receive != 0).then(|| {
                (
                    u16::from_le_bytes(row[8..10].try_into().unwrap()),
                    u16::from_le_bytes(row[10..12].try_into().unwrap()),
                )
            });
            assert_eq!(
                cursor.next_event().map(|(k, v, _)| (k, v)),
                expected,
                "{line}"
            );
            assert!(cursor.next_event().is_none(), "{line}");
        }
    }
}
