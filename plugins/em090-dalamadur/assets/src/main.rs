//! Both species use the same emitter geometry and parent joint convention.
//! Their HDE and EFL indices remain local to each actor.
mod common;
mod dalamadur;
mod intro;
mod shah;

fn main() -> anyhow::Result<()> {
    mh4u_monster_port::run_entities(|role| match role {
        "body" => Ok(dalamadur::body()),
        "tail" => Ok(common::tail([3, 10])),
        "shah" => Ok(shah::body()),
        "shah_tail" => Ok(common::tail([9, 3])),
        _ => anyhow::bail!("unexpected actor {role}"),
    })
}
