"""Build an isolated ARM32 consumer and compare GU character APIs with their legacy shims."""
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile

from unicorn.arm_const import UC_ARM_REG_SP

from gu_replay import Game, MANAGER

RUNTIME = Path(__file__).resolve().parents[1]
ROOT = RUNTIME.parents[1]

# The SDK is linked into each consumer. Build against this checkout, independent of packaged NROs.
PROBE = r'''#![no_std]
#![allow(deprecated)]

use mhgu_sdk::{
    character::Character,
    combat::collision::hurt::HurtScene,
    equipment_effect::part_fx,
    hunter::Hunter,
    monster::context::MonsterContext,
    sound::Bank,
    weapon::style::{action, hunter, movement, particle, sound},
};

#[forge::entry]
fn start() {}

// Report the failed expression to Python instead of entering the guest panic handler.
macro_rules! check {
    ($expr:expr) => { if !($expr) { return line!(); } };
}

#[unsafe(no_mangle)]
pub extern "C" fn monster(actor: u32, area: u8, active: bool, ended: bool) -> u32 {
    let Some(mut ctx) = (unsafe { MonsterContext::from_raw(actor) }) else { return line!() };
    let c = ctx.character();
    check!(c.actor_address() == actor && c.class_name() == Some("uEnemy"));
    check!(ctx.class_name() == c.class_name() && ctx.area() == c.area());
    check!(c.area() == area && ctx.in_active_area() == active);
    check!(ctx.position() == c.position() && c.position() == [10., 20., 30.]);
    check!(ctx.simulation_position() == [1., 2., 3.] && ctx.yaw() == 0x4000);
    // Simulation yaw 0x4000 (+90 deg) rotates local [0, 2, 3] to [+3, +2, 0], distinct from model_yaw 0x8000.
    let offset = ctx.world_offset([0., 2., 3.]);
    check!(
        (offset[0] - 13.).abs() < 1e-4
            && (offset[1] - 22.).abs() < 1e-4
            && (offset[2] - 30.).abs() < 1e-4
            && c.model_yaw() == 0x8000
    );
    check!(ctx.scale() == c.scale() && c.scale() == [2., 3., 4.]);
    check!(ctx.motion_sample() == c.motion_sample() && c.motion_sample() == 12.5);
    check!(ctx.motion_ended() == c.motion_ended() && c.motion_ended() == ended);
    check!(ctx.has_model() == c.has_model() && !c.has_model());
    check!(!c.draw_group_visible(511) && !c.draw_group_visible(512));
    unsafe { c.set_draw_group_visible(511, true); c.set_draw_group_visible(512, true); }
    check!(c.draw_group_visible(511) && !c.draw_group_visible(512));
    ctx.set_draw_group_visible(511, false);
    check!(!ctx.character().draw_group_visible(511));
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn player(actor: u32, visible: bool, alive: bool) -> u32 {
    let Some(h) = (unsafe { Hunter::from_raw(actor) }) else { return line!() };
    let c = h.character();
    check!(c.actor_address() == actor && h.actor_address() == actor);
    check!(h.target_yaw() == 0x2000 && c.model_yaw() == 0);
    check!(h.current_action() == (16, 0x8101));
    unsafe {
        check!(Character::from_raw(0).is_none() && Hunter::from_raw(0).is_none());
        check!(h.is_quest() && hunter::is_quest(actor));
        check!(h.is_alive() == alive && hunter::is_alive(actor) == alive);
        check!(h.area() == hunter::area(actor) && h.in_displayed_area() == visible);
        check!(hunter::in_displayed_area(actor) == visible);
        check!(h.equipped_weapon() == Some(5) && hunter::equipped_weapon(actor) == Some(5));
        check!(h.is_female() && hunter::is_female(actor));
        check!(movement::position(actor) == c.position() && c.position() == [4., 5., 6.]);
        check!(movement::scene_frames(actor) == c.scene_frames() && c.scene_frames() == 0.5);
        check!(action::packed_motion(actor) == c.packed_motion() && c.packed_motion() == 0x1234);
        let frame = c.motion_frame();
        check!(action::MotionFrame::sample(actor) == frame && !frame.ended);
        check!([frame.frame, frame.next, frame.end, frame.restart, frame.blend] == [5., 6., 20., 2., 3.]);
        let offset = [1., 2., 3.];
        check!(h.world_offset(offset) == particle::world_offset(actor, offset));
        check!(h.world_offset(offset) == ([5., 7., 9.], 0));
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn joints(actor: u32, joint: u32, direct: u32, parent: u32) -> u32 {
    let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else { return line!() };
    let c = ctx.character();
    let id = joint as u16;
    let mapped = (direct != 0).then_some([7., 8., 9.]);
    let raw = (direct != 0).then_some([1., 2., 3.]);
    check!(c.has_model() == (parent != 0) && c.has_model() == ctx.has_model());
    check!(c.particle_parent().unwrap_or(0) == parent);
    check!(c.joint_position(id) == mapped && ctx.joint_position(id) == mapped);
    let m = c.joint_transform(id);
    check!(ctx.joint_transform(id) == m && m.map(|m| [m[12], m[13], m[14]]) == mapped);
    check!(c.direct_joint_matrix_addr(joint).unwrap_or(0) == direct);
    check!(c.direct_joint_position(joint) == raw);
    check!(c.direct_joint_transform(joint).map(|m| [m[12], m[13], m[14]]) == raw);
    unsafe {
        check!(particle::parent(actor) == c.particle_parent());
        check!(particle::joint_matrix(actor, joint) == c.direct_joint_matrix_addr(joint));
        check!(particle::joint_position(actor, joint) == raw);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn part(actor: u32, parent: u32, ready: bool) -> u32 {
    unsafe {
        let Some(h) = Hunter::from_raw(actor) else { return line!() };
        check!(h.weapon_parent().unwrap_or(0) == parent);
        check!(particle::weapon_parent(actor) == h.weapon_parent());
        let pose = h.weapon_joint_pose(254);
        check!(particle::weapon_joint_pose(actor, 254) == pose);
        check!(pose.map(|m| [m[12], m[13], m[14]]) == ready.then_some([1., 2., 3.]));
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn terrain(actor: u32, hit: bool, shallow: bool) -> u32 {
    let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else { return line!() };
    let c = ctx.character();
    let p = [12., 34., 56.];
    let floor = hit.then_some(80.);
    check!(ctx.floor_at(p) == floor && c.floor_at(p) == floor);
    let normal = c.ground_heights(p);
    let deep = c.ground_heights_with_tolerance(p, 2.);
    check!(normal == hit.then_some((80., None)));
    check!(deep == hit.then_some((80., shallow.then_some(78.))));
    unsafe {
        check!(particle::ground_heights(actor, p) == normal);
        check!(particle::ground_heights_with_tolerance(actor, p, 2.) == deep);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn unequipped(actor: u32) -> u32 {
    let Some(h) = (unsafe { Hunter::from_raw(actor) }) else { return line!() };
    unsafe {
        check!(h.equipped_weapon().is_none());
        check!(!h.has_skill(0x4000_0000) && !h.has_food_skill(0x4000_0000) && h.evasion_level() == 0);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hurt_joints(player: u32, joint: u16, valid: bool) -> u32 {
    let Some(scene) = (unsafe { HurtScene::from_raw(player) }) else { return line!() };
    check!(scene.hunter().actor_address() == player && scene.area() == scene.hunter().area());
    let Some(monster) = scene.monster_at(0) else { return line!() };
    check!(monster.character().position() == [10., 20., 30.]);
    check!(monster.joint_position(joint) == valid.then_some([7., 8., 9.]));
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn part_fx_probe(actor: u32, srqr: u32) -> u32 {
    unsafe {
        check!(!part_fx::get_draw_group(actor, 200));
        part_fx::set_draw_group(actor, 200, true);
        check!(part_fx::get_draw_group(actor, 200));
        part_fx::set_draw_group(actor, 200, false);
        check!(!part_fx::get_draw_group(actor, 200));
        part_fx::play_srqr_cue(actor, srqr, 1);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn audio(player: u32, enemy: u32) -> u32 {
    static BANK: Bank = Bank::new(c"test_bank");
    let Some(h) = (unsafe { Hunter::from_raw(player) }) else { return line!() };
    let Some(ctx) = (unsafe { MonsterContext::from_raw(enemy) }) else { return line!() };
    let legacy: &sound::Bank = &BANK;
    let at = [13., 17., 19.];
    unsafe { legacy.play(player, 1); legacy.play_at(player, 2, at); }
    BANK.play_hunter(h, 1);
    BANK.play_hunter_at(h, 2, at);
    legacy.play_monster_at(&ctx, 3, ctx.position());
    legacy.play_monster_at(&ctx, 4, at);
    BANK.play_monster(&ctx, 3);
    BANK.play_monster_at(&ctx, 4, at);
    0
}
'''


