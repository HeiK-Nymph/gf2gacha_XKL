// Input is two contiguous runs (new first), each newest first. For each
// timestamp the first N old draws overlap N fresh draws, in original order.
// Reject inputs where the Python fakeId (time * 100 + index) can collide.
fn merge(times: &[i64], split: usize, out: &mut [u32]) -> Option<usize> {
    let (new, old) = times.split_at(split);
    if [new, old].iter().any(|run| run.windows(2).any(|p| p[0] < p[1])) {
        return None;
    }
    let (mut i, mut j, mut n) = (0, split, 0);
    while i < split || j < times.len() {
        let t = if j == times.len() || (i < split && times[i] >= times[j]) {
            times[i]
        } else { times[j] };
        let first = i;
        let second = j;
        while i < split && times[i] == t { i += 1; }
        while j < times.len() && times[j] == t { j += 1; }
        let count = (i-first).max(j-second);
        if count > 100 { return None; }
        for k in 0..count {
            out[n] = if first+k < i { first+k } else { second+k } as u32;
            n += 1;
        }
    }
    Some(n)
}

// Caller supplies non-overlapping arrays of len elements for this call.
#[no_mangle]
pub unsafe extern "C" fn merge_indices(input: *const i64, len: usize, split: usize, out: *mut u32) -> isize {
    if split > len || len > u32::MAX as usize || input.is_null() || out.is_null() { return -1; }
    merge(std::slice::from_raw_parts(input, len), split,
          std::slice::from_raw_parts_mut(out, len)).map_or(-1, |n| n as isize)
}

#[test]
fn overlap() {
    let mut out = [0; 7];
    assert_eq!(merge(&[7,5,5,6,5,5,5],3,&mut out), Some(5));
    assert_eq!(&out[..5], &[0,3,1,2,6]);
    assert_eq!(merge(&[1,2],2,&mut out), None);
    assert_eq!(merge(&[1;101],101,&mut out), None);
}
