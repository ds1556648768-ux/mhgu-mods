use std::{env,fs,path::Path};
use mhgu_monster_dsl::{emc::ImageLayout,emcasm};
include!(concat!(env!("OUT_DIR"),"/weights.rs"));
fn main() {
    let args=env::args_os().skip(1).collect::<Vec<_>>();
    if args.len()==4 && args[0]=="arc" {
        let old=fs::read(&args[1]).unwrap();
        let new=fs::read(&args[2]).unwrap();
        let _=ImageLayout::read(&new).unwrap();
        let mut changed=0;
        let assets=mhgu_resource::arc::entries(&old).unwrap().into_iter().map(|e|{
            let mut data=e.unpack().unwrap();
            if e.name==r"enemy\cmd_tbl\em043_11_cmdtbl" && data.starts_with(b"EMC\0") {data=new.clone();changed+=1;}
            mhgu_resource::arc::Asset{name:e.name.to_string(),kind:e.kind,data}
        }).collect::<Vec<_>>();
        assert_eq!(changed,1);
        let out=mhgu_resource::arc::encode(&assets).unwrap();
        for (e,original) in mhgu_resource::arc::entries(&out).unwrap().into_iter().zip(&assets) {
            assert_eq!(e.unpack().unwrap(),original.data);
        }
        println!("ARC {} entries; only registered Commands replaced, {} bytes",assets.len(),out.len());
        fs::write(&args[3],out).unwrap();return;
    }
    assert_eq!(args.len(),2);
    if args[0]=="weights" {
        let slots=args[1].to_str().unwrap().split(',').map(|v|v.parse::<u8>().unwrap()).collect::<Vec<_>>();
        assert_eq!(slots.len(),32);
        let mut code=Vec::new(); weighted_selector(&mut code,&slots);
        println!("{}",code.iter().map(|v|format!("{v:02x}")).collect::<String>());
        return;
    }
    let source=fs::read_to_string(&args[0]).unwrap();
    let (kind,data)=emcasm::assemble(&source).unwrap();
    assert_eq!(kind,0x0b2b);
    let layout=ImageLayout::read(&data).unwrap();
    let exact=emcasm::disassemble(kind,&data).unwrap();
    assert_eq!(emcasm::assemble(&exact).unwrap().1,data);
    println!("native checked GU rEnemyCmd: tbl0={} tbl1={} bytes={}",layout.slots[0].len(),layout.slots[1].len(),data.len());
    fs::write(Path::new(&args[1]),data).unwrap();
}