def build(directory):
    for name in (".cargo", "link", "rust-toolchain.toml", "armv7a-none-eabi.json", "build.rs"):
        (directory / name).symlink_to(RUNTIME / name)
    shutil.copyfile(RUNTIME / "Cargo.lock", directory / "Cargo.lock")
    (directory / "Cargo.toml").write_text(f"""
[package]
name = "character-probe"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]
path = "probe.rs"

[dependencies]
mhgu-sdk = {{ path = "{(ROOT / 'crates/mhgu-sdk').as_posix()}" }}
mhgu-forge = "1.5.0"
""")
    (directory / "probe.rs").write_text(PROBE)
    subprocess.run(["cargo", "forge", "build", "--release"], cwd=directory, check=True,
                   env={**os.environ, "CARGO_NET_OFFLINE": "true"})
    return directory / "character_probe.nro"


def callback(game, fn):
    addr = game.alloc(4)
    game.stub(addr, fn)
    return addr


def verify_joints(g, check, enemy, player):
    check("joints", enemy, 254, 0, 0)
    check("part", player, 0, False)
    mapping, bones = g.alloc(256), g.alloc(320)
    g.cpu.mem_write(mapping, bytes([255]) * 256)
    g.cpu.mem_write(mapping + 254, b"\x01")
    matrix = bones + 160 + 16
    g.cpu.mem_write(matrix + 48, struct.pack("<3f", 1., 2., 3.))
    # A virtual override must never change direct C1628 lookups, including the weapon part.
    override = g.alloc(64)
    g.cpu.mem_write(override + 48, struct.pack("<3f", 7., 8., 9.))

    def mapped(actor, joint, *_):
        assert (actor, joint) == (enemy, 254)
        return override

    weapon = g.alloc(4976)
    g.put(player + 9120, weapon)
    g.put(weapon + 48, player)
    g.put(weapon, g.get(enemy))
    g.put(g.get(enemy) + 208, callback(g, mapped))
    g.put(g.get(enemy) + 304, 0x6BE88)
    for actor in (enemy, weapon):
        g.put(actor + 1176, mapping)
        if actor == enemy:
            check("joints", actor, 254, 0, 0)
        g.put(actor + 1172, bones)
    check("part", player, weapon + 4048, False)
    model = g.alloc(128)
    g.put(weapon + 240, model)
    check("part", player, weapon + 4048, True)
    g.put(weapon + 48, enemy)
    check("part", player, weapon + 4048, False)
    g.put(enemy + 240, model)
    assert g.run(0xC1628, enemy, 254) == matrix
    check("joints", enemy, 254, matrix, enemy + 4048)
    for joint in (23, 255, 0xFFFFFFFF):
        assert g.run(0xC1628, enemy, joint) == enemy + 176
        check("joints", enemy, joint, 0, enemy + 4048)


