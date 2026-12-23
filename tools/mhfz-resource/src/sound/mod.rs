//! Decode Frontier requests and build private GU sound banks.
mod source;
mod wave;
use anyhow::{Context, Result, ensure};
use mhgu_resource::{
    arc::Asset,
    sound::{self, Command, Limit, PRIVATE_BASE, Program, Request, Scope, Zone},
};
pub use source::{Bank, MonsterRequests, Voice, Wave};
use std::collections::BTreeSet;

/// The caller selects the slot, not the name of the sample or the instrument.
#[derive(Clone, Copy, Debug)]
pub enum Channel {
    Common,
    Blade,
    Model,
    Monster { species: u8, has_extra: bool },
    Extra { species: u8 },
}

#[derive(Clone, Copy, Debug)]
struct Rule {
    flags: u16,
    priority: u8,
    a: u8,
    b: u8,
    max: u8,
}

impl Rule {
    fn parse(row: &[u8; 32]) -> Result<Self> {
        let flags = u16::from_le_bytes([row[4], row[5]]);
        // 8202F054 / 8202EF52. These two masks protect higher priorities,
        // compare the slot and A, and optionally compare B. Neither uses note.
        ensure!(
            matches!(row[0], 1 | 2),
            "unsupported Frontier sound command {}",
            row[0]
        );
        ensure!(
            matches!(flags, 0x29 | 0x69),
            "unsupported Frontier voice mask {flags:#x}"
        );
        ensure!(row[22..24] == [255, 255], "chained Frontier sound request");
        ensure!(
            row[0] != 1 || row[20] != 0,
            "Frontier zero-cap release needs a priority check"
        );
        Ok(Self {
            flags,
            priority: row[9],
            a: row[10],
            b: row[11],
            max: row[20],
        })
    }

    fn limit(self, channel: Channel, cue: u8) -> Result<Limit> {
        // Reserve distinct keys for shared scopes. A masked-out B is a GU query
        // wildcard. The first two keys are always concrete, including on stop.
        let a = i16::from(self.a);
        let b = if self.flags & 0x40 != 0 {
            i16::from(self.b)
        } else {
            -1
        };
        let (scope, keys) = match channel {
            // 8174AF9E: common slot 1, model slot hunter+2 (also voices).
            Channel::Common => (Scope::Global, [0x4601, a, b]),
            Channel::Model => (Scope::Owner, [0x4602, a, b]),
            // 818E0166: slots 11..14 are shared by weapon type. One SRQR per type.
            Channel::Blade => (Scope::Resource, [0x460b, a, b]),
            Channel::Monster { species, has_extra } => {
                ensure!(self.flags == 0x69, "monster sound without instance tag");
                // 818DDBB4 / 820304F6 replace both tags. GU owns the instance.
                let slot = if species == 133 { 9 } else { 6 };
                let offset = if (70..=99).contains(&cue) { 30 } else { 0 };
                if has_extra {
                    (Scope::Owner, [0x4600 + slot, i16::from(species), offset])
                } else {
                    (Scope::ResourceOwner, [slot, i16::from(species), offset])
                }
            }
            // 818DCBC2 does not write monster tags. Use the loaded table's tags.
            Channel::Extra { .. } => (Scope::Global, [0x4606, a, b]),
        };
        Ok(Limit {
            scope,
            keys,
            priority: self.priority,
            replace_equal: true,
            max: self.max,
        })
    }
}

