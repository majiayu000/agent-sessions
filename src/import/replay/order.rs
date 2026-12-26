use super::{LineErrorKind, NativeMessage, Value, invalid};

// Move requested messages to the end, preserving survivor order and the
// first occurrence of each requested ID. The lookup is bounded by live rows,
// not by the (potentially much longer) order list.
pub(super) fn reorder(rows: &mut Vec<NativeMessage>, ids: &[Value]) -> Result<(), LineErrorKind> {
    // A handful of requests does not justify indexing the entire transcript.
    if ids.len() <= 8 {
        let mut ordered = Vec::new();
        for id in ids {
            let id = id.as_str().ok_or_else(|| invalid("orderIds"))?;
            if let Some(index) = rows
                .iter()
                .position(|r| r.value.get("id").and_then(Value::as_str) == Some(id))
            {
                ordered.push(rows.remove(index));
            }
        }
        rows.extend(ordered);
        return Ok(());
    }
    let mut positions: std::collections::HashMap<_, _> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| Some((r.value.get("id")?.as_str()?, i)))
        .collect();
    let mut ranks = vec![None; rows.len()];
    let mut count = 0;
    for id in ids {
        let id = id.as_str().ok_or_else(|| invalid("orderIds"))?;
        if let Some(index) = positions.remove(id) {
            ranks[index] = Some(count);
            count += 1;
        }
    }
    drop(positions);
    if count == 0 {
        return Ok(());
    }
    let mut scan = ranks.iter();
    let mut ordered: Vec<_> = std::iter::repeat_with(|| None).take(count).collect();
    for (row, rank) in rows
        .extract_if(.., |_| scan.next().is_some_and(Option::is_some))
        .zip(ranks.iter().flatten())
    {
        ordered[*rank] = Some(row);
    }
    rows.extend(ordered.into_iter().flatten());
    Ok(())
}
