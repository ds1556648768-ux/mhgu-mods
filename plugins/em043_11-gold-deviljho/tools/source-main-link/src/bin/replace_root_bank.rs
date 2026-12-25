//! Replace one named bank through the team's encoder; preserve every other compressed stream.
use std::{env,fs};
use mhgu_resource::arc::{entries,encode,Asset};
fn main(){
    let a:Vec<_>=env::args_os().skip(1).collect();
    if a.len()>=6 && a[0]=="append" {
        assert_eq!((a.len()-3)%3,0);
        let orig=fs::read(&a[1]).unwrap();let old=entries(&orig).unwrap();
        let assets:Vec<_>=a[3..].chunks_exact(3).map(|q|Asset{name:q[0].to_str().unwrap().into(),kind:u32::from_str_radix(q[1].to_str().unwrap(),16).unwrap(),data:fs::read(&q[2]).unwrap()}).collect();
        for (i,q) in assets.iter().enumerate(){assert!(!old.iter().any(|e|e.name==q.name&&e.kind==q.kind));assert!(!assets[..i].iter().any(|e|e.name==q.name&&e.kind==q.kind));}
        let fresh_arc=encode(&assets).unwrap();let fresh=entries(&fresh_arc).unwrap();
        let n=old.len()+fresh.len();let head=(12+80*n).next_multiple_of(0x8000);
        let mut out=orig[..12+80*old.len()].to_vec();out.resize(head,0);out[6..8].copy_from_slice(&u16::try_from(n).unwrap().to_le_bytes());
        for (i,e) in old.iter().chain(fresh.iter()).enumerate(){
            let row=12+i*80;
            if i>=old.len(){let from=12+(i-old.len())*80;out[row..row+76].copy_from_slice(&fresh_arc[from..from+76]);}
            let offset=u32::try_from(out.len()).unwrap();out[row+76..row+80].copy_from_slice(&offset.to_le_bytes());out.extend_from_slice(e.compressed);
        }
        fs::write(&a[2],&out).unwrap();let verify=fs::read(&a[2]).unwrap();let v=entries(&verify).unwrap();
        assert_eq!(v.len(),n);for (i,(b,c)) in old.iter().zip(&v).enumerate(){assert_eq!((b.name,b.kind,b.size,b.compressed),(c.name,c.kind,c.size,c.compressed));let row=12+80*i;assert_eq!(&orig[row..row+76],&verify[row..row+76]);}
        for(q,e)in assets.iter().zip(&v[old.len()..]){assert_eq!((&q.name[..],q.kind),(e.name,e.kind));assert_eq!(q.data,e.unpack().unwrap());}
        println!("{} existing ARC entries preserved bytewise; {} exact new entries",old.len(),assets.len());return;
    }

    assert!(matches!(a.len(),3|5));
    let orig=fs::read(&a[0]).unwrap();let replacement=fs::read(&a[1]).unwrap();
    let old=entries(&orig).unwrap();let (key,kind)=if a.len()==5{(a[3].to_str().unwrap(),u32::from_str_radix(a[4].to_str().unwrap(),16).unwrap())}else{(r"enemy\em043\em043_11\mot\em043_11_1",0x76820d81)};
    let indexed:Vec<_>=old.iter().enumerate().filter(|(_,e)|e.name==key&&e.kind==kind).collect();assert_eq!(indexed.len(),1);
    let (i,_)=indexed[0];let data=encode(&[Asset{name:key.into(),kind,data:replacement.clone()}]).unwrap();let fresh=entries(&data).unwrap();
    let head=(12+80*old.len()).next_multiple_of(0x8000);let mut out=orig[..head].to_vec();
    for (j,e) in old.iter().enumerate(){let r=if i==j{&fresh[0]}else{e};
      let p=12+j*80;let f=u32::from_le_bytes(out[p+72..p+76].try_into().unwrap());let offset=out.len();
      for (n,v) in [(68,r.compressed.len()),(72,(f&0xe0000000) as usize+r.size as usize),(76,offset)]{
        out[p+n..p+n+4].copy_from_slice(&u32::try_from(v).unwrap().to_le_bytes());
      }out.extend_from_slice(r.compressed);
    }
    fs::write(&a[2],&out).unwrap();
    let verify=fs::read(&a[2]).unwrap();let v=entries(&verify).unwrap();assert_eq!(old.len(),v.len());
    for (j,(b,c)) in old.iter().zip(&v).enumerate(){assert_eq!((b.name,b.kind),(c.name,c.kind));
       if j==i{assert_eq!(c.unpack().unwrap(),replacement)}else{assert_eq!(b.compressed,c.compressed);assert_eq!(b.unpack().unwrap(),c.unpack().unwrap())}
    }println!("{} members; {} untouched compressed members plus independently read exact named member",old.len(),old.len()-1);
}