impl Bank {
    pub fn assets(&self, path: &str, channel: Channel) -> Result<Vec<Asset>> {
        ensure!(self.voices.len() < 128, "too many Frontier sound zones");
        let wave_path = |i: usize| format!(r"{path}\w{i:02}");
        let mut assets = Vec::new();
        for i in self
            .voices
            .values()
            .map(|v| v.wave)
            .collect::<BTreeSet<_>>()
        {
            let wave = self
                .waves
                .get(i)
                .with_context(|| format!("missing wave {i} in {path}"))?;
            ensure!(
                wave.rate > 0 && !wave.pcm.is_empty(),
                "invalid wave {i} in {path}"
            );
            assets.push(Asset {
                name: wave_path(i),
                kind: sound::WAVE,
                data: wave::encode(&wave.pcm, wave.rate),
            });
        }
        let mut zones = Vec::new();
        let mut requests = Vec::new();
        for (&cue, voice) in &self.voices {
            let note = (zones.len() + 1) as u8;
            zones.push(Zone::mono(
                wave_path(voice.wave),
                note,
                voice.gain,
                voice.cents,
            ));
            let play = Command::Play {
                program: 1,
                note,
                velocity: 127,
            };
            let id = PRIVATE_BASE + u16::from(cue);
            requests.push(Request::new(id, play, voice.rule.limit(channel, cue)?));
            if let Channel::Extra { species } = channel {
                // 818DCBC2 reuses the last tags written by 820304F6. The
                // tagged and initial requests share this exact SBKR zone.
                let tagged = Channel::Monster {
                    species,
                    has_extra: true,
                };
                requests.push(Request::new(id + 256, play, voice.rule.limit(tagged, cue)?));
            }
        }
        for (&cue, rule) in &self.releases {
            let limit = rule.limit(channel, cue)?;
            // GU stop has no priority filter. Do not silently turn a protected
            // Frontier release into a stop that can kill a higher priority voice.
            let protected = requests.iter().any(|r| {
                matches!(r.command, Command::Play { .. })
                    && r.limit.priority > limit.priority
                    && limit
                        .keys
                        .iter()
                        .zip(r.limit.keys)
                        .all(|(&key, value)| key == -1 || key == value)
            });
            ensure!(
                !protected,
                "Frontier release {cue} can match a protected voice in {path}"
            );
            requests.push(Request::new(
                PRIVATE_BASE + u16::from(cue),
                Command::Stop,
                limit,
            ));
        }
        requests.sort_by_key(|r| r.id);
        let program = Program {
            flags: 0x0800_0001 | ((zones.len() as u32) << 17),
            first: 0,
            weight_mix: 0,
        };
        assets.extend(sound::private_bank(
            path,
            &[program],
            &zones,
            &[],
            &requests,
        )?);
        Ok(assets)
    }
}

