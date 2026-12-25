//! Source script numbers from p0.json AI.scripts. Motion dispatch and weighted
//! rows from extreme-combat.json. One owner advances at motion boundaries.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pose {
    pub clip: u16,
    pub mode: u8,
    pub action: (u8, u8),
}

pub const DEATH: Pose = Pose { clip: 67, mode: 0, action: (6, 1) };

// Local state IDs outside the EMD script range.
const ENTRY: u8 = 41;
const DOWN: u8 = 42;
const RETURN: u8 = 43;

const EXIT: u8 = 44;
const RISE: u8 = 45;
const SUBMERGE: u8 = 46;
const IDLE: u8 = 47;
const FLINCH: u8 = 48;

// EMD 222..226 and 227..231. Preserve script order, including the zero
// weight entries. Main rows 1 and 3 coincide, only phase 5 flips 0 and 2.
type Pool = &'static [(u8,u8)];
const SPECIAL: [Pool; 5] = [
    &[(8,26),(21,6)], &[(34,26),(21,6)], &[(30,26),(21,6)],
    &[(10,26),(21,6)], &[(31,26),(21,6)],
];
const LATE: Pool = &[(1,1),(2,1),(3,1),(4,1),(5,2),(12,2),(27,3),(17,1),
                    (18,1),(19,4),(20,3),(25,3),(26,3),(35,2),(39,4)];
const MAIN: [Pool; 5] = [
    &[(1,1),(2,1),(3,1),(4,1),(5,2),(12,4),(13,3),(14,4),(15,3),(17,1),(18,1),(20,4),(27,3),(28,3)],
    &[(1,1),(2,1),(3,1),(4,1),(5,2),(12,3),(13,2),(14,4),(15,4),(17,1),(18,1),(20,4),(27,3),(28,4)],
    &[(1,1),(2,2),(3,1),(4,1),(5,2),(12,3),(14,4),(17,1),(18,1),(20,4),(25,4),(33,4),(35,4)],
    LATE, LATE,
];
const BACK: [Pool; 5] = [
    &[(1,2),(2,0),(12,10),(14,10),(27,10)], &[(1,3),(2,0),(12,10),(14,10),(27,9)],
    &[(1,3),(2,0),(12,9),(14,6),(35,8),(38,6)], &[(1,3),(2,0),(12,11),(14,0),(35,10),(38,8)],
    &[(1,8),(2,0),(12,9),(14,0),(35,9),(38,6)],
];

fn draw(pool: Pool, roll: u32) -> u8 {
    let mut ticket = (roll & 31) as u8;
    for &(id,w) in pool {
        if ticket < w { return id; }
        ticket -= w;
    }
    unreachable!()
}

#[derive(Clone, Copy, Debug)]
pub struct Ai {
    phase: u8,
    script: u8,
    step: u8,
    mode: u8,
    timer: u16, // +1442 in mode 0, +1440 in mode 1
    redirects: u8, // +3271
    pending: bool, // +1485
    attacks: u8, // +1436, only the comparison with 2 matters
    heading: u16, // +164 at the start of this motion
}

impl Ai {
    pub const fn new(phase:u8) -> Self {
        // 81B72500 waits for a hunter, then starts 71. GU spawns the
        // encounter in-area. Never display the fully surfaced idle first.
        let entry=if phase==1{1}else{0};
        Self { phase, script: ENTRY, step: entry, mode: entry, timer: if phase==1{3600}else{2700},
               redirects: 0, pending: false, attacks:0, heading:0 }
    }

