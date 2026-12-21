use mhgu_sdk::{
    hunter::party::HunterStates,
    weapon::style::part_motion::{Clip, Layer, Pose},
};

// Vita 81ECF71C looks up a clip in 827ACEB8 after resolving the final
// event 20/21 for each hand. The two MOT groups keep the same slot numbers.
const CLIPS: [[i8; 7]; 7] = [
    [1, 7, 8, 9, 10, -1, -1],
    [13, 2, 18, 20, -1, 32, 40],
    [14, 22, 3, 19, -1, 33, 41],
    [15, 23, 24, 4, 28, 34, 42],
    [16, 25, 26, 29, -1, 35, 43],
    [-1, 36, 37, 38, 39, -1, -1],
    [-1, 44, 45, 46, 47, -1, -1],
];
#[derive(Clone, Copy)]
pub struct Pistons {
    state: [u8; 2],
    clip: [u8; 2],
    frame: [f32; 2],
}
impl Default for Pistons {
    fn default() -> Self {
        REST
    }
}
impl Pistons {
    pub fn advance(&mut self, actor: u32, elapsed: f32) {
        for (side, frame) in self.frame.iter_mut().enumerate() {
            let before = *frame;
            *frame += elapsed;
            if before < 2. && *frame >= 2. {
                crate::fx::piston_flash(actor, side, self.clip[side]);
            }
        }
    }
    pub fn change(&mut self, actor: u32, side: usize, next: u8, late: f32) {
        let old = self.state[side];
        if old == next {
            return;
        }
        let clip = CLIPS[old as usize][next as usize];
        let clip = if clip < 0 {
            CLIPS[next as usize][next as usize]
        } else {
            clip
        };
        if clip >= 0 {
            self.clip[side] = clip as u8;
            self.frame[side] = late;
            if late >= 2. {
                crate::fx::piston_flash(actor, side, self.clip[side]);
            }
        }
        self.state[side] = next;
    }
    pub fn publish(self, actor: u32) {
        POSES.with(actor, |pose| *pose = self);
    }
}
const REST: Pistons = Pistons {
    state: [0; 2],
    clip: [1; 2],
    frame: [0.; 2],
};
static POSES: HunterStates<Pistons> = HunterStates::new(|| REST);

pub fn remove(actor: u32) {
    POSES.remove(actor);
}

pub extern "C" fn layer(pose: Pose, offhand: bool) -> Layer {
    if pose.motion == crate::motion::WHETSTONE {
        // 817E09CE extends each piston separately and resets them on frames 288/300.
        let frame = unsafe { *((pose.actor + 1280) as *const f32) };
        let (open, close) = if offhand { (12., 300.) } else { (22., 288.) };
        let (id, start) = if frame >= close {
            (CLIPS[3][0], close)
        } else if frame >= open {
            (CLIPS[0][3], open)
        } else {
            (CLIPS[0][0], 0.)
        };
        return Layer {
            clip: Clip {
                bank: 3,
                slot: id as u8,
            },
            frame: frame - start,
        };
    }
    let state = POSES.with(pose.actor, |p| *p);
    let side = usize::from(offhand);
    // 81ECF5CA retracts each piston via transition clips when a hand returns to
    // the back. GU can retain the drawn flag throughout a roar reaction.
    let id = if crate::motion::roar(pose.motion) {
        1
    } else {
        state.clip[side]
    };
    Layer {
        clip: Clip { bank: 3, slot: id },
        frame: state.frame[side],
    }
}
