//! Shared visual ownership helpers. Scene time, no global hooks, no runtime ABI.
pub struct Timed<T> {
    pub value:T,
    left:f32,
}
impl<T> Timed<T> {
    pub fn new(value:T, frames:f32)->Self { Self { value, left:frames } }
    pub fn advance(&mut self, dt:f32)->bool {
        self.left -= dt.max(0.);
        self.left > 0.
    }
}

/// Replace the beam only after the new core has actually been submitted.
/// A stale length or a dead core cannot authorize a damaging segment.
pub fn fit_segment<T>(slot:&mut Option<(T,f32)>, span:f32, authored:f32,
    tolerance:f32, alive:impl Fn(&T)->bool, emit:impl FnOnce(f32)->Option<T>)->bool {
    if !(span.is_finite() && span>0. && authored.is_finite() && authored>0.) {
        *slot=None;
        return false;
    }
    if slot.as_ref().is_some_and(|(unit,scale)| alive(unit) && (*scale*authored-span).abs()<=tolerance.max(0.)) {
        return true;
    }
    let scale=span/authored;
    *slot=emit(scale).filter(|unit| alive(unit)).map(|unit|(unit,scale));
    slot.is_some()
}
