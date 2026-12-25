/// Native 0x6f query result is the one-based index in the full seven-table
/// directory. Unlinked cases never fall back to another source table.
fn link_state3(states:&mut Vec<Vec<u8>>, macros:&mut Vec<Vec<u8>>,
               entries:&[(u8,u8)], valid:u8, query:u8)->Option<u8> {
    if entries.is_empty() {return None;}
    let id=u8::try_from(states.len()).ok()?;
    let mut caller=vec![0x6f,0,valid,0x6f,1,1,0x6f,0,query];
    let mut added=Vec::new();
    let mut previous=0;
    for &(case,state) in entries {
        if case<=previous || case>7 {return None;}
        previous=case;
        let body=states.get(usize::from(state))?;
        let position=added.iter().position(|v|v==body).unwrap_or_else(|| {
            added.push(body.clone());
            added.len()-1
        });
        let index=u8::try_from(macros.len()+position).ok()?;
        caller.extend([0x6f,1,case,0x14,index]);
    }
    caller.extend([0x6f,255,0x6f,255,255]);
    macros.extend(added);
    states.push(caller);
    Some(id)
}
