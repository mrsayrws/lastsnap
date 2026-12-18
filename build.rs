fn main() {
    println!("cargo:rerun-if-changed=assets/lastsnap.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    embed_resource::compile("assets/lastsnap.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("embed Windows icon and version resource");
}
