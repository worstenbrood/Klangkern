fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=../protocol/control.proto");
    println!("cargo:rerun-if-changed=../protocol/vst3_worker.proto");
    let mut config = prost_build::Config::new();
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path()?);
    for message in [
        "Status",
        "ChannelStatus",
        "Rack",
        "RackSlot",
        "AudioBus",
        "Plugin",
        "Parameter",
    ] {
        config.type_attribute(format!(".klangkern.control.{message}"), "#[derive(serde::Serialize, serde::Deserialize)] #[serde(default, rename_all = \"camelCase\")]");
    }
    config.field_attribute(
        ".klangkern.control.Parameter.default_value",
        "#[serde(rename = \"default\")]",
    );
    config.compile_protos(
        &["../protocol/control.proto", "../protocol/vst3_worker.proto"],
        &["../protocol"],
    )?;
    Ok(())
}
