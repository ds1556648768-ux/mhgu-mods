use crate::{Target, ai, routes, with_state};
use mhfz_sdk::monster::target::{Targeting, bearing};
use mhgu_sdk::{geometry::{Angle, Bearing}, monster::context::MonsterContext};

#[derive(Clone, Copy, Default)]
pub struct Flight {
    pub arena_center: Option<[f32; 3]>,
    origin: [f32; 3],
    heading: u16,
    // Last accepted plugin-owned flight for exit cleanup, not the GU move mode.
    active: bool,
    rebased: bool,
    descent_speed: f32,
    entry_descent_speed:f32,
    descent_age: f32,
    descent_previous: f32,
    descent_fraction: f32,
    charge_distance: f32,
    charge_ticks: f32,
    charge_fraction: f32,
    charge_position: [f32; 3],
    approach_velocity: [f32; 3],
    peer_anchor:Option<[f32;3]>,
    curve_previous: Option<f32>,
    curve_clock: f32,
}

// Vita 819BE2CE with flight index 14, tables 825D9688 and 825D9A60.
// The clip is sampled at the same 60 Hz positions by the LMT converter.
const HOP: &[(f32, f32, f32)] = &[
    (74., 0., 0.),
    (76., 26.5, -202.5),
    (84., 271., -440.),
    (92., 362.5, -578.),
    (102., 449., -660.),
    (114., 459., -743.),
    (136., 370., -877.),
    (156., 243., -947.),
    (180., 0., -1000.),
];

fn hop_sample(sample: f32) -> (f32, f32) {
    let i = HOP.partition_point(|point| point.0 < sample);
    if i == 0 {
        return (0., 0.);
    }
    if i == HOP.len() {
        return (0., -1000.);
    }
    let (a, ay, az) = HOP[i - 1];
    let (b, by, bz) = HOP[i];
    let t = (sample - a) / (b - a);
    (ay + (by - ay) * t, az + (bz - az) * t)
}

fn curve_sample(points: &[(f32, f32)], sample: f32) -> f32 {
    let index = points.partition_point(|&(frame, _)| frame < sample);
    if index == 0 {
        return points[0].1;
    }
    if index == points.len() {
        return points[index - 1].1;
    }
    let (first, low) = points[index - 1];
    let (last, high) = points[index];
    low + (high - low) * (sample - first) / (last - first)
}

pub fn bind_arena(ctx: &MonsterContext<'_>) {
    if !crate::battle_execute(ctx) || with_state(ctx, |state| state.flight.arena_center.is_some()) {
        return;
    }
    let arena = ctx.rule_state();
    let summit = matches!(mhgu_sdk::scene::Scene::current(),
        Some(mhgu_sdk::scene::Scene::Quest(q)) if q.number()==11023605 && q.map_id().get()==72 && q.area()==1 && arena.area==1);
    let [x, z] = if summit { [10000.,10000.] } else { match (arena.quest_map % 100, arena.area) {
        (72, 1) => [10000., 10000.],
        (16, _) => [0., 0.],
        _ => return,
    }};
    if let Some(y) = ctx.character().floor_at([x, 200., z]).filter(|y| y.is_finite())
        .or_else(|| (summit || arena.quest_map % 100 == 72 && arena.area == 1).then_some(0.)) {
        with_state(ctx, |state| state.flight.arena_center = Some([x, y, z]));
        forge::log::prelude::info!("23605 R12 arena {x} {y} {z}");
    }
}

