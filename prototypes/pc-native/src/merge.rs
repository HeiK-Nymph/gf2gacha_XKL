use serde_json::{json, Value};

fn time_of(row: &Value) -> Option<i64> {
    row.get("time").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
            .or_else(|| v.as_str()?.trim().parse::<i64>().ok())
    })
}

pub fn flatten_pages(pages: &Value) -> Vec<Value> {
    pages
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.get("data")?.get("list")?.as_array())
        .flatten()
        .cloned()
        .collect()
}

fn native_merge(new: &[Value], old: &[Value]) -> Option<Vec<Value>> {
    let tn: Vec<i64> = new.iter().map(time_of).collect::<Option<_>>()?;
    let to: Vec<i64> = old.iter().map(time_of).collect::<Option<_>>()?;
    if [&tn, &to]
        .iter()
        .any(|run| run.windows(2).any(|w| w[0] < w[1]))
    {
        return None;
    }
    let (mut i, mut j) = (0usize, 0usize);
    let mut out = Vec::with_capacity(new.len() + old.len());
    while i < new.len() || j < old.len() {
        let t = if j == old.len() || (i < new.len() && tn[i] >= to[j]) {
            tn[i]
        } else {
            to[j]
        };
        let first = i;
        let second = j;
        while i < new.len() && tn[i] == t {
            i += 1;
        }
        while j < old.len() && to[j] == t {
            j += 1;
        }
        let fresh = i - first;
        let stale = j - second;
        if fresh.max(stale) > 100 {
            return None;
        }
        for k in 0..fresh.max(stale) {
            out.push(if k < fresh {
                new[first + k].clone()
            } else {
                old[second + k].clone()
            });
        }
    }
    Some(out)
}

fn fallback_merge(new: &[Value], old: &[Value]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    let mut rows: Vec<(i64, Value)> = Vec::with_capacity(new.len() + old.len());
    for run in [new, old] {
        let mut previous: Option<i64> = None;
        let mut order: i64 = -1;
        for row in run {
            let t = time_of(row).unwrap_or(0);
            if previous != Some(t) {
                order = 0;
            } else {
                order += 1;
            }
            previous = Some(t);
            let fake_id = t.saturating_mul(100).saturating_add(order);
            if seen.insert(fake_id) {
                rows.push((t, row.clone()));
            }
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    rows.into_iter().map(|(_, row)| row).collect()
}

pub fn merge_rows(new: &[Value], old: &[Value]) -> Vec<Value> {
    native_merge(new, old).unwrap_or_else(|| fallback_merge(new, old))
}

pub fn pages(rows: &[Value]) -> Value {
    if rows.is_empty() {
        return json!([]);
    }
    Value::Array(
        rows.chunks(6)
            .map(|page| json!({"code":0,"message":"OK","data":{"list":page,"next":""}}))
            .collect(),
    )
}

pub fn merge_pages(new_pages: &Value, old_pages: &Value) -> Value {
    let new = flatten_pages(new_pages);
    let old = flatten_pages(old_pages);
    pages(&merge_rows(&new, &old))
}

#[test]
fn merge_semantics() {
    let rows = |ts: &[i64]| -> Vec<Value> {
        ts.iter().map(|t| json!({"item":1,"time":t})).collect()
    };
    // Overlapping same-second draws keep new first, then old extras.
    let out = merge_rows(&rows(&[7, 5, 5, 6]), &rows(&[5, 5, 5]));
    let ts: Vec<i64> = out.iter().map(|r| r["time"].as_i64().unwrap()).collect();
    assert_eq!(ts, vec![7, 6, 5, 5, 5]);
    // Non-descending input falls back to fakeId dedupe (stable time sort).
    let out = merge_rows(&rows(&[1, 2]), &rows(&[2, 3]));
    let ts: Vec<i64> = out.iter().map(|r| r["time"].as_i64().unwrap()).collect();
    assert_eq!(ts, vec![3, 2, 1]);
    // More than 100 draws in one second falls back without dropping draws.
    let hundred = vec![5i64; 101];
    let out = merge_rows(&rows(&hundred), &[]);
    assert_eq!(out.len(), 101);
    // Empty inputs.
    assert!(merge_rows(&[], &[]).is_empty());
    assert_eq!(merge_pages(&json!([]), &json!([])), json!([]));
    // Rebuilds pagination of six.
    let built = pages(&rows(&[9, 8, 7, 6, 5, 4, 3]));
    assert_eq!(built.as_array().unwrap().len(), 2);
    assert_eq!(built[0]["data"]["list"].as_array().unwrap().len(), 6);
    assert_eq!(built[1]["data"]["list"].as_array().unwrap().len(), 1);
}
