use crate::{Error, Joint, Profile, Result, hunter::Joints};
use eldenring_resource::hkx::{animation::Skeleton, sample::LocalTransform};
use glam::{Quat, Vec4};

/// HKX track order, parent order and GU logical order are independent.
pub(crate) struct Source<'a> {
    pub skeleton: &'a Skeleton<'a>,
    order: Vec<usize>,
    bones: Joints<usize>,
}

/// Accept parents stored after their children, reject cycles without recursion.
fn parent_order(parents: &[i16]) -> Result<Vec<usize>> {
    let mut done = vec![false; parents.len()];
    let mut order = Vec::with_capacity(parents.len());
    let mut path = Vec::new();
    for start in 0..parents.len() {
        let mut node = start;
        while !done[node] {
            done[node] = true;
            path.push(node);
            let parent = parents[node];
            if parent == -1 {
                break;
            }
            if parent as usize >= parents.len() {
                return Err(Error::Hierarchy(node));
            }
            node = parent as usize;
            if done[node] && path.contains(&node) {
                return Err(Error::Hierarchy(node));
            }
        }
        order.extend(path.drain(..).rev());
    }
    Ok(order)
}

impl<'a> Source<'a> {
    pub fn new(skeleton: &'a Skeleton<'a>, profile: &Profile) -> Result<Self> {
        let count = skeleton.parents.len();
        if skeleton.bone_names.len() != count || skeleton.reference_pose.len() != count {
            return Err(Error::Hierarchy(count));
        }
        let order = parent_order(&skeleton.parents)?;
        let mut bones = Joints([usize::MAX; 19]);
        for joint in Joint::ALL {
            let name = profile
                .bones
                .get(&joint)
                .map_or(joint.source_name(), String::as_str);
            let mut matches = skeleton
                .bone_names
                .iter()
                .enumerate()
                .filter(|(_, n)| n.eq_ignore_ascii_case(name));
            let first = matches.next();
            let count = usize::from(first.is_some()) + matches.count();
            let Some((index, _)) = first.filter(|_| count == 1) else {
                return Err(Error::Name {
                    joint,
                    name: name.into(),
                    count,
                });
            };
            if bones.0.contains(&index) {
                return Err(Error::Mapping {
                    joint,
                    reason: "source bone used twice",
                });
            }
            // Pelvis and Spine can be siblings under Root in an HKX skeleton.
            if let Some(parent) = joint.parent() {
                let ancestors = |i| {
                    std::iter::successors(Some(i), |&node| {
                        usize::try_from(skeleton.parents[node]).ok()
                    })
                };
                let connected = if joint == Joint::Waist {
                    ancestors(index).last() == ancestors(bones[parent]).last()
                } else {
                    ancestors(index).any(|node| node == bones[parent])
                };
                if !connected {
                    return Err(Error::Mapping {
                        joint,
                        reason: "wrong source ancestor",
                    });
                }
            }
            bones[joint] = index;
        }
        Ok(Self {
            skeleton,
            order,
            bones,
        })
    }

    pub fn reference(&self) -> Result<Joints<LocalTransform>> {
        let values = self
            .skeleton
            .reference_pose
            .iter()
            .map(|t| LocalTransform {
                translation: Vec4::from_array(t.translation).truncate(),
                rotation: Quat::from_array(t.rotation),
                scale: Vec4::from_array(t.scale).truncate(),
            })
            .collect();
        self.world(values, None)
    }

    pub fn child(&self, joint: Joint, name: &str) -> Result<usize> {
        self.skeleton
            .bone_names
            .iter()
            .enumerate()
            .position(|(i, n)| {
                n.eq_ignore_ascii_case(name)
                    && self.skeleton.parents[i] as usize == self.bones[joint]
            })
            .ok_or_else(|| Error::Name {
                joint,
                name: name.into(),
                count: 0,
            })
    }

    /// Accumulate in place, including all intermediate joints, helpers and scales.
    pub fn world(
        &self,
        mut values: Vec<LocalTransform>,
        time: Option<f32>,
    ) -> Result<Joints<LocalTransform>> {
        if values.len() != self.order.len() {
            return Err(Error::Hierarchy(values.len()));
        }
        for &bone in &self.order {
            let mut t = values[bone];
            let parent = self.skeleton.parents[bone];
            if parent >= 0 {
                let p = values[parent as usize];
                t.translation = p.translation + p.rotation * (p.scale * t.translation);
                t.rotation = p.rotation * t.rotation;
                t.scale *= p.scale;
            }
            t.rotation = t.rotation.normalize();
            if !t.translation.is_finite() || !t.rotation.is_normalized() || !t.scale.is_finite() {
                return Err(Error::Transform { bone, time });
            }
            values[bone] = t;
        }
        Ok(Joints(self.bones.0.map(|i| values[i])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unordered_forest_and_invalid_parents() {
        assert_eq!(parent_order(&[2, 0, -1, -1]).unwrap(), [2, 0, 1, 3]);
        for bad in [&[1, 0][..], &[0], &[-2], &[2]] {
            assert!(matches!(parent_order(bad), Err(Error::Hierarchy(_))));
        }
    }
}