pub fn begin(ctx: &mut MonsterContext<'_>, clip: u16, start: u32) {
    let origin = ctx.simulation_position();
    let source = with_state(ctx, |state| state.source);
    let landing = source.is_some_and(|source| source.group == 2 && source.slot == 1);
    let charge = source.filter(|source| {
        clip == 17 && source.group == 3 && is_charge(source.slot)
    });
    let authoritative_peer=ctx.network_controller().is_some()&&!ctx.locally_owned()&&crate::world_ledger::motion_key(ctx,clip).is_some();
    let aim = if authoritative_peer{None}else{charge.and_then(|source| ai::action_aim(ctx, source))};
    let distance = aim.map(|aim| aim.distance);
    if charge.is_some() {
        // GU previously stored this heading only in the replicated command.
        // The 30 Hz turn step then had to unwind an entire old facing at
        // running speed. Align the opening run to its accepted target.
        let entry_heading = with_state(ctx, |state| state.source_heading);
        let aimed=aim.map(|aim| aim.yaw.units());
        let heading=if ctx.locally_owned() { aimed.or(entry_heading) } else { entry_heading.or(aimed) };
        if let Some(heading) = heading {
            ctx.set_yaw(Angle::from_units(heading));
        }
    }
    let size = ctx.character().scale()[0];
    let mut descent_speed = -10.;
    if landing && clip == 15 && let Some(floor) = ctx.character().floor_at(origin) {
        // 819B443A subtracts descending trial velocities until the
        // height in excess of floor+1000 is covered or speed passes -200.
        let mut remaining = origin[1] - floor - 1000.;
        while remaining > 0. && descent_speed >= -200. {
            descent_speed -= 0.75;
            remaining += descent_speed;
        }
    }
    with_state(ctx, |state| {
        state.flight.origin = origin;
        state.flight.heading = ctx.yaw();
        state.flight.rebased = false;
        state.flight.descent_previous = start as f32;
        state.flight.descent_speed = descent_speed;
        state.flight.entry_descent_speed=descent_speed;
        state.flight.peer_anchor=None;
        state.flight.curve_previous=None;
        state.flight.curve_clock=0.;
        state.flight.descent_age = 0.;
        state.flight.descent_fraction = 0.;
        state.flight.approach_velocity = [0.; 3];
        if let Some(charge) = charge {
            let distance_adjust = match charge.slot {
                15 => 700.,
                128 => 1500. * size,
                _ => -200.,
            };
            state.flight.charge_distance = distance.map_or(f32::INFINITY, |distance| distance + distance_adjust);
            state.flight.charge_ticks = distance.map_or(150., |distance| {
                let timed_distance = if charge.slot == 15 { distance + 700. } else { distance };
                (timed_distance / 30.) as u32 as f32 + 30.
            });
            state.flight.charge_fraction = 0.;
            state.flight.charge_position = origin;
        }
    });
    if let Some(source) = source {
        if source.group == 3 && matches!(source.slot, 129 | 130) && clip == 164 && !authoritative_peer {
            let target = if source.arena_target {
                with_state(ctx, |state| state.flight.arena_center)
            } else {
                Target::motion_target(ctx)
            };
            if let Some(target) = target && let Some(floor) = ctx.character().floor_at(origin) {
                let aim = bearing(origin, target);
                let height = target[1] - origin[1];
                // 819B1722 uses 80% of the 3D target distance over ten Vita ticks.
                let distance = Bearing::between_xz((0., 0.), (aim.distance, height)).distance;
                let forward = 0.08 * distance;
                let (sin, cos) = aim.yaw.sin_cos();
                with_state(ctx, |state| {
                    state.flight.approach_velocity = [sin * forward, -(origin[1] - floor).abs() * 0.1, cos * forward];
                });
                ctx.set_yaw(aim.yaw);
            }
        }
        match (source.group, source.slot, clip) {
            (3, 20 | 58, 93) | (3, 92 | 129, 162) | (3, 129 | 130, 164) | (3, 95, 171) => {let _=airborne(ctx,true);},
            (2, 12, 57) | (3, 55, 57) | (3, 20 | 58, 94) | (3, 129 | 130, 196) => {let _=airborne(ctx,false);},
            // 819AE300 selects 158 only after clearing the original aerial mode.
            (_, _, 158) => {let _=airborne(ctx,false);},
            _ => {}
        }
    }
    crate::dynamic_flight::admitted(ctx,clip);

}

pub fn is_airborne(ctx: &MonsterContext<'_>) -> bool {
    ctx.rule_state().move_mode==1
}

