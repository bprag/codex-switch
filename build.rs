fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=packaging/icons.rc");
        println!("cargo:rerun-if-changed=assets/icons/windows");
        embed_resource::compile_for("packaging/icons.rc", ["codex-switch"], embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed Windows icons");
    }
}
