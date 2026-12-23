//! FXR v5. Numeric fields remain raw words until an action or property selects
//! their interpretation. Parallel sections refer to one another by file offset.
mod curve;
mod records;
use crate::layout::{LayoutError, read, slice, table};
pub use curve::Curve;
pub use records::*;

#[derive(Debug, thiserror::Error)]
pub enum FxrError {
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error("invalid FXR section reference at {0:#x}")]
    Reference(u64),
    #[error("missing FXR property {index} of action {action}")]
    Property { action: i16, index: usize },
    #[error("invalid FXR property data")]
    Curve,
    #[error("unsupported FXR interpolation mode {0}")]
    Interpolation(u16),
}
pub type Result<T> = std::result::Result<T, FxrError>;

#[derive(Debug)]
pub struct Fxr<'a> {
    pub bytes: &'a [u8],
    pub header: Header,
    pub machines: Vec<List>,
    pub states: Vec<List>,
    pub transitions: Vec<Transition>,
    pub nodes: Vec<Node>,
    pub configs: Vec<Config>,
    pub actions: Vec<Action>,
    pub properties: Vec<Property>,
    pub modifiers: Vec<Modifier>,
    pub conditional_properties: Vec<Value>,
    pub field_lists: Vec<FieldList>,
    pub fields: Vec<u32>,
    pub references: Vec<u32>,
    pub external_values: Vec<u32>,
    pub blood_enablers: Vec<u32>,
}

impl Section {
    fn rows<T: for<'a> binrw::BinRead<Args<'a> = ()>>(
        self,
        bytes: &[u8],
        stride: u32,
    ) -> Result<Vec<T>> {
        Ok(table(bytes, self.offset.into(), self.count, stride)?)
    }
    fn range(self, at: u64, count: u32, stride: u64) -> Result<std::ops::Range<usize>> {
        if count == 0 {
            return Ok(0..0);
        }
        let relative = at
            .checked_sub(self.offset.into())
            .ok_or(FxrError::Reference(at))?;
        let first = relative / stride;
        let end = first + u64::from(count);
        if !relative.is_multiple_of(stride) || end > self.count.into() {
            return Err(FxrError::Reference(at));
        }
        Ok(first as usize..end as usize)
    }
}

impl<'a> Fxr<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let h: Header = read(slice(bytes, 0, 144)?)?;
        Ok(Self {
            bytes,
            machines: h.machines.rows(bytes, 16)?,
            states: h.states.rows(bytes, 16)?,
            transitions: h.transitions.rows(bytes, 96)?,
            nodes: h.nodes.rows(bytes, 48)?,
            configs: h.configs.rows(bytes, 32)?,
            actions: h.actions.rows(bytes, 64)?,
            properties: h.properties.rows(bytes, 40)?,
            modifiers: h.modifiers.rows(bytes, 32)?,
            conditional_properties: h.conditional_properties.rows(bytes, 24)?,
            field_lists: h.field_lists.rows(bytes, 16)?,
            fields: h.fields.rows(bytes, 4)?,
            references: h.references.rows(bytes, 4)?,
            external_values: h.external_values.rows(bytes, 4)?,
            blood_enablers: h.blood_enablers.rows(bytes, 4)?,
            header: h,
        })
    }

    pub fn config_actions(&self, c: &Config) -> Result<&[Action]> {
        let range = self.header.actions.range(c.actions, c.action_count, 64)?;
        Ok(&self.actions[range])
    }

    pub fn node_actions(&self, n: &Node) -> Result<&[Action]> {
        let range = self.header.actions.range(n.actions, n.action_count, 64)?;
        Ok(&self.actions[range])
    }

    pub fn action_fields(&self, a: &Action) -> Result<(&[u32], &[u32])> {
        let count = a
            .field_count
            .checked_add(a.secondary_field_count)
            .ok_or(FxrError::Reference(a.fields))?;
        let range = self.header.fields.range(a.fields, count, 4)?;
        Ok(self.fields[range].split_at(a.field_count as usize))
    }

    pub fn action_properties(&self, a: &Action) -> Result<(&[Property], &[Property])> {
        let count = a
            .property_count
            .checked_add(a.secondary_property_count)
            .ok_or(FxrError::Reference(a.properties))?;
        let range = self.header.properties.range(a.properties, count, 40)?;
        Ok(self.properties[range].split_at(a.property_count as usize))
    }

    pub fn curve(&self, value: &Value) -> Result<Curve<'_>> {
        let range = self.header.fields.range(value.offset, value.count, 4)?;
        Curve::new(value.flags, &self.fields[range])
    }
}
