fn main() {
    println!("cargo:rerun-if-changed=assets/icons/app.rc");
    println!("cargo:rerun-if-changed=assets/icons/app.ico");
    embed_resource::compile("assets/icons/app.rc", embed_resource::NONE)
        .manifest_required()
        .expect("compile the Windows application icon");
}