def verify_terrain(g, check, enemy):
    g.put(0x21270E0, 0)
    check("terrain", enemy, False, False)
    manager = g.alloc(128)
    g.put(0x21270E0, manager)
    g.put(enemy + 4180, 3)
    calls = []

    def mask(actor, mode, *_):
        assert (actor, mode) == (enemy, 1)
        calls.append(172)
        return 0x40

    def flags(actor, *_):
        assert actor == enemy
        calls.append(168)
        return 0x200

    def query(owner, begin, end, area):
        assert (owner, area) == (manager, 3)
        assert begin == end and struct.unpack("<4f", g.cpu.mem_read(begin, 16)) == (12., 34., 56., 0.)
        sp = g.cpu.reg_read(UC_ARM_REG_SP)
        floor, hit, mask, extra, flags = struct.unpack("<5I", g.cpu.mem_read(sp, 20))
        assert (mask, extra, flags) == (0x40, 0, 0x200)
        calls.append("query")
        if surface is None:
            return 0
        g.cpu.mem_write(floor, struct.pack("<f", 80.))
        g.cpu.mem_write(hit + 20, struct.pack("<f", surface))
        return 1

    # Keep GU 18192C, intercept only the lower-level collision search after both virtual calls.
    g.put(g.get(enemy) + 172, callback(g, mask))
    g.put(g.get(enemy) + 168, callback(g, flags))
    g.stub(0x1819B8, query)
    for surface in (None, -100000., 77.5, 78.):
        calls.clear()
        check("terrain", enemy, surface is not None, surface == 78.)
        assert calls == [172, 168, "query"] * 6, calls