fn landing_step(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32, frames: f32) -> Option<bool> {
    let peer=crate::dynamic_flight::peer_step(ctx,clip,frames);
    if peer.is_some_and(|(ready,_,_)|!ready){return Some(false);}
    let frames=peer.map_or(frames,|(_,dt,_)|dt);
    let mut position = ctx.simulation_position();
    let floor = ctx.character().floor_at(position)?;
    if clip == 19 {
        position[1] = floor;
        ctx.set_motion_position(position);
        return if airborne(ctx,false){None}else{Some(false)};
    }
    if !airborne(ctx,true){return Some(false)}
    let (dropped, crossed, age, entry_height,initial_speed) = with_state(ctx, |state| {
        let flight = &mut state.flight;
        flight.descent_fraction += frames.max(0.);
        flight.descent_age += frames.max(0.);
        let mut dropped = 0.;
        while flight.descent_fraction >= 2. {
            flight.descent_fraction -= 2.;
            dropped += flight.descent_speed;
            flight.descent_speed = (flight.descent_speed + 0.75).min(-10.);
        }
        let previous = flight.descent_previous;
        flight.descent_previous = sample;
        let crossed = routes::AIR_DESCENT_GATES.iter().any(|&gate| {
            sample >= gate && (previous < gate || sample < previous)
        });
        (dropped, crossed, flight.descent_age, flight.origin[1],flight.entry_descent_speed)
    });
    if clip == 15 {
        position[1] = if peer.is_some(){
            let ticks=(age*0.5) as u32;
            let ramp_float=((-10.-initial_speed)/0.75).max(0.);
            let whole=ramp_float as u32;
            let ramp=whole+u32::from((whole as f32)<ramp_float);
            let n=ticks.min(ramp) as f32;
            (entry_height+n*initial_speed+0.375*n*(n-1.)-10.*ticks.saturating_sub(ramp) as f32).max(floor)
        }else{(position[1] + dropped).max(floor)};
    } else {
        // 819B461E sets vertical speed once on the change to 11.
        let ticks = (age * 0.5) as u32;
        position[1] = (entry_height + (floor - entry_height) * (ticks.min(30) as f32 / 30.)).max(floor);
    }
    ctx.set_motion_position(position);
    if clip == 15 {
        Some(position[1] < floor + 630. && (crossed || ctx.character().motion_ended()))
    } else {
        Some(age >= routes::AIR_GLIDE_FRAMES)
    }
}

pub fn is_charge(slot: u8) -> bool {
    matches!(slot, 15 | 18 | 27 | 73 | 74 | 128)
}

fn charge_step(ctx: &mut MonsterContext<'_>, frames: f32, source: ai::SourceAction) -> bool {
    if let Some((ready,dt,terminal))=crate::dynamic_flight::peer_step(ctx,17,frames){
        if ready&&dt>0.{
            let position=ctx.simulation_position();
            let (sin,cos)=Angle::from_units(ctx.yaw()).sin_cos();
            with_state(ctx,|s|{
                let flight=&mut s.flight;
                let [x,_,z]=flight.charge_position;
                let delta=(position[0]-x)*sin+(position[2]-z)*cos;
                flight.charge_position=position;
                flight.charge_distance-=delta.max(0.);
                flight.charge_fraction+=dt;
                let ticks=(flight.charge_fraction*0.5) as u16;
                flight.charge_fraction-=f32::from(ticks)*2.;
                let stop_distance=if source.slot==15{0.}else{500.};
                if flight.charge_distance<=stop_distance{flight.charge_ticks=flight.charge_ticks.min(1.);}
                flight.charge_ticks-=f32::from(ticks);
            });
        }
        // The locally observed time/travel keeps takeover state current, but
        // its result never decides a peer's transition. Only actual owner end.
        return terminal==Some(true);
    }
    let slot = source.slot;
    let target = ai::action_aim(ctx, source);
    let position = ctx.simulation_position();
    let yaw = ctx.yaw();
    let (sin, cos) = Angle::from_units(yaw).sin_cos();
    let (ticks, done) = with_state(ctx, |state| {
        let flight = &mut state.flight;
        let [x, _, z] = flight.charge_position;
        let travelled = (position[0] - x) * sin + (position[2] - z) * cos;
        flight.charge_position = position;
        flight.charge_distance -= travelled.max(0.);
        flight.charge_fraction += frames.max(0.);
        let ticks = (flight.charge_fraction * 0.5) as u16;
        flight.charge_fraction -= f32::from(ticks) * 2.;
        let stop_distance = if slot == 15 { 0. } else { 500. };
        if flight.charge_distance <= stop_distance || ctx.locally_owned() && target.is_none() {
            flight.charge_ticks = flight.charge_ticks.min(1.);
        }
        flight.charge_ticks -= f32::from(ticks);
        (ticks, flight.charge_ticks <= 0.)
    });
    if let Some(aim) = target {
        let relative = aim.yaw.units().wrapping_sub(yaw) as i16;
        let per_tick = if slot == 15 { 128 } else { 64 };
        let maximum = ticks.saturating_mul(per_tick).min(i16::MAX as u16) as i16;
        ctx.set_yaw(Angle::from_units(yaw.wrapping_add_signed(relative.clamp(-maximum, maximum))));
    }
    done
}

