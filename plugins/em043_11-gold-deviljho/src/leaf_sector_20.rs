/// FZ 0x20 ordered sector prefix: exact unsigned Q16 upper edges.
/// Return the original arm bodies and the continuation after 20:3.
pub fn decode(mut raw: &[u8]) -> Option<(Vec<(Option<u16>, &[u8])>, &[u8])> {
    raw = raw.strip_prefix(&[0x20, 0])?;
    let (&count, mut rest) = raw.split_first()?;
    if count < 2 { return None; }
    let mut arms = Vec::with_capacity(usize::from(count)+1);
    let mut previous = None;
    for i in 0..=count {
        let upper = if i < count {
            let [0x20, 1, n, tail @ ..] = rest else { return None; };
            let upper = u16::from(*n)<<8;
            if previous.is_some_and(|last| upper<=last) {return None;}
            previous = Some(upper);
            rest = tail;
            Some(upper)
        } else {
            rest = rest.strip_prefix(&[0x20,2])?;
            None
        };
        let start = rest;
        let mut distance_open = false;
        loop {
            match rest {
                [0x05,_,_,0, tail @ ..] => rest=tail,
                [0x83,0,4,tail @ ..] if !distance_open => {distance_open=true;rest=tail;},
                [0x83,255,tail @ ..] if distance_open => {distance_open=false;rest=tail;},
                [0x83,1..=5,tail @ ..] if distance_open => rest=tail,
                [0x20,1..=3,..] if !distance_open => break,
                _ => return None,
            }
        }
        let body = &start[..start.len()-rest.len()];
        if body.is_empty() {return None;}
        arms.push((upper,body));
    }
    Some((arms,rest.strip_prefix(&[0x20,3])?))
}

/// Case zero is reserved for missing projection evidence. Each matching case
/// runs its original arm followed by the original continuation.
pub fn lower<E>(
    arms: Vec<(Option<u16>, &[u8])>,
    suffix: &[u8],
    query: u8,
    mut lower_complete_leaf: impl FnMut(&[u8]) -> Result<Vec<u8>, E>,
) -> Result<Vec<u8>, E> {
    let mut code = vec![0x6f, 0, query];
    for (index, (_, body)) in arms.into_iter().enumerate() {
        let mut source = body.to_vec();
        source.extend_from_slice(suffix);
        let mut compiled = lower_complete_leaf(&source)?;
        let terminator = compiled.pop();
        debug_assert_eq!(terminator, Some(255));
        code.extend([0x6f, 1, (index + 1) as u8]);
        code.extend(compiled);
    }
    code.extend([0x6f, 255, 255]);
    Ok(code)
}
