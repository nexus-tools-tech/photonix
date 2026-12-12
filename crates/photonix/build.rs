fn main() {
    #[cfg(target_os = "windows")]
    {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let app_png = std::path::Path::new(&manifest_dir).join("../app/assets/app-icon.png");
        let png_file = std::path::Path::new(&manifest_dir).join("assets/app-icon.png");
        let ico_file = std::path::Path::new(&manifest_dir).join("assets/app-icon.ico");
        let rc_file = std::path::Path::new(&manifest_dir).join("assets/app-icon.rc");

        println!("cargo:rerun-if-changed={}", app_png.display());
        println!("cargo:rerun-if-changed={}", rc_file.display());

        if app_png.exists() {
            std::fs::copy(&app_png, &png_file).expect("copy app icon png");
            write_ico(&png_file, &ico_file);
        }

        let pkg_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
        let version_parts: Vec<&str> = pkg_version.split('.').collect();
        let major = version_parts.first().unwrap_or(&"0");
        let minor = version_parts.get(1).unwrap_or(&"1");
        let patch = version_parts.get(2).unwrap_or(&"0");

        let rc_content = format!(
            r#"1 ICON "app-icon.ico"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "NexusTools\0"
            VALUE "FileDescription", "Photonix - AI-native Text Editor\0"
            VALUE "FileVersion", "{pkg_version}.0\0"
            VALUE "InternalName", "photonix.exe\0"
            VALUE "LegalCopyright", "Copyright (C) 2026 NexusTools\0"
            VALUE "OriginalFilename", "photonix.exe\0"
            VALUE "ProductName", "Photonix\0"
            VALUE "ProductVersion", "{pkg_version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
        );
        std::fs::write(&rc_file, rc_content).expect("write app-icon.rc");

        embed_resource::compile(rc_file, embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}

#[cfg(target_os = "windows")]
fn write_ico(png_path: &std::path::Path, ico_path: &std::path::Path) {
    use image::imageops::FilterType;

    let img = image::open(png_path)
        .expect("open app icon png")
        .into_rgba8();
    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
    for size in [16u32, 24, 32, 48, 64, 128, 256] {
        let resized = image::imageops::resize(&img, size, size, FilterType::Lanczos3);
        let entry = ico::IconImage::from_rgba_data(size, size, resized.into_raw());
        icon_dir.add_entry(ico::IconDirEntry::encode(&entry).expect("encode icon entry"));
    }
    let file = std::fs::File::create(ico_path).expect("create app icon ico");
    icon_dir.write(file).expect("write app icon ico");
}