impl MonsterRequests {
    /// Keep original local request numbers for both timeline and native calls.
    pub fn assets(
        &self,
        snp: &[u8],
        path: &str,
        referenced: &BTreeSet<u8>,
        channel: Channel,
    ) -> Result<Vec<Asset>> {
        let bank = self.bank(snp, referenced)?;
        ensure!(
            !bank.voices.is_empty(),
            "no playable requests in monster SNP"
        );
        bank.assets(path, channel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn row(flags: u16) -> [u8; 32] {
        let mut r = [0; 32];
        r[0] = 1;
        r[4..6].copy_from_slice(&flags.to_le_bytes());
        r[9..12].copy_from_slice(&[55, 5, 6]);
        r[20] = 8;
        r[22..24].fill(255);
        r
    }

    #[test]
    fn slot_and_mask_select_owner_and_wildcards() -> Result<()> {
        let rule = Rule::parse(&row(0x29))?;
        for (channel, scope, slot) in [
            (Channel::Model, Scope::Owner, 0x4602),
            (Channel::Common, Scope::Global, 0x4601),
            (Channel::Blade, Scope::Resource, 0x460b),
        ] {
            let limit = rule.limit(channel, 70)?;
            assert_eq!(
                limit,
                Limit {
                    scope,
                    keys: [slot, 5, -1],
                    priority: 55,
                    replace_equal: true,
                    max: 8
                }
            );
        }
        let both = Rule::parse(&row(0x69))?;
        assert_eq!(both.limit(Channel::Common, 2)?.keys, [0x4601, 5, 6]);
        assert_eq!(
            both.limit(Channel::Extra { species: 146 }, 2)?.keys,
            [0x4606, 5, 6]
        );
        Ok(())
    }

    #[test]
    fn monster_tag_offset_uses_the_inclusive_source_cue_range() -> Result<()> {
        let rule = Rule::parse(&row(0x69))?;
        for (cue, offset) in [(0, 0), (69, 0), (70, 30), (99, 30), (100, 0), (115, 0)] {
            let limit = rule.limit(
                Channel::Monster {
                    species: 130,
                    has_extra: false,
                },
                cue,
            )?;
            assert_eq!(
                (limit.scope, limit.keys),
                (Scope::ResourceOwner, [6, 130, offset])
            );
            let shared = rule.limit(
                Channel::Monster {
                    species: 146,
                    has_extra: true,
                },
                cue,
            )?;
            assert_eq!(
                (shared.scope, shared.keys),
                (Scope::Owner, [0x4606, 146, offset])
            );
        }
        assert_eq!(
            rule.limit(
                Channel::Monster {
                    species: 133,
                    has_extra: false
                },
                1
            )?
            .keys,
            [9, 133, 0]
        );
        Ok(())
    }

    #[test]
    fn unsupported_controls_cannot_become_unlimited_gu_playback() {
        for (at, value) in [(0, 5), (4, 0x39), (20, 0), (22, 1)] {
            let mut input = row(0x29);
            input[at] = value;
            assert!(Rule::parse(&input).is_err());
        }
    }

    fn bank(rule: Rule) -> Bank {
        let voice = Voice {
            rule,
            wave: 0,
            gain: 110,
            cents: -100,
        };
        Bank {
            voices: BTreeMap::from([(49, voice), (89, voice)]),
            waves: vec![Wave {
                pcm: vec![0; 14],
                rate: 48000,
            }],
            releases: BTreeMap::new(),
        }
    }

    #[test]
    fn extra_requests_share_zones_but_follow_written_tags() -> Result<()> {
        let assets =
            bank(Rule::parse(&row(0x69))?).assets("test", Channel::Extra { species: 95 })?;
        let [wave, sb, sr] = assets.as_slice() else {
            panic!("unexpected extra bank assets")
        };
        assert_eq!(
            (wave.kind, sb.kind, sr.kind),
            (sound::WAVE, sound::BANK, sound::REQUEST)
        );
        assert_eq!(sb.data[12..16], 2u32.to_le_bytes());
        let records = sr.data[52..52 + 4 * 132].as_chunks::<132>().0;
        for (i, local) in [49u16, 89].into_iter().enumerate() {
            assert_eq!(records[i][..2], (PRIVATE_BASE + local).to_le_bytes());
            assert_eq!(
                records[i + 2][..2],
                (PRIVATE_BASE + 256 + local).to_le_bytes()
            );
            assert_eq!(records[i][2], records[i + 2][2]);
            assert_eq!((records[i][12], records[i + 2][12]), (1, 2));
            assert_eq!(records[i + 2][18], if local == 89 { 30 } else { 0 });
        }
        Ok(())
    }

    #[test]
    fn stop_has_no_zone_and_cannot_release_protected_voices() -> Result<()> {
        let mut b = bank(Rule::parse(&row(0x29))?);
        let mut release = row(0x29);
        release[0] = 2;
        release[9] = 54;
        b.releases.insert(30, Rule::parse(&release)?);
        assert!(b.assets("test", Channel::Model).is_err());
        release[9] = 55;
        b.releases.insert(30, Rule::parse(&release)?);
        let assets = b.assets("test", Channel::Model)?;
        assert_eq!(assets[1].data[12..16], 2u32.to_le_bytes());
        assert_eq!(assets[2].data[8..12], 3u32.to_le_bytes());
        assert_eq!(assets[2].data[52 + 8], 2);
        Ok(())
    }
}
