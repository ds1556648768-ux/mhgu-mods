//! MH4U Dalamadur and Shah Dalamadur. One Forge entry, two independent encounters.
#![no_std]
extern crate alloc;

mod common;
mod dalamadur;
mod shah;

#[allow(dead_code)]
#[path = "../target/assets/bindings.rs"]
mod port;

use mhgu_sdk::monster::{self, context::MonsterContext};

/// Only the four actors below register these callbacks. Both halves share
/// their own pair even when the rear is created first, or ownership changes.
fn pair(ctx: &MonsterContext<'_>) -> &'static common::Pair {
    match ctx.kind() {
        port::SPECIES_BODY | port::SPECIES_TAIL => &dalamadur::PAIR,
        port::SPECIES_SHAH | port::SPECIES_SHAH_TAIL => &shah::PAIR,
        _ => unreachable!(),
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn start() {
    monster::when_ready(bind);
}

extern "C" fn bind() {
    dalamadur::bind();
    shah::bind();
}
