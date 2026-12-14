use super::{BIND_DURATION, Contest, Meter, program};
use alloc::vec::Vec;
use mhgu_sdk::{
    character::Character,
    combat::collision::hurt::{GroundHold, HurtScene, MonsterSpawn},
    hunter,
    weapon::style::{
        action, movement,
        remote::{self, MonsterCommand, MonsterExchange, PLAYER_COUNT, Roster},
    },
};

// FZ 8116648E can wait for a nonlocal monster association after the
// landing contact. Bound both sides of the GU handshake on the scene clock.
const WAIT: f32 = 120.;
const RETRY: f32 = 15.;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Ticket {
    spawn: MonsterSpawn,
    serial: u16,
    member: u8,
    area: u8,
}

impl Ticket {
    pub fn serial(self) -> u16 {
        self.serial
    }

    fn packet(self, command: MonsterCommand, center: [f32; 3]) -> MonsterExchange {
        MonsterExchange {
            spawn: self.spawn,
            serial: self.serial,
            member: self.member,
            command,
            area: self.area,
            center,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Hold {
    pub caster: u8,
    pub serial: u16,
    pub elapsed: f32,
}

impl Hold {
    const PRESENT: u32 = 1 << 18;

    pub fn wire(self) -> [u32; 2] {
        [
            Self::PRESENT | u32::from(self.caster) << 16 | u32::from(self.serial),
            self.elapsed.to_bits(),
        ]
    }

    pub fn from_wire([binding, age]: [u32; 2]) -> Option<Self> {
        let elapsed = f32::from_bits(age);
        if binding >> 18 != 1 || !(0. ..=4095.).contains(&elapsed) {
            return None;
        }
        Some(Self {
            caster: (binding >> 16 & 3) as u8,
            serial: binding as u16,
            elapsed,
        })
    }
}

struct Pending {
    ticket: Ticket,
    center: [f32; 3],
    remaining: f32,
    confirmed: bool,
    retry: f32,
}

struct Request {
    ticket: Ticket,
    center: [f32; 3],
    remaining: f32,
    saw_bind: bool,
}

struct Hosted {
    ticket: Ticket,
    target: GroundHold,
    elapsed: f32,
    ended: bool,
    // A transferred monster snapshot may precede the caster's action packet.
    await_action: f32,
}

struct Peer {
    actor: u32,
    last_serial: Option<u16>,
    last_end: Option<Ticket>,
    request: Option<Request>,
    held: Option<Hosted>,
}

impl Peer {
    const fn new() -> Self {
        Self {
            actor: 0,
            last_serial: None,
            last_end: None,
            request: None,
            held: None,
        }
    }
}

pub(super) struct Network {
    next_serial: u16,
    pending: Option<Pending>,
    peers: [Peer; PLAYER_COUNT],
    outgoing: Vec<MonsterExchange>,
}

impl Network {
    pub const fn new() -> Self {
        Self {
            next_serial: 0,
            pending: None,
            peers: [const { Peer::new() }; PLAYER_COUNT],
            outgoing: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        for peer in &mut self.peers {
            if let Some(held) = peer.held.take() {
                held.target.release();
            }
        }
        *self = Self::new();
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn next_serial(&mut self) -> u16 {
        self.next_serial = self.next_serial.wrapping_add(1);
        self.next_serial
    }

    pub fn request(&mut self, spawn: MonsterSpawn, member: u8, area: u8, center: [f32; 3]) {
        let ticket = Ticket {
            spawn,
            serial: self.next_serial(),
            member,
            area,
        };
        self.pending = Some(Pending {
            ticket,
            center,
            remaining: WAIT,
            confirmed: false,
            retry: RETRY,
        });
        self.outgoing
            .push(ticket.packet(MonsterCommand::Request, center));
    }

    pub fn end(&mut self, ticket: Ticket) {
        self.outgoing
            .push(ticket.packet(MonsterCommand::End, [0.; 3]));
    }

    pub fn end_binding(&mut self, spawn: MonsterSpawn, serial: u16, member: u8, area: u8) {
        self.end(Ticket {
            spawn,
            serial,
            member,
            area,
        });
    }

    pub fn cancel_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.end(pending.ticket);
        }
    }

    pub fn receive(&mut self, actor: u32, exchange: &MonsterExchange, hold: Option<Hold>) {
        let ticket = Ticket {
            spawn: exchange.spawn,
            serial: exchange.serial,
            member: exchange.member,
            area: exchange.area,
        };
        if exchange.command == MonsterCommand::Confirm {
            if let Some(pending) = &mut self.pending
                && pending.ticket == ticket
            {
                pending.confirmed = true;
            }
            return;
        }
        let Some(peer) = self.peers.get_mut(usize::from(exchange.member)) else {
            return;
        };
        if peer.actor != actor {
            if let Some(held) = &mut peer.held {
                held.ended = true;
            }
            peer.actor = actor;
            peer.last_serial = None;
            peer.last_end = None;
            peer.request = None;
        }
        if exchange.command == MonsterCommand::End {
            if hold.is_some_and(|hold| hold.caster == ticket.member && hold.serial != ticket.serial)
            {
                return;
            }
            if let Some(held) = &mut peer.held
                && held.ticket == ticket
            {
                held.ended = true;
            }
            if peer
                .request
                .as_ref()
                .is_some_and(|request| request.ticket == ticket)
            {
                peer.request = None;
            }
            if peer.last_serial == Some(ticket.serial) {
                peer.last_end = Some(ticket);
                return;
            }
        } else if peer.held.as_ref().is_some_and(|held| {
            held.ticket == ticket && !held.ended && held.target.locally_owned() && held.target.active()
        }) {
            self.outgoing
                .push(ticket.packet(MonsterCommand::Confirm, [0.; 3]));
            return;
        }
        if peer
            .last_serial
            .is_some_and(|last| !(1..0x8000).contains(&ticket.serial.wrapping_sub(last)))
        {
            return;
        }
        peer.last_serial = Some(ticket.serial);
        if exchange.command == MonsterCommand::End {
            peer.last_end = Some(ticket);
        } else {
            peer.request = Some(Request {
                ticket,
                center: exchange.center,
                remaining: WAIT,
                saw_bind: false,
            });
        }
    }

    pub fn confirm(
        &mut self,
        scene: &HurtScene<'_>,
        frames: f32,
        landing: bool,
    ) -> Option<(GroundHold, Ticket)> {
        let pending = self.pending.as_mut()?;
        pending.remaining -= frames;
        if !landing || scene.area() != pending.ticket.area || pending.remaining <= 0. {
            self.cancel_pending();
            return None;
        }
        let Some((monster, member)) = scene
            .find_spawn(pending.ticket.spawn)
            .filter(|monster| !monster.locally_owned())
            .and_then(|monster| monster.network_controller().map(|member| (monster, member)))
        else {
            self.cancel_pending();
            return None;
        };
        if pending.ticket.member != member {
            // GU can transfer the monster while the caster is waiting for
            // confirmation. Preserve the original landing and its timeout.
            pending.ticket.member = member;
            pending.confirmed = false;
            pending.retry = 0.;
        }
        if !pending.confirmed {
            pending.retry -= frames;
            if pending.retry <= 0. {
                self.outgoing.push(
                    pending
                        .ticket
                        .packet(MonsterCommand::Request, pending.center),
                );
                pending.retry = RETRY;
            }
            return None;
        }
        let target = monster.observe_ground_hold()?;
        let ticket = pending.ticket;
        self.pending = None;
        Some((target, ticket))
    }

    pub fn adopt(&mut self, hold: Hold, target: GroundHold, area: u8) {
        let Some(actor) =
            (unsafe { Roster::current() }).and_then(|roster| roster.peer(usize::from(hold.caster)))
        else {
            return;
        };
        let peer = &mut self.peers[usize::from(hold.caster)];
        if peer.held.is_some() {
            return;
        }
        if peer.actor != actor {
            *peer = Peer::new();
            peer.actor = actor;
        }
        if peer
            .last_serial
            .is_some_and(|last| !(0..0x8000).contains(&hold.serial.wrapping_sub(last)))
        {
            return;
        }
        let ticket = Ticket {
            spawn: target.spawn(),
            serial: hold.serial,
            member: hold.caster,
            area,
        };
        // The caster may cancel after GU changes the controller but before
        // this console runs its first collision update as the new controller.
        let ended = peer.last_end == Some(ticket);
        if !ended && peer.request.as_ref().is_some_and(|request| request.ticket == ticket) {
            self.outgoing
                .push(ticket.packet(MonsterCommand::Confirm, [0.; 3]));
        }
        peer.held = Some(Hosted {
            ticket,
            target,
            elapsed: hold.elapsed,
            ended,
            await_action: WAIT,
        });
        peer.last_serial = Some(hold.serial);
        peer.request = None;
    }

    pub fn update_controller(
        &mut self,
        scene: &HurtScene<'_>,
        frames: f32,
        in_quest: bool,
        meters: &mut [Meter],
    ) {
        let roster = unsafe { Roster::current() };
        for (member, peer) in self.peers.iter_mut().enumerate() {
            if peer.held.is_none() && peer.request.is_none() {
                continue;
            }
            let caster = roster
                .as_ref()
                .and_then(|r| r.peer(member))
                .filter(|&actor| actor == peer.actor && valid_caster(actor, scene.area()));
            let state = caster.and_then(|actor| {
                let (group, slot) = unsafe { action::current(actor) };
                action::custom_id(group, slot)
            });
            if let Some(held) = &mut peer.held {
                let binding = matches!(state, Some(98 | 99 | 105 | 157));
                if binding {
                    held.await_action = 0.;
                } else {
                    held.await_action = (held.await_action - frames).max(0.);
                }
                let awaiting_caster = held.await_action > 0.
                    && (matches!(state, Some(94 | 97))
                        || caster.is_some_and(|actor| {
                            movement::ground_idle(unsafe { action::current(actor) })
                        }));
                if !held.target.locally_owned() {
                    peer.held = None;
                } else if !held.ended
                    && held.ticket.area == scene.area()
                    && (binding || awaiting_caster)
                    && held.target.active()
                {
                    held.elapsed += frames;
                } else {
                    let held = peer.held.take().unwrap();
                    held.target.release();
                    if held.elapsed > 60.
                        && let Some(meter) = meters
                            .iter_mut()
                            .find(|meter| meter.spawn == held.ticket.spawn)
                    {
                        meter.consume();
                    }
                }
            }
            let Some(mut request) = peer.request.take() else {
                continue;
            };
            request.remaining -= frames;
            if request.remaining <= 0.
                || request.ticket.area != scene.area()
                || caster.is_none()
                || peer.held.is_some()
                || !in_quest
            {
                continue;
            }
            let Some(monster) = scene
                .find_spawn(request.ticket.spawn)
                .filter(|monster| monster.locally_owned())
            else {
                continue;
            };
            // The request can precede the accepted weapon action in GU's
            // receive order. Once the bind was observed, leaving it cancels.
            let bind_action = matches!(state, Some(94 | 97 | 98 | 99));
            if !bind_action && request.saw_bind {
                continue;
            }
            request.saw_bind |= bind_action;
            if matches!(state, Some(98 | 99)) {
                let ready = meters
                    .iter()
                    .any(|meter| meter.spawn == request.ticket.spawn && meter.ready());
                // The position packet can follow the landing action as well.
                let origin = unsafe {
                    Character::from_raw(peer.actor)
                        .expect("live hunter")
                        .position()
                };
                let distance_squared = origin
                    .into_iter()
                    .zip(request.center)
                    .map(|(a, b)| (a - b) * (a - b))
                    .sum::<f32>();
                let radius = program::BIND_CONTACT.1;
                if ready
                    && distance_squared <= radius * radius
                    && monster.overlaps(request.center, radius)
                    && let Some(target) = monster
                        .try_ground_hold_replacing_ailment(Contest::monster_cap(BIND_DURATION))
                {
                    self.outgoing
                        .push(request.ticket.packet(MonsterCommand::Confirm, [0.; 3]));
                    peer.held = Some(Hosted {
                        ticket: request.ticket,
                        target,
                        elapsed: 0.,
                        ended: false,
                        await_action: 0.,
                    });
                    continue;
                }
            }
            peer.request = Some(request);
        }
    }

    pub fn hold(&self, spawn: MonsterSpawn) -> Option<Hold> {
        let held = self
            .peers
            .iter()
            .filter_map(|peer| peer.held.as_ref())
            .find(|held| held.ticket.spawn == spawn)?;
        Some(Hold {
            caster: held.ticket.member,
            serial: held.ticket.serial,
            elapsed: held.elapsed,
        })
    }

    pub fn caster_target(&self, actor: u32, member: usize, area: u8) -> Option<(MonsterSpawn, u16)> {
        let peer = self.peers.get(member)?;
        let held = peer.held.as_ref()?;
        (peer.actor == actor
            && !held.ended
            && held.ticket.area == area
            && held.target.locally_owned()
            && held.target.active())
        .then_some((held.ticket.spawn, held.ticket.serial))
    }

    pub fn take_outgoing(&mut self) -> Vec<MonsterExchange> {
        core::mem::take(&mut self.outgoing)
    }
}

fn valid_caster(actor: u32, area: u8) -> bool {
    remote::is_position_event_peer(crate::STYLE.id, actor)
        && unsafe { hunter::area(actor) == area && hunter::is_alive(actor) }
}