def verify_audio(g, check, player, enemy):
    engine, resource = g.alloc(256 + 64 * 36), g.alloc(128)
    manager, table = g.alloc(128), g.alloc(64)
    g.put(0x2126A64, manager)
    g.put(manager, table)
    g.put(player + 4180, 3)
    g.put(enemy + 4180, 3)
    loads = [0]

    def load(owner, kind, path, mode):
        assert (owner, kind, g.string(path), mode) == (manager, 0x2125BEC, "test_bank", 1)
        loads[0] += 1
        return resource

    g.put(table + 48, callback(g, load))
    g.stub(0xB68280, lambda bank, cue, *_: int(bank == resource and cue in range(4097, 4101)))
    g.stub(0x887648, lambda *_: 0)
    # No audio engine yet: must not trigger synchronous resource loading or queue writes.
    g.put(0x1896F5C, 0)
    check("audio", player, enemy)
    check("part_fx_probe", player, resource)
    assert loads[0] == 0
    g.put(0x1896F5C, engine)
    # Let 4EEAA4 filter owners with 4DF890 and copy the coordinates into real queue rows.
    queue = engine + 236
    check("audio", player, enemy)
    assert loads[0] == 1 and not g.get(queue)  # Pending resource.
    g.put(resource + 80, 1)
    at = (13., 17., 19.)
    hunter = [(7, player, 1, (4., 5., 6.)), (7, player, 2, at)] * 2
    monster = [(8, enemy, 3, (10., 20., 30.)), (8, enemy, 4, at)] * 2
    for player_area, enemy_area, rows in ((3, 3, hunter + monster), (3, 4, hunter),
                                         (4, 255, monster), (4, 4, [])):
        g.cpu.mem_write(queue, bytes(64 * 36))
        g.put(player + 4180, player_area)
        g.put(enemy + 4180, enemy_area)
        check("audio", player, enemy)
        for index, (group, actor, cue, position) in enumerate(rows):
            row = queue + index * 36
            assert bytes(g.cpu.mem_read(row, 4)) == bytes([1, 0, group, 1])
            assert struct.unpack("<3f", g.cpu.mem_read(row + 4, 12)) == position
            assert (g.get(row + 16), g.get(row + 20), g.get(row + 28), g.get(row + 32)) == (
                4096 + cue, actor, actor, resource)
        assert not g.get(queue + len(rows) * 36)
    # Verify equipment_effect::part_fx::play_srqr_cue shared path (zero resource and live group 7).
    g.put(player + 4180, 3)
    g.cpu.mem_write(queue, bytes(64 * 36))
    check("part_fx_probe", player, 0)
    assert not g.get(queue)
    check("part_fx_probe", player, resource)
    assert bytes(g.cpu.mem_read(queue, 4)) == bytes([1, 0, 7, 1])
    assert struct.unpack("<3f", g.cpu.mem_read(queue + 4, 12)) == (4., 5., 6.)
    assert (g.get(queue + 16), g.get(queue + 20), g.get(queue + 28), g.get(queue + 32)) == (
        4097, player, player, resource)
    assert not g.get(queue + 36)


