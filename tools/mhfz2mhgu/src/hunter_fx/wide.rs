//! Vita 81F47A58 samples velocity, angular velocity and growth once.
//! 81F4F50E / 81F4F9B6 apply the current rate, then the track multiplier.
use super::{Keys, V3, sample, vec, word};
use anyhow::{Result, ensure};

pub(super) struct Wide {
    pub movement: Keys,
    pub scale: Keys,
    pub rotation: Keys,
    pub spread: Vec<[V3; 3]>,
}

pub(super) fn integrate(
    def: &[u8],
    life: u16,
    mut size: V3,
    angles: V3,
    tracks: [&Keys; 3],
) -> Result<Wide> {
    let mut position = [0.; 3];
    let mut rotation = angles;
    let mut rates = [20, 44, 68].map(|at| vec(def, at));
    let mut ranges = [32, 56, 80].map(|at| vec(def, at));
    let gravity = f32::from_bits(word(def, 92));
    let mut total = [[0.; 3]; 3];
    let random = ranges != total;
    let mut wide = Wide {
        movement: vec![(0, position)],
        rotation: vec![(0, rotation)],
        scale: vec![(0, size)],
        spread: Vec::new(),
    };
    for frame in (0..u32::from(life)).step_by(2) {
        for axis in 0..3 {
            position[axis] += rates[0][axis];
            rotation[axis] += rates[1][axis];
            size[axis] = (size[axis] + rates[2][axis]).max(0.);
        }
        wide.movement.push((frame + 2, position));
        wide.scale.push((frame + 2, size));
        if rates[1] != [0.; 3] || wide.rotation.len() > 1 {
            wide.rotation.push((frame + 2, rotation));
        }
        rates[0][1] -= gravity;
        for i in 0..3 {
            let multiplier = sample(tracks[i], frame);
            for (axis, m) in multiplier.into_iter().enumerate() {
                total[i][axis] += ranges[i][axis];
                ranges[i][axis] *= m;
                rates[i][axis] *= m;
            }
        }
        if random {
            ensure!(
                total.iter().flatten().all(|v| v.is_finite()),
                "invalid wide particle spread"
            );
            wide.spread.push(total);
        }
    }
    Ok(wide)
}

pub(super) fn encode(
    model: &mut Vec<u8>,
    steps: &[[V3; 3]],
    delay: u32,
    ticks: bool,
) -> Result<()> {
    if steps.is_empty() {
        return Ok(());
    }
    let offset = model.len();
    super::short(model, 114, u16::try_from(offset)?);
    model[119] |= 2;
    model.extend(delay.to_le_bytes());
    model.extend(u16::try_from(steps.len())?.to_le_bytes());
    model.extend(u16::from(ticks).to_le_bytes());
    for values in steps {
        for &value in values.iter().flatten() {
            model.extend(value.to_le_bytes());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::float;
    use super::*;
    #[test]
    fn integrate_then_attenuate() -> Result<()> {
        let mut def = [0; 140];
        for (p, v) in [
            (24, 5.),
            (36, 1.),
            (44, 0.5),
            (56, 1.),
            (68, 2.),
            (80, 4.),
            (92, 1.),
        ] {
            float(&mut def, p, v);
        }
        let decay = vec![(0, [0.5; 3])];
        let w = integrate(&def, 6, [1.; 3], [0.; 3], [&decay; 3])?;
        assert_eq!(w.movement[2].1[1], 7.);
        assert_eq!(w.rotation[2].1[0], 0.75);
        assert_eq!(w.scale[2].1[0], 4.);
        assert_eq!(w.spread[2], [[0., 1.75, 0.], [1.75, 0., 0.], [7., 0., 0.]]);
        Ok(())
    }
}
