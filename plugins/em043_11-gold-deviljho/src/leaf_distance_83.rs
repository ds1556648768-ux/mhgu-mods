/// Compile the verified leaf-local FZ 83 pattern with one action per band.
/// Return the remaining original bytes for the existing macro compiler.
/// Never parse a weighted root as an action. The supplied slot resolves a fully bound
/// same-image native action and must not supply placeholders for unsupported states.
pub fn leaf_distance<'a>(
    original: &'a [u8],
    exact_xyz_profile: Option<u8>,
    mut slot_for_action: impl FnMut((u8,u8)) -> Option<u8>,
) -> Option<([u8;80], &'a [u8])> {
    let profile = exact_xyz_profile?;
    let mut raw = original.strip_prefix(&[0x83,0,4])?;
    let mut out = [0u8;80];
    out[..7].copy_from_slice(&[0x11,0,0, 0x77,0,0,profile]);
    let mut at = 7;
    for band in 1..=5 {
        raw = raw.strip_prefix(&[0x83,band,0x05])?;
        let [group,slot,0, tail @ ..] = raw else { return None; };
        if band < 5 {
            out[at..at+3].copy_from_slice(&[0x77,1,band-1]);
            at += 3;
        } else {
            out[at..at+2].copy_from_slice(&[0x77,2]);
            at += 2;
        }
        // Match the team leaf compiler's direct native action request.
        // Do not add another macro frame inside a called source leaf.
        let private = slot_for_action((*group,*slot)).filter(|slot| *slot >= 128)?;
        out[at..at+6].copy_from_slice(&band_prefix(band-1));
        out[at+6..at+11].copy_from_slice(&[0,3,private,0x6f,255]);
        at += 11;
        raw = tail;
    }
    raw = raw.strip_prefix(&[0x83,255])?;
    out[at..].copy_from_slice(&[0x77,255,0x11,255]);
    Some((out,raw))
}