def verify_hurt_joints(g, check, enemy, status, player):
    roster = g.alloc(128)
    g.put(0x1851FE0, roster)
    g.put(roster + 28, enemy)
    g.cpu.mem_write(enemy + 46585, b"\x01")
    g.cpu.mem_write(enemy + 30290, b"\x01")
    g.put(enemy + 4180, 3)
    g.put(player + 4180, 3)
    g.cpu.mem_write(status + 416, b"\x01")
    g.put(status + 880, 100)
    g.stub(0x7E11C, lambda *_: 0)
    finite, bad = g.alloc(64), g.alloc(64)
    g.cpu.mem_write(finite + 48, struct.pack("<3f", 7., 8., 9.))
    g.cpu.mem_write(bad + 48, struct.pack("<3f", float("nan"), 8., 9.))
    calls = []

    def virtual_lookup(actor, joint, *_):
        calls.append((actor, joint))
        if joint == 998:
            return bad
        return finite if joint in (255, 999) else 0

    g.put(g.get(enemy) + 208, callback(g, virtual_lookup))
    check("hurt_joints", player, 255, True)
    check("hurt_joints", player, 999, True)
    check("hurt_joints", player, 998, False)
    check("hurt_joints", player, 1000, False)
    assert calls == [(enemy, 255), (enemy, 999), (enemy, 998)], calls


def replay(path):
    g = Game((ROOT / "mhgu/main.elf").read_bytes())
    exports = g.load(path, 0x6000000)
    for name in ("forge_onLoad", "forge_onInit"):
        g.run(exports[name], MANAGER)

    def check(name, *args):
        line = g.run(exports[name], *args)
        assert not line, (name, args, line, PROBE.splitlines()[line - 1])

    scene, enemy, status, player = g.alloc(256), g.alloc(49152), g.alloc(24576), g.alloc(16384)
    g.put(0x188CA48, scene)
    g.put(scene + 28, 5)
    g.cpu.mem_write(scene + 73, b"\x03")
    g.put(enemy + 5160, status)
    g.cpu.mem_write(status + 64, struct.pack("<3f", 1., 2., 3.))
    g.put(status + 84, 0x4000)
    g.cpu.mem_write(enemy + 64, struct.pack("<3f", 10., 20., 30.))
    g.cpu.mem_write(enemy + 96, struct.pack("<3f", 2., 3., 4.))
    g.put(enemy + 4076, 0x8000)
    g.cpu.mem_write(enemy + 1280, struct.pack("<f", 12.5))
    g.put(enemy, g.alloc(512))
    dti, name = g.alloc(32), g.alloc(16)
    g.cpu.mem_write(name, b"uEnemy\0")
    g.put(dti + 4, name)
    g.put(g.get(enemy) + 20, callback(g, lambda *_: dti))
    g.put(enemy + 332, 0x12345678)
    g.put(enemy + 336, 0xDEADBEEE)
    for area, active, flags in ((3, True, 0), (4, False, 2), (255, True, 4)):
        g.put(enemy + 4180, area)
        g.put(enemy + 1206, flags)
        check("monster", enemy, area, active, bool(flags & 4))
        assert g.get(enemy + 332) == 0x12345678 and g.get(enemy + 336) == 0xDEADBEEE

    g.put(player, g.alloc(512))
    g.put(g.get(player) + 20, callback(g, lambda *_: 0x1886BB8))
    check("unequipped", player)
    equipment = g.alloc(1280)
    g.put(player + 5060, equipment)
    g.put(equipment + 1236, 5)
    g.put(equipment + 1240, 1)
    g.put(player + 5280, 0x2000)
    g.put(player + 9478, 16)
    g.put(player + 9482, 0x8101)
    g.cpu.mem_write(player + 64, struct.pack("<3f", 4., 5., 6.))
    g.cpu.mem_write(player + 28, struct.pack("<f", 0.5))
    g.put(player + 1204, 0x1234)
    g.cpu.mem_write(player + 1268, struct.pack("<6f", 3., 0., 6., 5., 20., 2.))
    for area, hp in ((3, 100), (4, 0), (255, 0xFFFF)):
        g.put(player + 4180, area)
        g.put(player + 5078, hp)
        check("player", player, area == 3, hp == 100)
    verify_joints(g, check, enemy, player)
    verify_hurt_joints(g, check, enemy, status, player)
    verify_terrain(g, check, enemy)
    verify_audio(g, check, player, enemy)
    print("GU ARM32 Character, Hunter, joint dispatch, terrain and sound groups 7/8 passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mhgu-character-") as tmp:
        replay(build(Path(tmp)))