fn final_flight(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32, frames: f32) -> Option<bool> {
    let peer=crate::dynamic_flight::peer_step(ctx,clip,frames);
    if peer.is_some_and(|(ready,_,_)|!ready){return if clip==164{Some(false)}else{None};}
    let frames=peer.map_or(frames,|(_,dt,_)|dt);
    if matches!(clip,162|164)&&!airborne(ctx,true){return Some(false)}
    if clip == 162 {
        let (origin_height, ticks) = with_state(ctx, |state| {
            let flight = &mut state.flight;
            flight.descent_age += frames.max(0.);
            (flight.origin[1], ((flight.descent_age * 0.5) as u32).min(15) as f32)
        });
        let mut position = ctx.simulation_position();
        position[1] = origin_height + 50. * ticks - (50. / 30.) * ticks * (ticks - 1.);
        ctx.set_motion_position(position);
        return None;
    }
    if clip != 164 || sample < 42. {
        return None;
    }
    let (velocity, elapsed) = with_state(ctx, |state| {
        let flight = &mut state.flight;
        flight.descent_fraction += frames.max(0.);
        let elapsed = (flight.descent_fraction * 0.5) as u32 as f32;
        flight.descent_fraction -= 2. * elapsed;
        (flight.approach_velocity, elapsed)
    });
    if velocity[1] == 0. {
        return None;
    }
    let current=ctx.simulation_position();
    let origin = if peer.is_some(){with_state(ctx,|s|s.flight.peer_anchor.take()).filter(|p|ctx.terrain_blocks_path(current,*p)==Some(false)).unwrap_or(current)}else{current};
    let mut position = core::array::from_fn(|i| origin[i] + elapsed * velocity[i]);
    if ctx.terrain_blocks_path(origin, position) == Some(true) {
        position[0] = origin[0];
        position[2] = origin[2];
    }
    if let Some(floor) = ctx.character().floor_at(position) {
        let grounded = position[1] <= floor;
        position[1] = position[1].max(floor);
        ctx.set_motion_position(position);
        Some(grounded)
    } else {
        None
    }
}

#[inline(never)]
fn airborne(ctx: &mut MonsterContext<'_>, flying: bool) -> bool {
    // GU's real MOVE_MODE is status+442. Native BC8B0 is idempotent by
    // current mode, but may be changed independently of this controller.
    // Never use the last accepted plugin mode as a native receipt.
    let actual=ctx.rule_state().move_mode;
    let requested=u8::from(flying);
    if actual!=requested {
        if actual>1||!ctx.set_flying(flying)||ctx.rule_state().move_mode!=requested{return false}
    }
    with_state(ctx, |state| state.flight.active=flying);
    true
}

fn move_with_floor(ctx: &mut MonsterContext<'_>, position: [f32; 3], height: f32) {
    let current = ctx.simulation_position();
    let mut next = position;
    if ctx.terrain_blocks_path(current, position) == Some(true) {
        next[0] = current[0];
        next[2] = current[2];
    }
    if let Some(y) = ctx.character().floor_at(next) {
        next[1] = y + height;
    } else {
        next[1] = current[1];
    }
    ctx.set_motion_position(next);
}

