// Reuse the shared T126 state machine; this project owns only the
// phase/action, typed arrival tuple and the existing native scene adapter.
pub use crate::ds_sdk::transition::*;

// Values from port-kit/out/airship/event.json (23585d0, original 6:3).
pub(super) const ROUTE:Rule=Rule{phase:2,percent:40,from:1,to:2,terminal:160,
 hunter:[8214.599609375, -16.100000381469727, 10012.900390625],yaw:36800,actor:[8000.0, 0.0, 7000.0],next_phase:3};
