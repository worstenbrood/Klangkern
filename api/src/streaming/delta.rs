use serde_json::{Map, Value, json};

pub(super) fn delta(
    previous: Option<&Value>,
    current: &Value,
    compact_rack: bool,
) -> Option<Value> {
    let Some(previous) = previous else {
        return Some(current.clone());
    };
    let before = previous["channels"].as_array();
    let after = current["channels"].as_array();
    if before.map(Vec::len) != after.map(Vec::len)
        || previous["deviceProfile"] != current["deviceProfile"]
    {
        return Some(current.clone());
    }
    let rack = (compact_rack && previous["effectRack"] != current["effectRack"])
        .then(|| rack_delta(&previous["effectRack"], &current["effectRack"]))
        .flatten();
    let fields = changed(previous, current, |key| {
        key == "channels" || (key == "effectRack" && rack.is_some())
    });
    let mut channels = Vec::new();
    if let (Some(before), Some(after)) = (before, after) {
        for (before, after) in before.iter().zip(after) {
            if before["id"] != after["id"] {
                return Some(current.clone());
            }
            let mut fields = changed(before, after, |_| false);
            if !fields.is_empty() {
                fields.insert("id".into(), after["id"].clone());
                channels.push(fields);
            }
        }
    }
    if fields.is_empty() && channels.is_empty() && rack.is_none() {
        return None;
    }
    let mut update = json!({"delta": fields});
    if !channels.is_empty() {
        update["channelChanges"] = json!(channels);
    }
    if let Some(rack) = rack {
        update["rackDelta"] = rack;
    }
    Some(update)
}

fn rack_delta(previous: &Value, current: &Value) -> Option<Value> {
    let revision = current["revision"].as_u64()?;
    if revision <= previous["revision"].as_u64()? {
        return None;
    }
    let before = previous["slots"].as_array()?;
    let after = current["slots"].as_array()?;
    let before_routes = previous["routes"].as_array()?;
    let after_routes = current["routes"].as_array()?;
    if before.len() != after.len() || before_routes.len() != after_routes.len() {
        return None;
    }
    let mut update = json!({"revision": revision});
    let mut slots = Vec::new();
    for (index, (before, after)) in before.iter().zip(after).enumerate() {
        if before == after {
            continue;
        }
        let old_parameters = before["parameters"].as_array()?;
        let new_parameters = after["parameters"].as_array()?;
        let sparse_parameters = old_parameters.len() == new_parameters.len();
        let fields = changed(before, after, |key| {
            key == "parameters" && sparse_parameters
        });
        let mut change = json!({"index": index});
        if sparse_parameters && old_parameters != new_parameters {
            change["parameterChanges"] = json!(indexed_changes(old_parameters, new_parameters));
        }
        if !fields.is_empty() {
            change["fields"] = json!(fields);
        }
        slots.push(change);
    }
    if !slots.is_empty() {
        update["slots"] = json!(slots);
    }
    let routes = indexed_changes(before_routes, after_routes);
    if !routes.is_empty() {
        update["routeChanges"] = json!(routes);
    }
    Some(update)
}

fn indexed_changes<'a>(before: &[Value], after: &'a [Value]) -> Vec<(usize, &'a Value)> {
    before
        .iter()
        .zip(after)
        .enumerate()
        .filter_map(|(index, (before, after))| (before != after).then_some((index, after)))
        .collect()
}

fn changed(previous: &Value, current: &Value, skip: impl Fn(&str) -> bool) -> Map<String, Value> {
    current
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| !skip(key) && previous.get(*key) != Some(*value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_uses_last_delivered_snapshot_and_resets_on_layout_changes() {
        let before =
            json!({"deviceProfile": "A", "channels": [{"id": 1, "gain": 1, "mute": true}]});
        let after =
            json!({"deviceProfile": "A", "channels": [{"id": 1, "gain": 2, "mute": false}]});
        assert_eq!(delta(None, &before, true), Some(before.clone()));
        assert_eq!(delta(Some(&before), &before, true), None);
        assert_eq!(
            delta(Some(&before), &after, true),
            Some(json!({
                "delta": {}, "channelChanges": [{"id": 1, "gain": 2, "mute": false}]
            }))
        );
        let offline = json!({"configuration": {"audio": 2}});
        assert_eq!(delta(Some(&after), &offline, true), Some(offline));
    }

    #[test]
    fn rack_updates_include_only_edited_parameters_and_routes() {
        let before = json!({"effectRack": {
            "revision": 3, "slots": [{"kind": 7, "parameters": [0.2, 0.3]}, {"kind": 0, "parameters": []}],
            "routes": [1, 0]
        }});
        let mut after = before.clone();
        after["effectRack"]["revision"] = json!(5);
        after["effectRack"]["slots"][0]["parameters"][1] = json!(0.7);
        after["effectRack"]["routes"][1] = json!(9);
        assert_eq!(
            delta(Some(&before), &after, true),
            Some(json!({
                "delta": {}, "rackDelta": {"revision": 5, "slots": [{"index": 0, "parameterChanges": [[1, 0.7]]}],
                    "routeChanges": [[1, 9]]}
            }))
        );
        assert_eq!(
            delta(Some(&before), &after, false),
            Some(json!({"delta": after.clone()}))
        );
        assert_eq!(
            delta(Some(&after), &before, true),
            Some(json!({"delta": before.clone()}))
        );
        after["effectRack"]["slots"][0]["parameters"] = json!([0.5]);
        let update = delta(Some(&before), &after, true).unwrap();
        assert_eq!(
            update["rackDelta"]["slots"][0]["fields"]["parameters"],
            json!([0.5])
        );
    }
}