// Original controller 819BE198/819BE2CE selects these readable Vita motion
// tables from 82C43CC4 (vertical) and 82C43D30 (forward). The installed LMT
// clips 92,93,116 contain no vertical RootTranslation, so they cannot supply
// these displacements. Do not rescale the original authored heights.
const FLIGHT_10_Y: &[(f32, f32)] = &[(0.0, 0.0), (92.0, 0.0), (94.0, 49.0), (110.0, 222.0), (118.0, 235.5), (130.0, 227.0), (150.0, 227.5), (170.0, 230.5), (190.0, 183.5), (206.0, 216.0), (220.0, 210.5), (226.0, 186.0)];
const FLIGHT_11_Y: &[(f32, f32)] = &[(0.0, -20.0), (10.0, -199.0), (20.0, -372.0)];
const FLIGHT_19_Y: &[(f32, f32)] = &[(0.0, 0.0), (74.0, 0.0), (76.0, 26.5), (84.0, 271.0), (92.0, 362.5), (102.0, 449.0), (114.0, 459.0), (136.0, 370.0), (156.0, 243.0), (180.0, 0.0)];
const FLIGHT_10_Z: &[(f32, f32)] = &[(0.0, 0.0), (92.0, 0.0), (94.0, 25.0), (110.0, 71.5), (118.0, 82.0), (150.0, 90.0), (170.0, 108.75), (190.0, 135.5), (206.0, 160.5), (220.0, 161.0), (226.0, 162.0)];
const FLIGHT_19_Z: &[(f32, f32)] = &[(0.0, 0.0), (76.0, 0.0), (92.0, -926.0), (114.0, -1133.0), (136.0, -1556.0), (180.0, -1770.0)];
const FLIGHT_21_Z: &[(f32, f32)] = &[(0.0, 0.0), (66.0, 0.0), (126.0, 1500.0)];
const FLIGHT_22_Z: &[(f32, f32)] = &[(0.0, 0.0), (436.0, 0.0), (476.0, 600.0)];
const FLIGHT_23_Z: &[(f32, f32)] = &[(0.0, 0.0), (66.0, 0.0), (126.0, 3000.0)];
const FLIGHT_25_Z: &[(f32, f32)] = &[(0.0, 0.0), (436.0, 0.0), (476.0, 1200.0)];

fn authored_clock(ctx:&MonsterContext<'_>, sample:f32, frames:f32, gate:f32, seed:f32, post_end:bool, phase:u8, clip:u16)->Option<f32>{
    if sample<gate{return None}
    with_state(ctx,|s|{
        let flight=&mut s.flight;
        let previous=flight.curve_previous.replace(sample);
        if let Some(previous)=previous {
            let measured=(sample-previous).max(0.);
            // Original 819BE2CE advances its own clock even while the last
            // animation pose is held for a floor-checked landing.
            let dt=if post_end&&measured==0.&&ctx.character().motion_ended() {
                frames.max(0.)*crate::motion_speed(ctx,phase,clip)
            } else {measured};
            flight.curve_clock+=dt;
        }else{flight.curve_clock=seed+(sample-gate);}
        Some(flight.curve_clock)
    })
}

fn curve_position(ctx:&mut MonsterContext<'_>,origin:[f32;3],heading:u16,h:f32,z:f32,ground_relative:bool)->Option<f32>{
    let (sin,cos)=Angle::from_units(heading).sin_cos();
    let current=ctx.simulation_position();
    let next_xz=[origin[0]+sin*z,current[1],origin[2]+cos*z];
    let mut next=next_xz;
    if ctx.terrain_blocks_path(current,next_xz)==Some(true){next[0]=current[0];next[2]=current[2];}
    let floor=surface(ctx,next)?;
    let asked=if ground_relative{floor+h}else{origin[1]+h};
    next[1]=asked.max(floor);
    ctx.set_motion_position(next);
    Some(asked-floor)
}

// Original tables 21/23 and 22/25 have no vertical channel. Add only
// the sampled source forward delta to the actual pose, retaining LMT travel
// and current native height rather than overwriting the full position.
fn forward_curve(ctx:&mut MonsterContext<'_>,sample:f32,points:&[(f32,f32)]){
    let previous=with_state(ctx,|s|s.flight.curve_previous.replace(sample));
    let Some(previous)=previous else{return;};
    if sample<=previous{return;}
    let delta=curve_sample(points,sample)-curve_sample(points,previous);
    if delta==0.{return;}
    let (sin,cos)=Angle::from_units(ctx.yaw()).sin_cos();
    let current=ctx.simulation_position();
    let next=[current[0]+sin*delta,current[1],current[2]+cos*delta];
    if ctx.terrain_blocks_path(current,next)!=Some(true){ctx.set_motion_position(next);}
}

