use axum::{Router, http::StatusCode};
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, header},
};
use serde_json::{Value, json};
use tower::ServiceExt;

mod sandbox;
use sandbox::Sandbox;

#[tokio::test]
async fn windows_vst3_switch_persists_without_removing_saved_routes() {
    let sandbox = Sandbox::new().await;
    let path = sandbox.0.join("audio-config.json");
    let patchbays = json!({"USB-0":{"effects":{"routes":[9]}}});
    tokio::fs::write(&path, json!({"patchbays": patchbays, "windowsVst3Kinds": [9]}).to_string())
        .await.unwrap();
    let router = sandbox.router();
    let (status, body) = send(
        &router, Method::PUT, "/api/settings/vst3/windows", json!({"enabled": false}),
    ).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["windowsVst3Enabled"], false);
    let stored: Value = serde_json::from_slice(&tokio::fs::read(path).await.unwrap()).unwrap();
    assert_eq!(stored["windowsVst3Enabled"], false);
    assert_eq!(stored["windowsVst3Kinds"], json!([9]));
    assert_eq!(stored["patchbays"], patchbays);
    let (_, audio) = send(&sandbox.router(), Method::GET, "/api/settings/audio", Value::Null).await;
    assert_eq!(audio["windowsVst3Enabled"], false);
}