    pub fn pose(&self) -> Pose {
        let (group, slot, clip) = match self.script {
            ENTRY => match (self.phase,self.step) {
                (1,_) => (6,13,71),
                (3,_) => (6,9,1),
                (_,0) => (6,3,44),
                _ => (6,12,53),
            },
            EXIT => (6,6,if self.step==0 {1} else {44}),
            DOWN => match self.step {
                0 => (4,21,60),
                1..=5 => (4,22,61),
                _ => (4,23,62),
            },
            RETURN => (2,99,44),
            RISE => (2,10,53),
            SUBMERGE => (2,1,20),
            IDLE => (0,0,1),
            FLINCH => (4,0,64),
            1 => (0,1,1),
            2 => (0,2,2),
            3 => (1,0,3),
            4 => (1,1,4),
            17 | 18 => {
                let side = self.script-17;
                let part = match self.step { 0=>0, 4=>2, _=>1 };
                (1,12+2*part+side,u16::from(5+3*side+part))
            }
            20 => (0,3,11),
            25 if self.step==0 => (1,1,4),
            // Script 36/38's 1/18 dispatches to slots 19..24 according to yaw.
            36 | 38 if self.step<5 => {
                let side = (self.heading>=0x8000) as u8;
                if self.step>=3 { (1,23+side,3+u16::from(side)) }
                else { (1,19+2*self.step+side,u16::from(5+3*side+self.step)) }
            }
            8 => (2,4,45),
            10 => (2,6,42),
            12 => (3,0,24),
            13 => (3,1,40),
            14 => (3,2,34),
            15 => (3,3,30+self.step as u16),
            19 => (3,10,32),
            21 => (2,if self.phase==5 {26} else {7},44),
            25 => (3,20,47),
            26 => (3,21,48),
            27 => (3,22,if self.phase>=4 {79} else {49}),
            28 => (3,23,50),
            30 => (2,20,46),
            31 => (2,21,52),
            33 if self.step==5 => (3,16,39),
            33 => (3,26,if self.step==0 {32} else {37}),
            34 => (2,23,56),
            35 => (3,25,24+self.step as u16),
            36 => (3,27,72),
            37 => (3,28,if self.step==0 {73} else {78}),
            38 => (3,29,74),
            39 => (3,30,75),
            40 if self.phase==5 => (3,31,76),
            40 => (2,1,20),
            _ => unreachable!(),
        };
        Pose { clip, action: (group,slot), mode: self.mode }
    }

    pub fn tick(&mut self, steps: u32, broken: bool) {
        // 81B6BB2A..BB42 runs before the decrement on every update.
        // +2927 stays positive for this phase, even after 4/23 finishes.
        if broken {
            self.mode=0;
            self.pending=false;
            self.timer=10;
        }
        if self.pose().action.0 != 6 {
            self.timer = self.timer.saturating_sub(steps.min(u32::from(u16::MAX)) as u16);
        }
    }

    fn open(&mut self) {
        self.mode = 1;
        self.timer = if self.phase==5 {0} else {3600};
    }

    fn close(&mut self) {
        self.mode = 0;
        self.timer = 2700;
        self.pending = false;
    }

    /// 2/1 calls 81B7B174 on crossing frame 1000 (81B700A4).
    pub fn frame(&mut self, frame:f32) {
        if self.pose().clip==20 && self.mode==1 && frame>=1000.0 {
            self.close();
        }
    }

    /// 81B70E0C (literal 200) and 81B70DB4 (row 32 +32).
    pub fn cutoff(&self) -> Option<f32> {
        if self.step!=0{return None}
        match self.script{35=>Some(200.),33=>Some(300.),_=>None}
    }
    pub fn cut(&self,frame:f32) -> bool {
        self.cutoff().is_some_and(|at|frame>=at)
    }

    pub fn hold_yaw(&mut self,frame:f32) {
        self.heading=self.yaw(frame);
    }

    // 81B6ABE0 and 81B71080 case 0. +1040 is cleared at entry.
    pub fn flinch(&mut self,frame:f32)->bool{
        if self.mode!=0 || !matches!(self.pose().clip,1..=10|30..=34){return false}
        self.hold_yaw(frame);
        self.begin(FLINCH,0);
        true
    }

    pub fn broken(&mut self) -> Pose {
        if self.script!=DOWN {
            self.close();
            self.timer = 10;
            self.script = DOWN;
            self.step = 0;
        }
        self.pose()
    }


    // 81B6B778 reads EMD +12. All eight turn rows are 0.8.
    pub const TURN_SPEED:f32=0.8;

