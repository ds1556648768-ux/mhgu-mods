//! Shared original 3:14/15 aerial controller. No speculative skip or auto completion.
//! Source states only advance on native clips and exact source crossing/wrap; the
//! caller supplies world admission, movement, body host and final landing receipts.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Route{Fourteen,Fifteen}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Phase{Takeoff,Hover,World,Recovery,Body,Land,Complete}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Sample{pub row:u16,pub frame:f32,pub next:f32,pub end:f32,pub blend:f32,pub ended:bool}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Events{pub next_row:Option<u16>,pub flying:bool,pub world_launch:Option<u16>,pub steer_units:u16,pub forward:f32,pub body:Option<u16>,pub completed:bool}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Fault{InvalidSample,WrongClip,MissingWorld,MissingBody}
pub struct Controller{route:Route,phase:Phase,cycles:i8,launched:bool,previous:Option<f32>,tick_budget:f32,world_pending:bool,body_pending:bool}
impl Controller{
 pub const fn new(route:Route)->Self{Self{route,phase:Phase::Takeoff,cycles:2,launched:false,previous:None,tick_budget:0.,world_pending:false,body_pending:false}}
 pub fn row(&self)->u16{match(self.route,self.phase){(_,Phase::Takeoff)=>10,(_,Phase::Hover)=>49,(Route::Fourteen,Phase::World)=>51,(Route::Fifteen,Phase::World)=>50,(Route::Fourteen,Phase::Recovery)=>45,(Route::Fifteen,Phase::Recovery)=>40,(Route::Fourteen,Phase::Body)=>53,(Route::Fifteen,Phase::Body)=>54,(_,Phase::Land|Phase::Complete)=>17}}
 pub fn phase(&self)->Phase{self.phase}
 pub fn confirm_world_spawn(&mut self){self.world_pending=false}
 pub fn confirm_body_end(&mut self){self.body_pending=false}
 fn advance(&mut self,phase:Phase,e:&mut Events){self.phase=phase;self.previous=None;self.tick_budget=0.;self.launched=false;e.next_row=Some(self.row());if phase==Phase::Body{self.body_pending=true;e.body=Some(self.row());}}
 pub fn tick(&mut self,s:Sample)->Result<Events,Fault>{
  if s.row!=self.row(){return Err(Fault::WrongClip)}
  let expected=match s.row{10=>96.,49=>122.,51=>70.,50=>286.,45=>42.,40=>64.,53=>134.,54=>116.,17=>196.,_=>return Err(Fault::WrongClip)};
  if ![s.frame,s.next,s.end,s.blend].iter().all(|v|v.is_finite())||s.frame<0.||s.frame>s.end||(s.end-expected).abs()>1.{return Err(Fault::InvalidSample)}
  if self.world_pending{return Err(Fault::MissingWorld)}
  let crossing=|p:f32|s.blend==0.&&s.frame<=p&&s.next>p;
  let next_end=s.next.min(expected);
  let mut e=Events{next_row:None,flying:match self.phase{Phase::Takeoff=>s.frame>=46.,Phase::Land=>s.frame<70.,Phase::Complete=>false,_=>true},world_launch:None,steer_units:0,forward:0.,body:None,completed:false};
  if self.phase==Phase::Complete{e.completed=true;return Ok(e)}
  if self.previous==Some(s.frame){return Ok(e)}
  let wrap=self.previous.is_some_and(|p|s.frame<p);
  if wrap&&!matches!(s.row,49|51){return Err(Fault::InvalidSample)}
  self.previous=Some(s.frame);
  let delta=if s.next>=s.frame{next_end-s.frame}else if matches!(s.row,49|51){expected-s.frame+s.next}else{return Err(Fault::InvalidSample)};
  if delta<0.{return Err(Fault::InvalidSample)}
  self.tick_budget+=delta;
  let ticks=(self.tick_budget/2.)as u16;self.tick_budget-=2.*f32::from(ticks);
  let ended=s.ended&&s.blend==0.;
  match self.phase{
   Phase::Takeoff=>if ended{self.advance(Phase::Hover,&mut e)},
   Phase::Hover=>if crossing(match self.route{Route::Fourteen=>40.,Route::Fifteen=>106.}){self.cycles=if self.route==Route::Fourteen{2}else{0};self.advance(Phase::World,&mut e)},
   Phase::World=>{
    if wrap{if !self.launched{return Err(Fault::MissingWorld)}self.cycles-=1;self.launched=false}
    let (marker,id,cap)=match self.route{Route::Fourteen=>(20.,42,1024u16),Route::Fifteen=>(24.,44,256u16)};
    // One real event per loop occurrence, including the final partial cycle.
    if !self.launched&&crossing(marker){self.launched=true;self.world_pending=true;e.world_launch=Some(id)}
    e.steer_units=cap.saturating_mul(ticks);
    if self.route==Route::Fourteen&&self.cycles>0&&s.frame>=24.&&s.frame<60.{e.steer_units=e.steer_units.saturating_mul(2)}
    if self.route==Route::Fifteen&&s.frame>=20.{e.forward=7.5*f32::from(ticks)}
    if (self.route==Route::Fourteen&&self.cycles<=0&&crossing(46.))||(self.route==Route::Fifteen&&ended){if !self.launched{return Err(Fault::MissingWorld)}self.advance(Phase::Recovery,&mut e)}
   },
   Phase::Recovery=>if ended{self.advance(Phase::Body,&mut e)},
   Phase::Body=>if ended{if self.body_pending{return Err(Fault::MissingBody)}self.advance(Phase::Land,&mut e)},
   Phase::Land=>if s.frame>=146.{self.phase=Phase::Complete;e.completed=true},
   Phase::Complete=>{}
  }
  Ok(e)
 }
}
