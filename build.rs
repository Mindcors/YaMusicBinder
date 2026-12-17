fn main() {
    for file in ["resources.rc", "src/app.manifest", "src/Assets/Binder.ico"] {
        println!("cargo:rerun-if-changed={file}");
    }
    embed_resource::compile("resources.rc", embed_resource::NONE)
        .manifest_required()
        .expect("Windows resource compiler required");
}
