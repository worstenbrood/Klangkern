use serde_json::{Map, Value, json};

pub(super) fn delta(previous: Option<&Value>, current: &Value) -> Option<Value> {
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
    let fields = changed(previous, current, true);
    let mut channels = Vec::new();
    if let (Some(before), Some(after)) = (before, after) {
        for (before, after) in before.iter().zip(after) {
            if before["id"] != after["id"] {
                return Some(current.clone());
            }
            let mut fields = changed(before, after, false);
            if !fields.is_empty() {
                fields.insert("id".into(), after["id"].clone());
                channels.push(fields);
            }
        }
    }
    match (fields.is_empty(), channels.is_empty()) {
        (true, true) => None,
        (_, true) => Some(json!({"delta": fields})),
        _ => Some(json!({"delta": fields, "channelChanges": channels})),
    }
}

fn changed(previous: &Value, current: &Value, skip_channels: bool) -> Map<String, Value> {
    current
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| {
            !(skip_channels && *key == "channels") && previous.get(*key) != Some(*value)
        })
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
        assert_eq!(delta(None, &before), Some(before.clone()));
        assert_eq!(delta(Some(&before), &before), None);
        assert_eq!(
            delta(Some(&before), &after),
            Some(json!({
                "delta": {}, "channelChanges": [{"id": 1, "gain": 2, "mute": false}]
            }))
        );
        let offline = json!({"configuration": {"audio": 2}});
        assert_eq!(delta(Some(&after), &offline), Some(offline));
    }
}
