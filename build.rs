fn main() {
    println!("cargo:rerun-if-changed=scripts/frpcpilot.rc");
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("scripts/frpcpilot.rc", ["frpcpilot"], embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed the FrpcPilot Windows icon");
    }
}
