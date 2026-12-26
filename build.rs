fn main() {
    #[cfg(all(windows, feature = "desktop"))]
    {
        println!("cargo:rerun-if-changed=assets/desktop/rowlens.ico");
        println!("cargo:rerun-if-changed=assets/desktop/rowlens.rc");
        embed_resource::compile_for(
            "assets/desktop/rowlens.rc",
            &["rowlens-desktop"],
            embed_resource::ParamsIncludeDirs(["assets/desktop"]),
        )
        .manifest_required()
        .expect("unable to compile the RowLens icon");
    }
}