pub fn update(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32, frames: f32) -> Option<bool> {
    if !sample.is_finite() {
        return None;
    }
    let source = with_state(ctx, |state| state.source);
    if matches!(clip, 11 | 15 | 19)
        && source.is_some_and(|source| source.group == 2 && source.slot == 1)
    {
        return landing_step(ctx, clip, sample, frames);
    }
    if let Some(source) = source.filter(|source| source.group == 3 && is_charge(source.slot)) {
        if clip == 17 {
            return Some(charge_step(ctx, frames, source));
        }
        if source.slot == 74 && clip == 121 && ctx.character().motion_ended() {
            let turned = with_state(ctx, |state| core::mem::replace(&mut state.flight.rebased, true));
            if !turned {
                ctx.set_yaw(Angle::from_units(ctx.yaw().wrapping_add(0x8000)));
            }
        }
    }
    if source.is_some_and(|source| source.group == 3 && matches!(source.slot, 129 | 130))
        && matches!(clip, 162 | 164)
    {
        return final_flight(ctx, clip, sample, frames);
    }
    let (flight, phase) = with_state(ctx, |state| (state.flight, state.phase));
    let (sin, cos) = Angle::from_units(flight.heading).sin_cos();
    match clip {
        // This identifies the original 819AC4EE shooter or its trap
        // entry, not every action which happens to reuse the same clip.
        52 if source.is_some_and(|s| routes::action_shell52(phase, s.group, s.slot, s.bearing)) => {
            let (height_curve, distance_curve) = if phase >= 6 {
                (routes::FLIGHT_24_Y, routes::FLIGHT_24_Z)
            } else {
                (routes::FLIGHT_8_Y, routes::FLIGHT_8_Z)
            };
            let height = curve_sample(height_curve, sample);
            let distance = curve_sample(distance_curve, sample);
            if sample < 76. { return Some(false); }
            let [x, y, z] = flight.origin;
            // Capture the converted motion first; the native ground query
            // must accept contact before the original 52 -> 57 handoff.
            let at_end = sample >= height_curve[height_curve.len() - 1].0;
            let current = ctx.simulation_position();
            let mut next = [x + sin * distance, y, z + cos * distance];
            if ctx.terrain_blocks_path(current, next) == Some(true) {
                next[0] = current[0];
                next[2] = current[2];
            }
            let floor = ctx.character().floor_at(next).filter(|h| h.is_finite());
            if !at_end&&!airborne(ctx,true){return Some(false)}
            if let Some(floor) = floor {
                next[1] = floor + height;
                ctx.set_motion_position(next);
            }
            let grounded = at_end && floor.is_some();
            if grounded{return Some(airborne(ctx,false))}
            let _=airborne(ctx,true);
            return Some(false);
        }
        52 => {
            if !airborne(ctx,(76. ..180.).contains(&sample)){return Some(false)}
            let (height, distance) = hop_sample(sample);
            if sample > 74. {
                let [x, y, z] = flight.origin;
                move_with_floor(ctx, [x + sin * distance, y, z + cos * distance], height);
            }
        }
        // 819AD910 moves toward the tower centre from frame 90 to 150.
        // Both arena variants use the floor-checked center for their map.
        190 => {
            if !airborne(ctx,sample>=150.){return Some(false)}
            if sample >= 90. && let Some(center) = flight.arena_center {
                let t = ((sample - 90.) / 60.).min(1.);
                let next = core::array::from_fn(|i| flight.origin[i] + t * (center[i] - flight.origin[i]));
                move_with_floor(ctx, next, 0.);
            }
        }
        // Vita 819AC6EA's 4:8 flinch begins clip 77 and caps the
        // descent at 50 world units per 30 Hz tick. GU owns the floor.
        77 => {
            let mut position = ctx.simulation_position();
            let probe = [position[0], position[1] + 120., position[2]];
            if let Some(floor) = ctx.character().floor_at(probe).filter(|floor| floor.is_finite()) {
                let target_y = flight.origin[1] - 25. * sample;
                let grounded = target_y <= floor;
                position[1] = target_y.max(floor);
                if !airborne(ctx,!grounded){return Some(false)}
                ctx.set_motion_position(position);
                if grounded && sample >= 1. {
                    forge::log::prelude::info!("23605 R6 landing clip 77 sample={sample:.1}, y={floor:.1}");
                    return Some(true);
                }
            }
        }
        // Source 819B04D6 / 819ADF00 select index10 for 92, initialized
        // at 92, enabled at F94, then descend through index11 on 93.
        92 if source.is_some_and(|s|s.group==3&&matches!(s.slot,20|58)) => {
            if sample>=94.&&!airborne(ctx,true){return Some(false)}
            if let Some(clock)=authored_clock(ctx,sample,frames,94.,92.,false,phase,clip){
                let _=curve_position(ctx,flight.origin,flight.heading,curve_sample(FLIGHT_10_Y,clock),curve_sample(FLIGHT_10_Z,clock),true);
            }
        }
        93 if source.is_some_and(|s|s.group==3&&matches!(s.slot,20|58)) => {
            if !airborne(ctx,true){return Some(false)}
            if let Some(clock)=authored_clock(ctx,sample,frames,0.,0.,true,phase,clip){
                let fall=curve_sample(FLIGHT_11_Y,clock)-FLIGHT_11_Y[0].1;
                let ground=curve_position(ctx,flight.origin,flight.heading,fall,0.,false);
                if ground.is_some_and(|h|h<=0.){
                    return Some(airborne(ctx,false));
                }
            }
            return Some(false);
        }
        // 819B248C selects index19, seed70 from 819BE1FC; 819B1E8C
        // enables at actual F36 and 819B1EB6..ED6 requires controller end
        // AND ground before 57. M116 has only 135 samples, so the source
        // clock continues after the terminal pose rather than cutting flight.
        116 if source.is_some_and(|s|s.group==3&&s.slot==55) => {
            if sample>=36.&&!airborne(ctx,true){return Some(false)}
            let Some(clock)=authored_clock(ctx,sample,frames,36.,70.,true,phase,clip)else{return Some(false);};
            let h=curve_sample(FLIGHT_19_Y,clock);
            let z=curve_sample(FLIGHT_19_Z,clock);
            let landed=curve_position(ctx,flight.origin,flight.heading,h,z,true).is_some_and(|h|h<=0.);
            let done=clock>FLIGHT_19_Y.last().unwrap().0&&landed;
            return Some(done&&airborne(ctx,false));
        }
        // 819AE140..218 sets the aerial mode during 66..132 and after
        // 400. M101 has an authored native root Y rising >1700 after 400;
        // leaving movement mode grounded suppresses that original height.
        101 => {
            if !airborne(ctx,(66. ..132.).contains(&sample)||sample>=400.){return Some(false)}
            if let Some(s)=source.filter(|s|s.group==3){
                match s.slot{
                    65=>forward_curve(ctx,sample,FLIGHT_21_Z),
                    76=>forward_curve(ctx,sample,FLIGHT_23_Z),
                    _=>{},
                }
            }
        }
        173 if source.is_some_and(|source| source.group == 3 && source.slot == 95)
            && ctx.character().motion_ended() => {if !airborne(ctx,false){return Some(false)}},
        78 | 82 => {if !airborne(ctx,false){return Some(false)}},
        // Vita 819B1A4A respawns relative to the tower center on the first
        // sample of 191 and ends its flying flag at authored sample 40.
        191 => {
            if !airborne(ctx,sample<40.){return Some(false)}
            if !flight.rebased {
                if let Some([x, y, z]) = flight.arena_center {
                    move_with_floor(ctx, [x + 200., y, z - 1000.], 0.);
                    ctx.set_yaw(Angle::from_units(0xf000));
                }
                with_state(ctx, |state| state.flight.rebased = true);
            }
        }
        // 819ADB64..E4 sets aerial mode 104..476. Its index22/25
        // controller owns forward displacement only: do not pin root Y to
        // the floor from 436 when the native LMT still has ~789 height.
        100 => {
            if !airborne(ctx,(104. ..476.).contains(&sample)){return Some(false)}
            if let Some(s)=source.filter(|s|s.group==3){
                match s.slot{
                    54=>forward_curve(ctx,sample,FLIGHT_22_Z),
                    79=>forward_curve(ctx,sample,FLIGHT_25_Z),
                    _=>{},
                }
            }
        }
        _ => {},
    }
    None
}

