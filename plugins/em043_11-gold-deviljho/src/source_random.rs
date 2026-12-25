//! Original gameplay RNG step (818FE0BE). Same transform as the team
//! Voljang and Howling Zinogre content. A GU hunt scopes the two streams
//! across its em155 instances; unrelated Frontier systems do not run in GU.
#[derive(Clone, Copy)]
pub struct SourceStreams([u16;2]);
impl SourceStreams {
    // Source 818FE0AE initializes mode-0 from one low-byte entropy sample.
    pub const fn new(initial: u8)->Self {Self([initial as u16;2])}
    fn draw(&mut self,index:usize)->u16 {
        self.0[index]=((176 * u32::from(self.0[index].max(1))) % 0xff53) as u16;
        self.0[index]
    }

    /// Source 8182BB80 may publish mode1 on top of the admitted initial
    /// mode0 draw. Both original advancements count even if only the later
    /// word remains visible to the action-local selector.
    pub fn admitted_original_word(&mut self,initial_mode0:bool,setter_mode1:bool)->Option<u16> {
        let first=initial_mode0.then(||self.draw(0));
        setter_mode1.then(||self.draw(1)).or(first)
    }
}

#[cfg(feature="source-main")]impl SourceStreams{pub(crate) fn checkpoint48(self)->u32{u32::from(self.0[0])|(u32::from(self.0[1])<<16)}}
#[cfg(feature="source-main")]impl SourceStreams{pub(crate) fn resume48(v:u32)->Option<Self>{let a=v as u16;let b=(v>>16)as u16;(a<0xff53&&b<0xff53).then_some(Self([a,b]))}}
