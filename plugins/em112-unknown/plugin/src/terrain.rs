//! The original summit type-13, common-model-74 fallback, not the floor/type-8 branch.
use mhgu_sdk::{
    monster::context::MonsterContext,
    particle::{Anchor, Bank},
    scene::Scene,
};

pub static BANK: Bank = Bank::new(c"effect\\frontier_23605_terrain\\particles", &[0, 0, 1, 0, 1, 0, 5, 0]);

pub(super) fn active(ctx: &MonsterContext<'_>) -> bool {
    ctx.health().0 > 0 && crate::battle_visible(ctx) && ctx.rule_state().area == 1
        && matches!(Scene::current(), Some(Scene::Quest(q))
            if q.number()==11023605 && q.map_id().get()==72 && q.area()==1)
}

#[derive(Clone, Copy)]
struct Call { joint: u16, category: u8, factor: f32, ownerless: bool }

include!("../../release/terrain_calls.rs");

pub(super) fn marker(ctx: &MonsterContext<'_>, clip: u16, stamp: u32) {
    let rows = calls(clip, stamp);
    if rows.is_empty() || !active(ctx) || ctx.character().packed_motion() & 0xff != clip {
        return;
    }
    emit_calls(ctx, rows);
}

#[derive(Clone,Copy)]
struct PeriodicRule {clip:u16,start:f32,end:f32,modulus:u16,rows:&'static [Call]}
include!("../../release/terrain_periodic.rs");

pub(super) fn periodic(ctx:&MonsterContext<'_>,clip:u16) {
    if !active(ctx) {return;}
    let character=ctx.character();
    if character.packed_motion()&0xff!=clip {return;}
    let frame=character.motion_frame();
    if frame.ended || !frame.blend.is_finite() || frame.blend>0. {return;}
    let Some(rule)=PERIODIC.iter().find(|r|r.clip==clip && frame.frame>=r.start && frame.frame<r.end) else{return;};
    let Some((identity,phase))=mhfz_sdk::effects::camera_relative::source_clock() else{return;};
    if phase%rule.modulus!=0 {return;}
    if !crate::with_state(ctx, |state| {
        if state.last_terrain_tick==Some(identity){false}
        else{state.last_terrain_tick=Some(identity);true}
    }) {return;}
    emit_calls(ctx,rule.rows);
    forge::log::prelude::info!("23605 R38 periodic terrain clip={clip} logical={identity} phase={phase}");
}

fn emit_calls(ctx:&MonsterContext<'_>,rows:&[Call]) {
    let character = ctx.character();
    let owner = ctx.simulation_position();
    let Some(ground) = character.floor_at(owner).filter(|y| y.is_finite()) else { return; };
    let size = character.scale()[0];
    for &Call { joint, category, factor, ownerless } in rows {
        let Some([x, _, z]) = character.joint_position(joint) else { continue; };
        let scale = size * factor;
        if !(x.is_finite() && z.is_finite() && scale.is_finite() && scale > 0.) {
            continue;
        }
        // M157's two point calls explicitly replace joint Y with the actor's
        // cached ground height and have no parent. The Black Rathian category
        // calls also start from cached ground height (GU native floor query).
        let baseline = if ownerless {
            ground
        } else {
            // 81F968CC uses the preprobe 8170469E output, not raw joint Y.
            // Keep the original finite interval using the GU native floor
            // probe as the shared bridge for this already ported st124 map.
            let Some(near) = character.floor_at([x, ground, z]).filter(|y| y.is_finite()) else { continue; };
            if near > ground - 50. && near <= ground + 150. { near } else { ground }
        };
        let Some(floor) = character.floor_at([x, baseline, z]).filter(|y| y.is_finite()) else { continue; };
        // 81F968CC / 81F98D34: direct ground contact is consumed by type 8;
        // st124's terrain kind 15 does not enter the 10/14 overrides. Keep
        // unsupported/missing probes separate from a measured negative branch.
        if floor >= baseline - 18. {
            if category == 7 {
                let source = if ownerless { crate::terrain_type8::Provenance::OwnerlessPoint }
                    else { crate::terrain_type8::Provenance::RegularJoint };
                crate::terrain_type8::ground(ctx, x, z, ground, floor, source, factor, size);
            }
            continue;
        }
        let (route, lifetime) = match category {
            3 => (0,21.),
            7 => (1,26.),
            _ => continue,
        };
        let yaw = if ownerless { 0 } else { ctx.yaw() };
        crate::particle::terrain(&BANK, route, lifetime, Anchor::ScaledWorld {
            position: [x, baseline, z], angles: [0, yaw, 0], scale,
        });
    }
}