async fn send(router: &Router, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn existing_configuration_and_presets_survive_writes() {
    let sandbox = Sandbox::new().await;
    let previous_id = "66ca3dfd-eb52-4a05-883e-5a81c5b07a86";
    let config_file = sandbox.0.join("audio-config.json");
    tokio::fs::write(&config_file, json!({
        "device": {"id":"USB-0","pcm":"hw:USB,0","label":"USB","capture":true,"playback":true,
            "revision":null,"sampleRate":48000,"bufferSize":256,"bitDepth":0},
        "portProfiles": {"USB-0":{"capture":{"1":""},"playback":{"1":"system:playback_1"}}},
        "patchbays": {"USB-0":{"mixer":{"outputSources":{"1":0}},"unknownFuturePatchbay":{"keep":true}}},
        "presets": {(previous_id): {"name":"Legacy","savedAt":"2025-01-01T00:00:00+00:00","audio":null,
            "mixer":null,"effects":{"captureChannels":1,"rack":null}}},
        "vst3":null,
    }).to_string()).await.unwrap();
    let router = sandbox.router();
    let (_, audio) = send(&router, Method::GET, "/api/settings/audio", Value::Null).await;
    assert_eq!(audio["selected"], "USB-0");
    let (_, presets) = send(&router, Method::GET, "/api/presets", Value::Null).await;
    assert_eq!(presets[0]["id"], previous_id);
    assert_eq!(
        presets[0]["sections"],
        json!({"audio":false,"mixer":false,"effects":true})
    );

    let (status, new) = send(
        &router,
        Method::POST,
        "/api/presets",
        json!({"name":"  Audio  ","audio":true}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(new["name"], "Audio");
    let path = format!("/api/presets/{}", new["id"].as_str().unwrap());
    assert_eq!(
        send(&router, Method::DELETE, &path, Value::Null).await.0,
        StatusCode::NO_CONTENT
    );
    let config: Value =
        serde_json::from_slice(&tokio::fs::read(config_file).await.unwrap()).unwrap();
    assert_eq!(
        config["portProfiles"]["USB-0"]["playback"]["1"],
        "system:playback_1"
    );
    assert_eq!(
        config["patchbays"]["USB-0"]["unknownFuturePatchbay"]["keep"],
        true
    );
    assert_eq!(config["presets"][previous_id]["name"], "Legacy");
}

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::engine::wire::{
        Ack, ChannelStatus, Control, Error, Rack, RackSlot, Reply, Request, Status, channel_update,
        reply, request,
    };
    use prost::Message;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::UnixListener,
    };

    #[tokio::test]
    async fn engine_ipc_routes_rack_and_preset_recovery() {
        let sandbox = Sandbox::new().await;
        let listener = UnixListener::bind(sandbox.0.join("engine.sock")).unwrap();
        let server = tokio::spawn(async move {
            let mut reject_gain = false;
            let mut status = Status {
                sample_rate: 48000,
                buffer_size: 256,
                capture_bits: Some(32),
                device_profile: Some("USB-0".into()),
                capture_ports: vec!["system:capture_1".into()],
                playback_ports: vec!["system:playback_1".into()],
                channels: vec![ChannelStatus {
                    id: 1,
                    gain: 1.0,
                    volume: 1.0,
                    mute: true,
                    source: 1,
                    ..Default::default()
                }],
                effect_rack: Some(Rack {
                    revision: 1,
                    slots: vec![RackSlot::default(); crate::engine::limits::RACK_SLOTS as usize],
                    routes: vec![0; 8],
                }),
                effect_plugins: vec![crate::engine::wire::Plugin {
                    kind: 1,
                    format: "internal".into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let len = socket.read_u32().await.unwrap();
                let mut bytes = vec![0; len as usize];
                socket.read_exact(&mut bytes).await.unwrap();
                let operation = Request::decode(&*bytes).unwrap().operation.unwrap();
                let result = match operation {
                    request::Operation::Status(_) => reply::Result::Status(status.clone()),
                    request::Operation::Channel(update) => {
                        let channel = &mut status.channels[0];
                        match (update.control(), update.value.unwrap()) {
                            (Control::Gain, channel_update::Value::Level(1.0)) if reject_gain => {
                                reject_gain = false;
                                respond(
                                    &mut socket,
                                    reply::Result::Error(Error::InvalidRequest.into()),
                                )
                                .await;
                                continue;
                            }
                            (Control::Gain, channel_update::Value::Level(level)) => {
                                channel.gain = level;
                                reject_gain = level == 0.25;
                            }
                            (Control::Mute, channel_update::Value::Enabled(mute)) => {
                                channel.mute = mute
                            }
                            (Control::Source, channel_update::Value::Selection(source)) => {
                                channel.source = source
                            }
                            (control, value) => {
                                panic!("Unexpected control {control:?} with value {value:?}")
                            }
                        }
                        reply::Result::Ack(Ack { revision: None })
                    }
                    request::Operation::Rack(mut rack) => {
                        let live = status.effect_rack.as_mut().unwrap();
                        assert_eq!(rack.revision, live.revision);
                        rack.revision += 1;
                        *live = rack.clone();
                        reply::Result::Ack(Ack {
                            revision: Some(rack.revision),
                        })
                    }
                    request::Operation::Vst3Catalog(_) => panic!("Unexpected catalog update"),
                };
                respond(&mut socket, result).await;
            }
        });
        let config_path = sandbox.0.join("audio-config.json");
        tokio::fs::write(&config_path, br#"{"device":{"id":"USB-0"}}"#)
            .await
            .unwrap();
        let runtime_path = sandbox.0.join("audio-runtime.json");
        tokio::fs::write(
            &runtime_path,
            br#"{"active":"USB-0","lastGood":{"id":"USB-0"}}"#,
        )
        .await
        .unwrap();
        let router = sandbox.router();
        let (code, snapshot) = send(&router, Method::GET, "/api/status", Value::Null).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(snapshot["captureBits"], 32);
        assert!(snapshot["playbackBits"].is_null());
        assert_eq!(snapshot["channels"][0]["inputPeak"].as_f64(), Some(0.0));
        assert!(snapshot["channels"][0]["capturePort"].is_null());

        let (code, _) = send(
            &router,
            Method::PUT,
            "/api/channels/1/source",
            json!({"value":0}),
        )
        .await;
        assert_eq!(code, StatusCode::OK);
        let mut rack = snapshot["effectRack"].clone();
        rack["routes"][0] = json!(17);
        rack["slots"][0] = json!({"kind":1,"parameters":[3.0],"colorHue":0});
        let empty_slot = rack["slots"][1].clone();
        let settings_path = "/api/settings/effects/rack";
        assert_eq!(
            send(&router, Method::PUT, settings_path, json!({"limit": 65})).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            send(&router, Method::PUT, settings_path, json!({"limit": 1})).await.0,
            StatusCode::OK
        );
        let (_, settings) = send(&sandbox.router(), Method::GET, "/api/settings/audio", Value::Null).await;
        assert_eq!(settings["effectRackLimit"], 1);
        let mut oversized = rack.clone();
        oversized["slots"][1] = json!({"kind":1,"bypass":true,"parameters":[3.0]});
        assert_eq!(
            send(&router, Method::PUT, "/api/effects/rack", oversized).await.0,
            StatusCode::CONFLICT
        );
        let mut invalid_rack = rack.clone();
        invalid_rack["slots"][0]["colorHue"] = json!(360);
        assert_eq!(
            send(&router, Method::PUT, "/api/effects/rack", invalid_rack)
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        let (code, ack) = send(&router, Method::PUT, "/api/effects/rack", rack).await;
        assert_eq!(
            (code, ack),
            (StatusCode::OK, json!({"ok":true,"revision":2}))
        );
        let config: Value =
            serde_json::from_slice(&tokio::fs::read(&config_path).await.unwrap()).unwrap();
        assert_eq!(
            config["patchbays"]["USB-0"]["mixer"]["outputSources"]["1"],
            0
        );
        assert_eq!(config["patchbays"]["USB-0"]["effectRack"]["routes"][0], 17);
        assert_eq!(
            config["patchbays"]["USB-0"]["effectRack"]["slots"][0]["colorHue"],
            0
        );

        let (code, preset) = send(
            &router,
            Method::POST,
            "/api/presets",
            json!({"name":"Effects","effects":true}),
        )
        .await;
        assert_eq!(code, StatusCode::CREATED);
        let load = format!("/api/presets/{}/load", preset["id"].as_str().unwrap());
        let mut stored: Value = serde_json::from_slice(&tokio::fs::read(&config_path).await.unwrap()).unwrap();
        stored["presets"][preset["id"].as_str().unwrap()]["effects"]["rack"]["slots"]
            .as_array_mut().unwrap().truncate(crate::engine::limits::LEGACY_RACK_SLOTS as usize);
        tokio::fs::write(&config_path, stored.to_string()).await.unwrap();
        let (_, status) = send(&router, Method::GET, "/api/status", Value::Null).await;
        let mut rack = status["effectRack"].clone();
        rack["slots"][1] = rack["slots"][0].clone();
        rack["slots"][0] = empty_slot;
        assert_eq!(
            send(&router, Method::PUT, "/api/effects/rack", rack)
                .await
                .0,
            StatusCode::OK
        );
        let (_, status) = send(&router, Method::GET, "/api/status", Value::Null).await;
        assert_eq!(status["effectRack"]["slots"][1]["colorHue"], 0);
        assert_eq!(
            send(&router, Method::POST, &load, json!({"effects":true}))
                .await
                .0,
            StatusCode::OK
        );
        let (_, status) = send(&router, Method::GET, "/api/status", Value::Null).await;
        assert_eq!(status["effectRack"]["slots"][0]["colorHue"], 0);
        assert!(status["effectRack"]["slots"][1]["colorHue"].is_null());

        let (code, preset) = send(
            &router,
            Method::POST,
            "/api/presets",
            json!({"name":"Mixer","mixer":true,"stereoMixer":false}),
        )
        .await;
        assert_eq!(code, StatusCode::CREATED);
        let load = format!("/api/presets/{}/load", preset["id"].as_str().unwrap());
        assert_eq!(
            send(
                &router,
                Method::PUT,
                "/api/channels/1/gain",
                json!({"value":0.25})
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            send(&router, Method::POST, &load, json!({"mixer":true}))
                .await
                .0,
            StatusCode::CONFLICT
        );
        let (_, rolled_back) = send(&router, Method::GET, "/api/status", Value::Null).await;
        assert_eq!(rolled_back["channels"][0]["gain"], 0.25);
        assert_eq!(rolled_back["channels"][0]["mute"], true);
        assert_eq!(
            send(&router, Method::POST, &load, json!({"mixer":true})).await,
            (StatusCode::OK, json!({"ok":true,"stereoMixer":false}))
        );
        let (_, restored) = send(&router, Method::GET, "/api/status", Value::Null).await;
        assert_eq!(restored["channels"][0]["gain"], 1.0);
        assert_eq!(
            send(&router, Method::PUT, settings_path, json!({"limit": 64})).await.0,
            StatusCode::OK
        );
        let mut expanded = restored["effectRack"].clone();
        for slot in expanded["slots"].as_array_mut().unwrap() {
            *slot = json!({"kind":1,"parameters":[3.0]});
        }
        expanded["slots"][62]["extendedSources"] = json!([132]);
        expanded["slots"][63]["extendedSources"] = json!([134]);
        expanded["routes"][0] = json!(136);
        assert_eq!(
            send(&router, Method::PUT, "/api/effects/rack", expanded).await.0,
            StatusCode::OK
        );
        server.abort();
    }

    async fn respond(socket: &mut tokio::net::UnixStream, result: reply::Result) {
        let bytes = Reply {
            result: Some(result),
        }
        .encode_to_vec();
        socket.write_u32(bytes.len() as u32).await.unwrap();
        socket.write_all(&bytes).await.unwrap();
    }
}