    // 81B6D804..E6C4. Reconstruct completed source ticks from the
    // accepted animation frame so seeks and handoffs need no new counter.
    pub fn yaw(&self, frame:f32) -> u16 {
        let (start,end,amount):(f32,f32,u32) = match self.pose().clip {
            3|4 => (0.,100.,0x71c),
            5|8 => (30.,140.,0xaab),
            6|9 => (0.,90.,0xaab),
            7|10 => (0.,120.,0xaab),
            _ => return self.heading,
        };
        let align = matches!(self.script,36|38);
        let finish=align && matches!(self.step,2|4);
        let right=if align {self.heading>=0x8000} else {matches!(self.script,4|18|25)};
        let signed=|n:u32| if right {n as u16} else {0u16.wrapping_sub(n as u16)};
        if frame>=end {
            return if finish {0} else {self.heading.wrapping_add(signed(amount))};
        }
        if frame<start {return self.heading}
        // 81B6E1F2 / E3D2 mirror whole degrees on the high half only.
        let span=if !finish {amount} else if right {
            (self.turn_degrees()*65536+180)/360
        } else {u32::from(self.heading)};
        // +B71 is zero in the four-player setup. Truncate once per
        // source tick, then accumulate modulo 65536. Frame 0 initializes.
        let stride=(span as f32/((end-start)*0.5)*Self::TURN_SPEED*100./100.) as u32;
        let period=2.*Self::TURN_SPEED;
        let ticks=((frame+0.0005)/period) as u32;
        let before=(start/period) as u32; // F30 starts at tick 19 (30.4)
        self.heading.wrapping_add(signed(stride*ticks.saturating_sub(before)))
    }

    // 81B6E9DE..EA9C truncates the unsigned angle to whole degrees
    // *before* mirroring the second half of the circle.
    fn turn_degrees(&self) -> u32 {
        let degrees = (u32::from(self.heading)*360)>>16;
        if self.heading>=0x8000 {360-degrees} else {degrees}
    }

    // 8168CC42 writes +1040. MOT20 sets it to 4 at 1300 (81B7A514),
    // MOT53 clears it at 200 (81B794A6). Called at completion only.
    fn submerged(&self) -> bool {
        matches!(self.pose().clip,20|42|44|45|46|52|56)
    }

    /// 81B7235A waits until the interrupted action ends. Skip the neutral
    /// pose for its four jump-table exceptions. The host then starts phase+1.
    pub fn transition(&mut self) -> bool {
        if self.script==EXIT || matches!(self.pose().clip,30|37|61|67) {
            return false;
        }
        let submerged = self.submerged();
        self.heading = self.yaw(2400.);
        self.close();
        self.script = EXIT;
        self.step = submerged as u8;
        true
    }

    fn begin(&mut self,id:u8,step:u8) -> Pose {
        self.script = id;
        self.step = step;
        let pose = self.pose();
        match pose.action.0 {
            2 => self.attacks=0,
            3 => self.attacks=(self.attacks+1).min(2),
            _ => {}
        }
        pose
    }

    fn attack(&mut self,id:u8,remaining:u8) -> Pose {
        if self.mode==0 && self.timer>0 && matches!(self.phase,2|3|5)
            && ((self.redirects==0 && remaining<=66) || (self.redirects==1 && remaining<=33)) {
            self.redirects = if remaining<=33 {2} else {1};
            self.begin(37,0)
        } else {
            self.begin(id, u8::from(id==25))
        }
    }

