/// Insert the receipt at the precise branch of a team weighted selector.
/// It is an instruction-boundary transformation only; no seed, weights,
/// condition, distance predicate or callee from the team image are changed.
pub fn with_weighted_band_receipts(input:&[u8])->Option<Vec<u8>> {
    relocate_selector(input, Some)
}

/// Resolve only real call operands, never matching an opcode inside a weight.
fn relocate_selector(input:&[u8], mut resolve:impl FnMut(u8)->Option<u8>)->Option<Vec<u8>> {
    let head=[0x11,0,0,0x77,0,0,0];
    let tail=[0x77,255,0x11,255,255];
    let mut code=input.strip_prefix(&head)?.strip_suffix(&tail)?;
    let mut out=head.to_vec();
    for band in 0..5u8 {
        let start=if band<4 {&[0x77,1,band][..]}else{&[0x77,2][..]};
        code=code.strip_prefix(start)?;
        out.extend_from_slice(start);
        let pre=band_prefix(band);
        let already=code.starts_with(&pre);
        if already {code=code.strip_prefix(&pre)?;}
        out.extend_from_slice(&pre);
        let mut count=0;
        while let Some(op)=code.first() {
            let len=match (*op,code.get(1).copied()?) {
                (0x14,_) => 2,
                (0x02,0|255) => 2,
                (0x02,1) => 3,
                (0x77,1|2) if !already => break,
                (0x6f,255) if already => break,
                _=>return None,
            };
            out.extend_from_slice(code.get(..len)?);
            if *op==0x14 { *out.last_mut()?=resolve(code[1])?; }
            code=code.get(len..)?;
            count+=1;
        }
        if count==0 {return None;}
        if already {code=code.strip_prefix(&[0x6f,255])?;}
        out.extend_from_slice(&[0x6f,255]);
    }
    if !code.is_empty() {return None;}
    out.extend_from_slice(&tail);
    Some(out)
}
