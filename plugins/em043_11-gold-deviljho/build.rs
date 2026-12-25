//! Transport the team compiler's actual trace binding records into the port.
//! The official report can be empty while the action evidence is missing.
use std::{collections::{BTreeMap, BTreeSet}, env, fs, path::PathBuf};
#[allow(dead_code)]
#[path="src/source_meter.rs"] mod source_meter;
#[allow(dead_code)]
#[path="src/source_rage.rs"] mod source_rage;
#[allow(dead_code)]
mod profile { include!("build/t126-inputs/host-readback.rs"); }
#[allow(dead_code)]
#[path="src/controller_route.rs"] mod controller_route;
#[allow(dead_code)]
mod emc_link {
    include!("build/t126-inputs/em155-true-selectors/em155-source-state3.rs");
    fn band_prefix(band:u8)->[u8;6] {[0x6f,0,224+band,0x6f,1,1]}
    include!("src/weighted_83_receipts.rs");
    pub fn link(out:&std::path::Path) {
        use crate::{controller_route::TableSlots,source_meter::SourceCombatMeter};
        use std::{fs,collections::BTreeSet};
        let dir=std::path::Path::new("build/t126-inputs/em155-true-selectors/generated");
        println!("cargo:rerun-if-changed={}",dir.display());
        let mut links=String::from("static STATE3_LINKS:&[(u16,&[u8])]=&[\n");
        let mut routed=BTreeSet::new();
        let mut bound=0;
        for (variant,bit) in [(false,false),(false,true),(true,false)] {
            let mut slots=TableSlots::default();
            slots.publish(variant,false);
            if bit {
                // Compile-time route readback uses the same acquisition and
                // lock publication as both held successors. No actor calls.
                let birth=slots.tables();
                slots.establish_target(Some(1));
                assert_eq!(slots.tables(),birth);
                slots.commit_target_lock(Some(1));
                assert_eq!(slots.tables(),[Some(248),Some(249),Some(250)]);
                // Static boundary readback only. The lock above is an input,
                // never an assertion that the native capture was observed.
                use crate::{profile::*,source_rage::{SourceRage,SourceRageCommit},
                    source_meter::SourceEntryOrder::PreludeSawActionPhaseZero};
                let mut rage=SourceRage::INITIAL;
                let mut meter=SourceCombatMeter::ORDINARY_INIT;
                let route=|r:SourceRage,m|slots.state3_table(r.flag_2726(),Some(m));
                assert_eq!(route(rage,meter),Some(249));
                // At 70% gain is 1, at 60% gain is 2. Pending waits for recovery.
                rage=rage.hit(1198,70,100,4,RAGE_THRESHOLD,&RAGE_GAINS);
                assert!(!rage.pending_aa8());
                rage=rage.hit(1,60,100,4,RAGE_THRESHOLD,&RAGE_GAINS);
                assert!(rage.can_begin(3,false,false,4) && !rage.can_begin(4,false,false,4));
                assert_eq!(route(rage,meter),Some(249));
                rage=rage.apply(SourceRageCommit::Begin{configured_duration:RAGE_DURATION,variant3:false});
                assert_eq!(route(rage,meter),Some(248));
                // Synthetic phase-zero inputs exercise the same meter arithmetic
                // without implying this action sequence occurs in the selector.
                for _ in 0..10 {
                    meter=meter.apply_ordinary_prelude((3,1),PreludeSawActionPhaseZero).unwrap();
                }
                assert_eq!((meter.current_a8c,route(rage,meter)),(850,Some(248)));
                meter=meter.apply_ordinary_prelude((3,2),PreludeSawActionPhaseZero).unwrap();
                assert_eq!((meter.current_a8c,route(rage,meter)),(800,Some(250)));
                println!("cargo:warning=em155 static locked route: 249 pending -> 248 at 850 -> 250 at 800");
                let mut miss=slots;
                miss.clear_target_and_publish(false);
                assert_eq!(miss.tables(),birth);
            }
            // Enumerate actual reachable tables in 2/3/4 order. Slot 3
            // short-circuits the meter and variant12 starts with empty 3/4.
            for (flag,value) in [(1,Some(801)),(0,None),(1,Some(800))] {
                let meter=value.map(|n|SourceCombatMeter{current_a8c:n,limit_a98:1600});
                let Some(table)=slots.state3_table(flag,meter) else {continue};
                assert!(routed.insert(table));
                let read=|ext:&str|fs::read(dir.join(format!("{table}-0.{ext}"))).unwrap();
                let order=read("order");
                let tickets=read("tickets");
                let mut selector=read("selector");
                selector.push(255);
                let mut called=BTreeSet::new();
                let body=relocate_selector(&selector,|id|{
                    let leaf=*order.get(usize::from(id))?;
                    called.insert(leaf);
                    Some(leaf)
                }).expect("original weighted selector and call order");
                assert_eq!(tickets.len(),160);
                assert_eq!(called,tickets.iter().copied().collect());
                let ready:BTreeSet<_>=called.into_iter().filter(|leaf|dir.join(format!("leaf-{leaf}.bin")).is_file()).collect();
                bound+=tickets.iter().filter(|leaf|ready.contains(*leaf)).count();
                links.push_str(&format!("({table},&{body:?}),\n"));
            }
        }
        assert_eq!(routed.into_iter().collect::<Vec<_>>(),[245,246,247,248,249,250,383]);
        links.push_str("];\n");
        fs::write(out.join("state3_links.rs"),links).unwrap();
        println!("cargo:warning=controller routes 7/7; {bound}/1120 tickets have compiled leaves");
    }
}
fn main() {
    println!("cargo:rerun-if-changed=build/t126-inputs/host-readback.rs");
    const REPORT: &str = "build/t126-inputs/em155-true-selectors/generated/bindings.txt";
    println!("cargo:rerun-if-changed={REPORT}");
    let directory=PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    const SHORT: &str = "build/t126-inputs/short-lane-46/bindings.txt";
    println!("cargo:rerun-if-changed={SHORT}");
    // The source executable and converted Motion0 both attest these entry
    // records. They constrain the team compiler's trace inputs but do not
    // replace a complete trace, native continuation, or the combat gate.
    emc_link::link(&directory);
    const STARTS: &str = "build/t126-inputs/em155-true-selectors/em155-static-motion-starts.tsv";
    println!("cargo:rerun-if-changed={STARTS}");
    let mut starts = BTreeMap::new();
    let rows = fs::read_to_string(STARTS).expect("source and converted Motion0 attestation");
    for row in rows.lines() {
        let values: Vec<u32> = row.split_whitespace().map(|v| v.parse().expect("static motion field")).collect();
        let [group, action, clip, start, incoming, outgoing, frames] = values[..] else {
            panic!("wrong static motion attestation schema");
        };
        assert!(group <= 255 && action <= 255 && clip <= u32::from(u16::MAX));
        assert!(start < frames && incoming <= 127 && outgoing <= 127);
        assert!(starts.insert((group, action), (clip, start, incoming, outgoing)).is_none());
    }
    const CONTINUATIONS: &str = "build/t126-inputs/em155-true-selectors/em155-static-motion-continuations.tsv";
    println!("cargo:rerun-if-changed={CONTINUATIONS}");
    // Attested source sequence only. Do not turn source-side clock crossover
    // evidence into an assumed GU attack marker.
    let mut sequences: BTreeMap<(u32,u32), Vec<(u32,u32,u32)>> = BTreeMap::new();
    for line in fs::read_to_string(CONTINUATIONS).expect("attested source continuations").lines() {
        let ns: Vec<u32> = line.split_whitespace().map(|v|v.parse().expect("continuation field")).collect();
        let [g,a,c,first,at] = ns[..] else { panic!("continuation schema"); };
        assert!(starts.contains_key(&(g,a)) && (at == 0 || at > first));
        sequences.entry((g,a)).or_default().push((c,first,at));
    }
    let extra="build/t126-inputs/em155-true-selectors/ordinary-handlers.tsv";
    println!("cargo:rerun-if-changed={extra}");
    let mut ordinary=BTreeMap::new();
    for line in fs::read_to_string(extra).expect("ordinary handler inventory").lines() {
        let numbers:Vec<u32>=line.split_whitespace().map(|n|n.parse().unwrap()).collect();
        let [slot,g,a,ref rest @ ..]=numbers[..] else {panic!("handler identity")};
        let start=match rest {
            []=>None,
            &[c,f,i,o]=>Some((c,f,i,o)),
            _=>panic!("ordinary start record"),
        };
        assert!((170..210).contains(&slot) && ordinary.insert((slot,g,a),start).is_none());
    }
    for (path, constant, output) in [(REPORT,"BINDINGS","native_motion_bindings.rs"),(SHORT,"SHORT_BINDINGS","short_motion_bindings.rs")] {
    let report=fs::read_to_string(path).expect("generated port-kit trace report");
    let mut sequence_rows: BTreeMap<(u32,u32),Vec<(u32,u32,u32)>> = BTreeMap::new();
    let mut first_sources = BTreeSet::new();
    let mut slots=BTreeSet::new();
    let mut typed=format!("const {constant}: &[Binding] = &[\n");
    for row in report.lines() {
        let mut fields=row.split_whitespace();
        let kind=fields.next();
        if !matches!(kind,Some("binding"|"handler")) { continue; }
        let args:Vec<u32>=fields.map(|s| s.parse().expect("trace binding number")).collect();
        if kind==Some("handler") {
            // Formal compiler custom handlers for source 1:8 and 1:9.
            // The legacy isolated trial also declares a different handler.
            if path!=REPORT { continue; }
            let [slot, group, action]=args[..] else { panic!("handler schema"); };
            assert!((128..=255).contains(&slot) && slots.insert(slot));
            let control_start = match (slot,group,action) {
                (240,1,5)|(241,1,6)=>Some((32,0,0,0)),
                (242,1,10)=>Some((36,0,2,0)),(243,1,11)=>Some((37,0,2,0)),
                (244,1,15)|(245,1,18)=>Some((1,0,0,0)),
                (246,1,16)=>Some((10,0,0,0)),
                (248,3,37)=>Some((26,0,0,0)),
                (247,3,47)=>Some((44,0,0,0)),
                (249,3,50)=>Some((46,0,0,0)),
                (250,3,31)=>Some((20,0,6,0)),
                (251,1,19)=>Some((10,0,0,0)),
                (252,3,33)|(253,3,54)=>Some((1,0,0,0)),
                (210..=215,3,62..=67) if slot-210==action-62=>Some((22,0,0,0)),
                (216,3,6)=>Some((137,0,4,0)),
                (217,3,76)=>Some((165,0,4,0)),
                (218,3,7)|(220,3,77)=>Some((138,0,2,4)),
                (219,3,8)|(221,3,78)=>Some((139,0,2,4)),
                (170..=209,_,_)=>match ordinary[&(slot,group,action)] {
                    None=>continue,
                    row=>row,
                },
                _=>None,
            };
            assert!(control_start.is_some() || matches!((slot, group, action), (230,1,8)|(231,1,9)|(232,3,32)|(233,1,21)|(234,1,22)|(235,1,23)|(238,3,35)|(239,3,36)),
                "unsupported original handler; unknown actions must stay unbound");
            let (clip,start,incoming,outgoing)=control_start.or_else(||starts.get(&(group,action)).copied())
                .expect("same-build movement attestation");
            let mut handoff=0;
            if (group,action)==(3,56) {
                let chain=&sequences[&(group,action)];
                assert_eq!(chain.as_slice(),&[(20,0,104),(58,0,0),(57,110,0)]);
                assert_eq!((clip,start),(chain[0].0,chain[0].1));
                handoff=chain[0].2;
                for (id,&(c,f,end)) in (208..=209).zip(&chain[1..]) {
                    assert!(slots.insert(id));
                    typed.push_str(&format!("Binding{{slot:{id},source:(3,56),clip:{c},start:{f},incoming:{},outgoing:0,handoff:{end},recovery_required:true}},\n",if c==57 {4} else {0}));
                }
            }
            typed.push_str(&format!(
                "Binding{{slot:{slot}, source:({group},{action}), clip:{clip}, start:{start}, incoming:{incoming}, outgoing:{outgoing}, handoff:{handoff}, recovery_required:true}},\n"));
            continue;
        }
        let [slot, group, action, clip, start, incoming, outgoing, handoff]=args[..] else {
            panic!("wrong port-kit trace schema");
        };
        assert!((128..=255).contains(&slot) && slots.insert(slot));
        assert!(group<=255 && action<=255 && clip<=u32::from(u16::MAX));
        assert!(incoming<=127 && outgoing<=127 && (handoff==0 || handoff>start));
        if sequences.contains_key(&(group, action)) {
            sequence_rows.entry((group, action)).or_default().push((clip,start,handoff));
        }
        // These verified M10 routes submit an original scripted continuation.
        // The run variants do so by the native remaining-distance condition,
        // not the terminal animation sample or an unconditional EMC resume.
        let recovery_required = starts.contains_key(&(group, action))
            || matches!((group, action), (1, 16 | 19 | 20));
        if let Some(expected) = starts.get(&(group, action)) {
            if first_sources.insert((group, action)) {
                assert_eq!((clip, start, incoming, outgoing), *expected,
                           "compiler action entry differs from same-build em155 Motion0 source");
            }
        }
        typed.push_str(&format!(
            "Binding{{slot:{slot}, source:({group},{action}), clip:{clip}, start:{start}, incoming:{incoming}, outgoing:{outgoing}, handoff:{handoff}, recovery_required:{recovery_required}}},\n"));
    }
    for (key, rows) in sequence_rows {
        let expected = &sequences[&key];
        assert_eq!(rows.len() % expected.len(), 0, "incomplete original action sequence {key:?}");
        // Source uses strict crossing of the source frame (prev <= F < next),
        // not the GU generic >= handoff. Validate sequence shape only; the
        // independently attested source clock still has to be adapted.
        assert!(rows.chunks_exact(expected.len()).all(|chunk|
            chunk.iter().zip(expected).all(|((clip,first,at),(exp_clip,exp_first,source_crossing))|
                clip == exp_clip && first == exp_first && (*at != 0) == (*source_crossing != 0))),
                "compiler action continuation differs from source motion fence {key:?}");
    }
    typed.push_str("];\n");
    fs::write(directory.join(output), typed).expect("typed trace output");
    }
}
