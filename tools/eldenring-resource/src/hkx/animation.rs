//! Typed DATA objects in the HK2018 Win64 animation container.
//! Array lengths come from ITEM. The in-memory size/capacity words are kept independently.
use super::{Hkx, HkxError, Result};
use crate::layout::{read, records};
use binrw::{BinRead, BinWrite};

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct Array {
    pub item: u64,
    pub size: i32,
    pub capacity_and_flags: u32,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct ReferencedObject {
    pub unknown_00: u64,
    pub property_bag: u64,
    pub mem_size_and_flags: u16,
    pub ref_count: u16,
    pub unknown_14: u32,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct NamedVariant {
    pub name: u64,
    pub class_name: u64,
    pub object: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct ContainerHeader {
    pub base: ReferencedObject,
    pub skeletons: Array,
    pub animations: Array,
    pub bindings: Array,
    pub attachments: Array,
    pub skins: Array,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct SkeletonHeader {
    pub base: ReferencedObject,
    pub name: u64,
    pub parent_indices: Array,
    pub bones: Array,
    pub reference_pose: Array,
    pub reference_floats: Array,
    pub float_slots: Array,
    pub local_frames: Array,
    pub partitions: Array,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct Bone {
    pub name: u64,
    pub lock_translation: u8,
    pub unknown_09: [u8; 7],
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct Transform {
    pub translation: [f32; 4],
    pub rotation: [f32; 4],
    pub scale: [f32; 4],
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct AnimationHeader {
    pub base: ReferencedObject,
    pub animation_type: i32,
    pub duration: f32,
    pub transform_tracks: u32,
    pub float_tracks: u32,
    pub extracted_motion: u64,
    pub annotation_tracks: Array,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct SplineHeader {
    pub animation: AnimationHeader,
    pub frame_count: u32,
    pub block_count: u32,
    pub max_frames_per_block: u32,
    pub mask_and_quantization_size: u32,
    pub block_duration: f32,
    pub block_inverse_duration: f32,
    pub frame_duration: f32,
    pub unknown_5c: u32,
    pub block_offsets: Array,
    pub float_block_offsets: Array,
    pub transform_offsets: Array,
    pub float_offsets: Array,
    pub data: Array,
    pub endian: i32,
    pub unknown_b4: u32,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct BindingHeader {
    pub base: ReferencedObject,
    pub original_skeleton_name: u64,
    pub animation: u64,
    pub transform_track_to_bone: Array,
    pub float_track_to_slot: Array,
    pub partition_indices: Array,
    pub blend_hint: i8,
    pub unknown_59: [u8; 7],
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct ReferenceFrameHeader {
    pub base: ReferencedObject,
    pub frame_type: i8,
    pub unknown_19: [u8; 7],
    pub up: [f32; 4],
    pub forward: [f32; 4],
    pub duration: f32,
    pub unknown_44: u32,
    pub samples: Array,
    pub unknown_58: u64,
}

#[derive(Debug)]
pub struct Container<'a> {
    pub variants: Array,
    pub variant: NamedVariant,
    pub header: ContainerHeader,
    pub skeletons: Vec<Skeleton<'a>>,
    pub animations: Vec<SplineAnimation<'a>>,
    pub bindings: Vec<Binding<'a>>,
}

#[derive(Debug)]
pub struct Skeleton<'a> {
    pub header: SkeletonHeader,
    pub name: &'a str,
    pub parents: Vec<i16>,
    pub bones: Vec<Bone>,
    pub bone_names: Vec<&'a str>,
    pub reference_pose: Vec<Transform>,
    pub reference_floats: Vec<f32>,
}

#[derive(Debug)]
pub struct Binding<'a> {
    pub header: BindingHeader,
    pub skeleton_name: &'a str,
    pub transform_track_to_bone: Vec<i16>,
    pub float_track_to_slot: Vec<i16>,
    pub partition_indices: Vec<i16>,
}

#[derive(Debug)]
pub struct ReferenceFrame {
    pub header: ReferenceFrameHeader,
    pub samples: Vec<[f32; 4]>,
}

#[derive(Debug)]
pub struct SplineAnimation<'a> {
    pub item: u64,
    pub header: SplineHeader,
    pub extracted_motion: Option<ReferenceFrame>,
    pub block_offsets: Vec<u32>,
    pub float_block_offsets: Vec<u32>,
    pub transform_offsets: Vec<u32>,
    pub float_offsets: Vec<u32>,
    pub data: &'a [u8],
}

impl<'a> Hkx<'a> {
    fn bytes(&self, id: u64, class: &'static str) -> Result<&'a [u8]> {
        let obj = usize::try_from(id)
            .ok()
            .and_then(|i| self.objects.get(i))
            .ok_or(HkxError::ItemReference(id))?;
        if obj.class != class {
            return Err(HkxError::Class {
                id,
                expected: class,
                actual: obj.class.clone(),
            });
        }
        Ok(obj.bytes)
    }

    fn array<T: for<'b> BinRead<Args<'b> = ()>>(
        &self,
        arr: &Array,
        class: &'static str,
        stride: usize,
    ) -> Result<Vec<T>> {
        if arr.item == 0 {
            return Ok(Vec::new());
        }
        let bytes = self.bytes(arr.item, class)?;
        let count = self.objects[arr.item as usize].item.count as usize;
        if count.checked_mul(stride) != Some(bytes.len()) {
            return Err(HkxError::ArraySize {
                id: arr.item,
                count,
                stride,
                size: bytes.len(),
            });
        }
        Ok(records(bytes, stride)?)
    }

    fn string(&self, id: u64) -> Result<&'a str> {
        let bytes = self.bytes(id, "char")?;
        Ok(std::str::from_utf8(
            bytes
                .strip_suffix(&[0])
                .ok_or(HkxError::UnterminatedString(id))?,
        )?)
    }

    /// Follow the root's named variant and ref-pointer arrays. ITEM numbers differ across files.
    pub fn animation_container(&self) -> Result<Container<'a>> {
        let variants: Array = read(self.bytes(1, "hkRootLevelContainer")?)?;
        let mut found = None;
        for variant in
            self.array::<NamedVariant>(&variants, "hkRootLevelContainer::NamedVariant", 24)?
        {
            if self.string(variant.class_name)? == "hkaAnimationContainer" {
                if found.is_some() {
                    return Err(HkxError::MultipleContainers);
                }
                found = Some(variant);
            }
        }
        let variant = found.ok_or(HkxError::MissingContainer)?;
        let header: ContainerHeader = read(self.bytes(variant.object, "hkaAnimationContainer")?)?;
        let refs = |a: &Array| self.array::<u64>(a, "hkRefPtr", 8);
        let skeletons = refs(&header.skeletons)?
            .into_iter()
            .map(|id| self.skeleton(id))
            .collect::<Result<_>>()?;
        let animations = refs(&header.animations)?
            .into_iter()
            .map(|id| self.spline(id))
            .collect::<Result<Vec<_>>>()?;
        let bindings = refs(&header.bindings)?
            .into_iter()
            .map(|id| self.binding(id))
            .collect::<Result<Vec<_>>>()?;
        for binding in &bindings {
            let animation = animations
                .iter()
                .find(|a| a.item == binding.header.animation)
                .ok_or(HkxError::UnresolvedAnimation(binding.header.animation))?;
            let tracks = animation.header.animation.transform_tracks;
            let bindings = binding.transform_track_to_bone.len();
            if bindings != 0 && bindings != tracks as usize {
                return Err(HkxError::BindingCount {
                    id: animation.item,
                    tracks,
                    bindings,
                });
            }
        }
        Ok(Container {
            variants,
            variant,
            header,
            skeletons,
            animations,
            bindings,
        })
    }

    fn skeleton(&self, id: u64) -> Result<Skeleton<'a>> {
        let header: SkeletonHeader = read(self.bytes(id, "hkaSkeleton")?)?;
        let name = self.string(header.name)?;
        let parents: Vec<i16> = self.array(&header.parent_indices, "hkInt16", 2)?;
        let bones: Vec<Bone> = self.array(&header.bones, "hkaBone", 16)?;
        let bone_names = bones
            .iter()
            .map(|b| self.string(b.name))
            .collect::<Result<_>>()?;
        let reference_pose = self.array(&header.reference_pose, "hkQsTransform", 48)?;
        let reference_floats = self.array(&header.reference_floats, "hkReal", 4)?;
        if parents.len() != bones.len() || reference_pose.len() != bones.len() {
            return Err(HkxError::SkeletonSize {
                id,
                bones: bones.len(),
                parents: parents.len(),
                poses: reference_pose.len(),
            });
        }
        for (bone, &parent) in parents.iter().enumerate() {
            if parent != -1 && parent as usize >= bones.len() {
                return Err(HkxError::BoneParent { id, bone, parent });
            }
        }
        Ok(Skeleton {
            header,
            name,
            parents,
            bones,
            bone_names,
            reference_pose,
            reference_floats,
        })
    }

    fn binding(&self, id: u64) -> Result<Binding<'a>> {
        let header: BindingHeader = read(self.bytes(id, "hkaAnimationBinding")?)?;
        let skeleton_name = self.string(header.original_skeleton_name)?;
        let indices = |a: &Array| self.array(a, "hkInt16", 2);
        let transform_track_to_bone = indices(&header.transform_track_to_bone)?;
        let float_track_to_slot = indices(&header.float_track_to_slot)?;
        let partition_indices = indices(&header.partition_indices)?;
        Ok(Binding {
            header,
            skeleton_name,
            transform_track_to_bone,
            float_track_to_slot,
            partition_indices,
        })
    }

    fn motion(&self, id: u64) -> Result<ReferenceFrame> {
        let header: ReferenceFrameHeader =
            read(self.bytes(id, "hkaDefaultAnimatedReferenceFrame")?)?;
        let samples = self.array(&header.samples, "hkVector4", 16)?;
        Ok(ReferenceFrame { header, samples })
    }

    fn spline(&self, item: u64) -> Result<SplineAnimation<'a>> {
        let header: SplineHeader = read(self.bytes(item, "hkaSplineCompressedAnimation")?)?;
        let motion = header.animation.extracted_motion;
        let extracted_motion = (motion != 0).then(|| self.motion(motion)).transpose()?;
        let offsets = |a: &Array| self.array::<u32>(a, "hkUint32", 4);
        let block_offsets = offsets(&header.block_offsets)?;
        let float_block_offsets = offsets(&header.float_block_offsets)?;
        let transform_offsets = offsets(&header.transform_offsets)?;
        let float_offsets = offsets(&header.float_offsets)?;
        let data = self.bytes(header.data.item, "hkUint8")?;
        if block_offsets.len() != header.block_count as usize
            || float_block_offsets.len() != block_offsets.len()
        {
            return Err(HkxError::BlockCount {
                item,
                count: header.block_count,
                transforms: block_offsets.len(),
                floats: float_block_offsets.len(),
            });
        }
        if block_offsets.first() != Some(&0)
            || block_offsets.windows(2).any(|p| p[0] >= p[1])
            || block_offsets
                .last()
                .is_none_or(|&p| p as usize >= data.len())
        {
            return Err(HkxError::BlockOffsets(item));
        }
        Ok(SplineAnimation {
            item,
            header,
            extracted_motion,
            block_offsets,
            float_block_offsets,
            transform_offsets,
            float_offsets,
            data,
        })
    }
}
