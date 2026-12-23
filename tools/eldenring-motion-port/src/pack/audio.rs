use super::{Error, Files, Output, Result, gu};
use eldenring_resource::sound::{Bank, EventInfo, Wem};
use mhgu_resource::sound::{self, Command, Limit, Program, Request, Scope, Zone};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventRef {
    pub file: String,
    pub id: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound {
    pub file: String,
    /// Byte offset of a plaintext RIFF record in the named file.
    pub offset: Option<u64>,
    /// DIDX media ID for a bank. Omit for standalone WEM.
    pub media: Option<u32>,
    pub event: Option<EventRef>,
    pub sound_type: i32,
    pub sound_id: i32,
    pub request: u16,
}

impl Sound {
    pub fn input_name(&self) -> String {
        match self.offset {
            Some(offset) => format!("{}@{offset}.wem", self.file),
            None => self.file.clone(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SoundRoute {
    pub file: String,
    pub offset: Option<u64>,
    pub media: Option<u32>,
    pub event: Option<EventRef>,
    pub settings: Vec<[String; 2]>,
    pub sound_type: i32,
    pub sound_id: i32,
    pub request: u16,
    pub program: u16,
    pub bank: String,
    pub wave: String,
    pub rate: u32,
    pub samples: usize,
}

pub(super) fn build(sounds: &[Sound], files: &Files<'_>, out: &mut Output) -> Result<()> {
    if sounds.is_empty() {
        return Ok(());
    }
    let bank = format!(r"{}\sound", out.prefix);
    let mut keys = BTreeSet::new();
    let mut banks = BTreeMap::new();
    let mut events = BTreeMap::new();
    let mut waves = BTreeMap::new();
    let mut programs = vec![];
    let mut zones = vec![];
    let mut requests = vec![];
    for s in sounds {
        if !keys.insert((s.sound_type, s.sound_id)) {
            return Err(Error::Duplicate(format!(
                "sound {}:{}",
                s.sound_type, s.sound_id
            )));
        }
        let settings = if let Some(reference) = &s.event {
            let info = match events.entry(&reference.file) {
                Entry::Vacant(v) => v.insert(EventInfo::parse(files.get(&reference.file)?)?),
                Entry::Occupied(v) => v.into_mut(),
            };
            let event = info
                .events
                .iter()
                .find(|e| e.record.id == reference.id)
                .ok_or_else(|| {
                    Error::Missing(format!("{} event {}", reference.file, reference.id))
                })?;
            event
                .settings
                .iter()
                .map(|s| [s.name.to_owned(), s.value.to_owned()])
                .collect()
        } else {
            vec![]
        };
        let key = (s.input_name().to_ascii_lowercase(), s.media);
        let (program, wave, rate, samples) = match waves.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let bytes = files.get(&entry.key().0)?;
                let wem = match s.media {
                    Some(id) => {
                        let bank = match banks.entry(&s.file) {
                            Entry::Vacant(e) => e.insert(Bank::parse(bytes)?),
                            Entry::Occupied(e) => e.into_mut(),
                        };
                        bank.wem(id)?
                    }
                    None => Wem::parse(bytes)?,
                };
                let mut pcm = wem.mono()?;
                let rate = wem.format.rate;
                sound::reserve_dsp_headroom(&mut pcm);
                let program = u16::try_from(programs.len())
                    .map_err(|_| Error::Invalid("too many sound programs".into()))?;
                let wave = out.push(
                    &format!("s{program}"),
                    sound::WAVE,
                    sound::encode_switch_adpcm(&pcm, rate),
                );
                programs.push(Program {
                    flags: u32::from(program) | (1 << 17),
                    first: program.into(),
                    weight_mix: 0,
                });
                zones.push(Zone::mono(wave.clone(), 60, 127, 0));
                entry.insert((program, wave, rate, pcm.len()))
            }
        }
        .clone();
        requests.push(Request::new(
            s.request,
            Command::Play {
                program,
                note: 60,
                velocity: 127,
            },
            Limit {
                scope: Scope::ResourceOwner,
                keys: [program as i16, -1, -1],
                priority: 64,
                replace_equal: true,
                max: 4,
            },
        ));
        out.index.sounds.push(SoundRoute {
            file: s.file.clone(),
            offset: s.offset,
            media: s.media,
            event: s.event.clone(),
            settings,
            sound_type: s.sound_type,
            sound_id: s.sound_id,
            request: s.request,
            program,
            bank: bank.clone(),
            wave,
            rate,
            samples,
        });
    }
    out.assets.extend(gu(sound::private_bank(
        &bank,
        &programs,
        &zones,
        &[],
        &requests,
    ))?);
    Ok(())
}
