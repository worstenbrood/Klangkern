use super::wire::Status;
use serde_json::{Value as JsonValue, json};

pub fn project(status: &Status, cpu: Option<f64>, configuration: Option<JsonValue>) -> JsonValue {
    let mut json = serde_json::to_value(status).expect("serializable wire status");
    json["cpuLoadPercent"] = json!(cpu);
    json["configuration"] = json!(configuration);
    json
}