    pub fn next(&mut self, roll:u32, remaining:u8, enraged:bool) -> Pose {
        let submerged = self.submerged();
        let group2 = self.pose().action.0==2;
        let turn = self.turn_degrees();
        self.heading = self.yaw(2400.);
        match self.script {
            ENTRY => match (self.phase,self.step) {
                (1,_) => {}
                (3,_) => return self.attack(35,remaining), // 81B7226E
                (_,0) => return self.begin(ENTRY,1), // 81B7272A -> 6/12
                (2|5,_) => return self.begin(37,0), // 81B7213C, 81B72170
                (4,_) => return self.begin(39,0), // 81B72566
                _ => {}
            },
            DOWN if self.step<6 => return self.begin(DOWN,self.step+1),
            FLINCH => return self.begin(IDLE,0),
            // 81B708BA decrements EMD 37 +32 (4) on completion, then
            // dispatches 3/16, whose own handler starts MOT39.
            33 if self.step<4 => {
                self.step+=1;
                return self.pose();
            }
            33 if self.step==4 => return self.begin(33,5),
            15 | 35 | 37 if self.step==0 => {
                self.step=1;
                return self.pose();
            }
            17|18 if self.step<4 => {
                // 81B6D984 rolls inclusive [1,3] from EMD row 6 +36/+38.
                let step = if self.step==0 { 1+(roll%3) as u8 }
                           else if self.step==1 { 4 } else { self.step-1 };
                return self.begin(self.script,step);
            }
            25 if self.step==0 => return self.attack(25,remaining),
            36|38 if self.step<5 => {
                let step = match self.step {
                    // 81B6EA20 / EA6A: floor((degrees-15)/15);
                    // 81B6E0FC repeats the middle only if --count > 0.
                    0|1 if turn>=45 => 1,
                    0|1 => 2,
                    3 => 4,
                    _ => 5,
                };
                if step==5 {
                    if self.script==36 {
                        self.open();
                        self.pending=true;
                    } else {
                        self.pending=false;
                    }
                }
                return self.begin(self.script,step);
            }
            40|SUBMERGE => {
                if self.mode==1 { self.close(); }
                if self.script==SUBMERGE || self.phase!=5 {
                    self.heading=0; // 2/99 resets to the initial yaw at 81B6F71E
                    return self.begin(RETURN,0);
                }
            }
            // All mapped special requests increment +1375 and return through
            // 2/2. EMD row 20 gives 1/1/1, so 81B7000C selects 2/10.
            8|10|21|30|31|34 => {
                self.heading=0;
                return self.begin(RISE,0);
            }
            _ => {}
        }

        let p=usize::from(self.phase-1);
        let id = if self.mode==1 {
            if !group2 && self.timer==0 {
                40
            } else if !group2 && self.timer<1800 && self.pending && matches!(self.phase,3|4) {
                38
            } else {
                draw(BACK[p],roll)
            }
        } else if !group2 && self.timer==0 {
            36
        } else {
            // 816AAAD4: 35 -> 816A8A2C (+0xaa6 != 0) then
            // 51 -> 816A789E (+0x410 == 4). Each true selects the first body.
            let pool = if !submerged { MAIN[p] }
                       else if !enraged && self.phase==5 { &[(21,26),(31,6)][..] }
                       else { SPECIAL[p] };
            draw(pool,roll)
        };
        match id {
            // Script 5 (2/24) is a gate without its own clip, 81B6F9C8.
            5 => if self.attacks>=2 { self.begin(SUBMERGE,0) } else { self.begin(IDLE,0) },
            36|38 => {
                let degrees = self.turn_degrees();
                let step = if degrees>15 {0} else if degrees>10 {3} else {4};
                self.begin(id,step)
            }
            12..=15 | 19 | 26..=28 | 33 | 35 | 39 => self.attack(id,remaining),
            _ => self.begin(id,0),
        }
    }

    pub fn snapshot(&self) -> [u8;7] {
        let [lo,hi] = self.timer.to_le_bytes();
        let [a,b] = self.heading.to_le_bytes();
        let state = self.step | self.mode<<3 | self.redirects<<4 | self.attacks<<6;
        [self.script,state,lo,hi,a,b,self.pending as u8]
    }

    pub fn restore(phase:u8, data:[u8;7]) -> Option<Self> {
        let [script,state,lo,hi,a,b,flag] = data;
        let step = state&7;
        let mode = state>>3 & 1;
        let redirects = state>>4 & 3;
        let attacks = state>>6;
        let heading = u16::from_le_bytes([a,b]);
        let timer = u16::from_le_bytes([lo,hi]);
        if !(1..=5).contains(&phase) || flag>mode || redirects>2 || attacks>2 ||
            (redirects>0 && !matches!(phase,2|3|5)) ||
            timer>if mode==0 {2700} else if phase==5 {0} else {3600} { return None; }
        let p = usize::from(phase-1);
        let legal = match script {
            ENTRY => step<=1 && (phase!=1 || step==1) && (phase!=3 || step==0) && mode==u8::from(phase==1)
                && attacks==0 && redirects==0 && flag==0,
            EXIT => phase<5 && mode==0 && step<=1,
            DOWN => mode==0 && step<=6,
            RETURN | RISE | SUBMERGE => mode==0 && step==0 && attacks==0,
            IDLE | FLINCH => mode==0 && step==0,
            36 => step<=5 && mode==u8::from(step==5) && flag==mode,
            37 => mode==0 && matches!(phase,2|3|5) && step<=1,
            40 => step==0 && (mode==1 || phase!=5),
            5 => false, // 2/24 dispatches immediately and has no independent snapshot.
            _ => {
                let pools = if mode==1 {[BACK[p],&[][..]]} else {[MAIN[p],SPECIAL[p]]};
                !(script==38 && step==5 && flag!=0)
                    && pools.iter().any(|pool| pool.iter().any(|&(id,w)| id==script && w>0))
                    && step<=match script {
                        15|25|35 => 1,
                        17|18 => 4,
                        33|38 => 5,
                        _ => 0,
                    }
            }
        };
        legal.then_some(Self { phase,script,step,mode,timer,redirects,pending:flag==1,attacks,heading })
    }
}