pub fn end(ctx: &mut MonsterContext<'_>) {
    // Native movement belonging to a different controller is not ours. Retry
    // only a previously accepted plugin-owned airborne state at real exit.
    if with_state(ctx,|s|s.flight.active){let _=airborne(ctx,false);}
}





// Summit collision queries can miss when sampled below the platform or above the ceiling.
pub fn surface(ctx:&MonsterContext<'_>,[x,y,z]:[f32;3])->Option<f32>{
    let center=with_state(ctx,|s|s.flight.arena_center);
    let reference=center.map_or(y, |p|p[1]);
    let floor=|height|ctx.character().floor_at([x,height,z]).filter(|v|v.is_finite()
        && (center.is_none() || (*v-reference).abs()<500.));
    floor(reference+200.).or_else(||floor(y+500.)).or_else(||{
        let [cx,cy,cz]=center?;
        // Only the inner flat zone of this quest, never the twelve outside pieces.
        (cx==10000. && cz==10000. && (x-cx)*(x-cx)+(z-cz)*(z-cz)<=2800.*2800.).then_some(cy)
    })
}

impl Flight{
    pub(super) fn authored_origin(&self)->([f32;3],u16){(self.origin,self.heading)}
    pub(super) fn apply_authored_origin(&mut self,origin:[f32;3],heading:u16){self.origin=origin;self.heading=heading;}
}

