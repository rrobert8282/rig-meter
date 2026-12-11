fn main() {
    slint_build::compile("ui/app.slint").expect("failed to compile the Slint UI");
    embed_resource::compile("ui/icon.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("failed to embed the icon");
}
