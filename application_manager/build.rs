fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto_dir = "../roe/proto";
    tonic_build::configure()
        .build_server(true)
        .build_client(true)
        .compile_protos(
            &[
                &format!("{}/deploy_manager.proto", proto_dir),
                &format!("{}/application_manager.proto", proto_dir),
            ],
            &[proto_dir],
        )?;
    Ok(())
}