pub(super) fn dynamic_mode(ctx:&MonsterContext<'_>,clip:u16)->Option<u8>{
    use crate::dynamic_flight::*;
    let source=with_state(ctx,|s|s.source)?;
    match (source.group,source.slot,clip){
        (3,s,17) if is_charge(s)=>Some(CHARGE),
        (2,1,15)=>Some(LAND15),(2,1,11)=>Some(LAND11),
        (3,129|130,162)=>Some(FINAL162),(3,129|130,164)=>Some(FINAL164),
        _=>None
    }
}
impl Flight{
    pub(super) fn dynamic_motion(&self,mode:u8,pose:[f32;3],yaw:u16)->crate::dynamic_flight::Motion{
        use crate::dynamic_flight::*;
        let (data,extra)=match mode{
            CHARGE=>([self.charge_distance,self.charge_ticks,self.charge_fraction],self.charge_position),
            LAND15|LAND11=>([self.descent_speed,self.descent_age,self.descent_fraction],[self.entry_descent_speed,self.descent_previous,0.]),
            FINAL162|FINAL164=>([0.,self.descent_age,self.descent_fraction],self.approach_velocity),
            _=>([0.;3],[0.;3])
        };
        Motion{origin:self.origin,heading:self.heading,pose,yaw,data,extra}
    }
    pub(super) fn apply_dynamic(&mut self,mode:u8,m:crate::dynamic_flight::Motion,local_pose:[f32;3],rebase:bool){
        use crate::dynamic_flight::*;
        self.origin=m.origin;self.heading=m.heading;
        match mode{
            CHARGE=>{self.charge_distance=m.data[0];self.charge_ticks=m.data[1];self.charge_fraction=m.data[2];self.charge_position=local_pose;}
            LAND15|LAND11=>{self.descent_speed=m.data[0];self.descent_age=m.data[1];self.descent_fraction=m.data[2];self.entry_descent_speed=m.extra[0];self.descent_previous=m.extra[1];}
            FINAL162|FINAL164=>{self.descent_age=m.data[1];self.descent_fraction=m.data[2];self.approach_velocity=m.extra;self.peer_anchor=(mode==FINAL164&&rebase&&m.extra[1]!=0.).then_some(m.pose);}
            _=>{}
        }
    }
}
