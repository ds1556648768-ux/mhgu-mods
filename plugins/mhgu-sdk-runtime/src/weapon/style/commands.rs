//! Extend each controlled hunter’s command table at GU's binding point.
use super::{Entry as StyleEntry, controlled_entry, routes};
use crate::weapon::party;
use core::{cell::UnsafeCell, ptr, sync::atomic::Ordering};
use mhgu_sdk::hunter::party::{Member, PLAYER_COUNT};
use mhgu_sdk::{
    character::Character,
    weapon::style::{
        action::{
            self,
            command::{
                CommandSet, KeepNative, MAX_COMMAND_FRAME,
                native::{
                    self, ATTACK_CHORD, CAPACITY, Command, Entry, Resource, Table,
                    WEAPON_AFTER_COMBO, WEAPON_CONDITION, buffer, table,
                },
            },
        },
        input,
    },
};

const BUFFERED_INPUT: u16 = 0x0fff;

struct Binding {
    table: Table,
    entries: [*const Entry; CAPACITY],
    resources: [Resource; CAPACITY],
    commands: [Entry; CAPACITY],
    owner: Option<Member>,
    first: usize,
}

struct SlotBinding(UnsafeCell<Binding>);
// GU retains these table pointers while evaluating commands on the game thread.
// One fixed address per GU slot keeps other hunters' active tables stable.
unsafe impl Sync for SlotBinding {}

static BINDINGS: [SlotBinding; PLAYER_COUNT] = [const {
    SlotBinding(UnsafeCell::new(Binding {
        table: Table::EMPTY,
        entries: [ptr::null(); CAPACITY],
        resources: [const { Resource::EMPTY }; CAPACITY],
        commands: [const { Entry::EMPTY }; CAPACITY],
        owner: None,
        first: 0,
    }))
}; PLAYER_COUNT];

impl Binding {
    unsafe fn bind(
        key: Member,
        pointer: *const Table,
        stock: Table,
        style: &StyleEntry,
        set: Option<&CommandSet>,
        keep_native: Option<KeepNative>,
    ) {
        let actor = key.actor;
        // Filters can call GU and bind again. Do not borrow or mutate the
        // persistent command table while calling out to a style.
        let mut kept = [ptr::null(); CAPACITY];
        let mut first = 0;
        for i in 0..stock.count as usize {
            let entry = unsafe { stock.entries.add(i).read() };
            let command =
                unsafe { entry.as_ref().and_then(|e| e.resource.as_ref()) }.map(|r| &r.command);
            if let Some(command) = command
                && routes::filtered_shared_slot(command.group & 0x7fff, command.slot)
                && !routes::allows_filtered_shared_action(style, actor, command.group & 0x7fff, command.slot, false)
            {
                continue;
            }
            if set.is_some_and(|set| !set.keeps_native(command.map(|c| (c.group, c.slot)))) {
                continue;
            }
            if let (Some(keep), Some(command)) = (keep_native, command) {
                let include = keep(command.group & 0x7fff, command.slot);
                if party::find(actor) != Some(key) || unsafe { table(actor).read() } != pointer {
                    return;
                }
                if !include {
                    continue;
                }
            }
            // GU may consume a buffered row before the state-change hook can
            // decline it. Remove fallback weapon branches at binding time.
            if style.kind.is_some()
                && let Some(command) = command
                && command.group & 0x7fff == action::GROUP
                && command.condition != action::Transition::HUNTER_ART.condition
                && !unsafe { routes::shared_weapon_slot(actor, command.slot) }
            {
                continue;
            }
            kept[first] = entry;
            first += 1;
        }
        if first == stock.count as usize && set.is_none() && style.kind.is_none() {
            return;
        }
        let rows = set.map_or(&[][..], CommandSet::rows);
        let count = first + rows.len();
        if count > CAPACITY {
            return;
        }
        let binding = unsafe { &mut *BINDINGS[key.index()].0.get() };
        binding.entries[..first].copy_from_slice(&kept[..first]);
        for (i, row) in rows.iter().enumerate() {
            let (opcode, input) = row.input.opcode_and_id();
            let pre_time = row.execute_from - row.accept_from;
            let open = if pre_time == 0 { row.execute_from } else { 0 };
            binding.resources[i].command = Command {
                group: row.group,
                slot: row.slot,
                flags: 0,
                condition: BUFFERED_INPUT,
                parameters: [
                    input.into(),
                    row.accept_until as u32,
                    opcode.into(),
                    open as u32,
                ],
            };
            binding.commands[i] = Entry::new(
                &binding.resources[i],
                pre_time,
                row.execute_from,
                MAX_COMMAND_FRAME,
            );
            binding.entries[first + i] = &binding.commands[i];
        }
        binding.owner = Some(key);
        binding.first = first;
        binding.table = Table {
            count: count as u32,
            capacity: count as u32,
            entries: binding.entries.as_ptr(),
            ..stock
        };
        unsafe { table(actor).write(&binding.table) };
    }
}

#[forge::hook(offset = 0x2e9b7c)]
unsafe fn bind(actor: u32, id: u32, origin: u32) {
    original!(actor, id, origin);
    if matches!(id, 0 | 9999) {
        return;
    }
    unsafe {
        let Some(entry) = controlled_entry(actor) else {
            return;
        };
        // 2E9B7C only resets the native buffer for an enabled hunter.
        let Some(key) = party::controlled(actor) else {
            return;
        };
        if !input::commands_enabled(actor) {
            return;
        }
        let style = entry.style;
        let pointer = table(actor).read();
        let set = style.commands.and_then(|bind| bind(actor, id).as_ref());
        if party::find(actor) != Some(key) || table(actor).read() != pointer {
            return;
        }
        let filter = entry.native_command_filter.load(Ordering::Acquire);
        if set.is_none()
            && entry.kind.is_none()
            && filter.is_null()
            && !routes::owns_weapon_moves(entry)
        {
            return;
        }
        let stock = pointer.as_ref().copied().unwrap_or(Table::EMPTY);
        let rows = set.map_or(&[][..], CommandSet::rows);
        if rows.len() > CAPACITY
            || stock.count as usize > CAPACITY
            || rows.iter().any(|row| {
                let (_, input) = row.input.opcode_and_id();
                let valid_action = row.group != action::GROUP
                    || action::custom_id(row.group, row.slot)
                        .is_some_and(|id| style.actions.contains(id));
                !valid_action
                    || input >= 128
                    || row.accept_from < 0
                    || row.execute_from < row.accept_from
                    || row.execute_from >= MAX_COMMAND_FRAME
                    || row.accept_until <= row.accept_from
                    || row.accept_until > MAX_COMMAND_FRAME
            })
        {
            return;
        }
        let keep_native =
            (!filter.is_null()).then(|| core::mem::transmute::<*mut (), KeepNative>(filter));
        Binding::bind(key, pointer, stock, entry, set, keep_native);
    }
}

#[forge::hook(offset = 0x2ecefc)]
unsafe fn condition(actor: u32, command: *const Command) -> u32 {
    let command = unsafe { &*command };
    if unsafe { crate::weapon::style::ground_input::blocked(actor, command.group, command.slot) } {
        return 0;
    }
    if command.condition != BUFFERED_INPUT {
        return original!(actor, ptr::from_ref(command));
    }
    unsafe {
        let Some(key) = party::controlled(actor) else {
            return 0;
        };
        let binding = &*BINDINGS[key.index()].0.get();
        if binding.owner != Some(key) || !ptr::eq(table(actor).read(), &binding.table) {
            return 0;
        }
        let latched = &*buffer(actor);
        if latched[binding.first..binding.table.count as usize]
            .iter()
            .any(|&value| value != 0)
        {
            // GU checks the saved byte even when the condition returns false.
            return 0;
        }
        // GU's timing test can include the upcoming frame. An immediate
        // command still opens and closes on the current animation frame.
        let [_, close, opcode, open] = command.parameters;
        let Some(sample) = Character::from_raw(actor).map(Character::motion_frame) else {
            return 0;
        };
        let close = close as f32;
        if !(open as f32..close).contains(&sample.frame) {
            return 0;
        }
        let opcode = match opcode as u16 {
            // Keep the last valid frame available for a standalone press.
            WEAPON_AFTER_COMBO if sample.next < close && input::attack_combo_pending(actor) => {
                return 0;
            }
            ATTACK_CHORD
                if input::attack_chord_held(actor) || input::attack_chord_with_shoulder(actor) =>
            {
                return 1;
            }
            WEAPON_AFTER_COMBO | ATTACK_CHORD => WEAPON_CONDITION,
            opcode => opcode,
        };
        let native = Command {
            condition: opcode,
            ..*command
        };
        original!(actor, &native)
    }
}

unsafe extern "C" fn bind_native_filter(id: u32, filter: KeepNative) -> bool {
    let Some(entry) = super::registered_entry(id) else {
        return false;
    };
    entry.native_command_filter
        .store(filter as *mut (), Ordering::Release);
    true
}

pub(super) fn install(base: u32) {
    static FILTER: native::FilterService = native::FilterService(bind_native_filter);
    unsafe { native::publish_filter(&FILTER) };
    forge::install_hook!(base, bind);
    forge::install_hook!(base, condition);
}
