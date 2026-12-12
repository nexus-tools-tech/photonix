fn main() {
    #[cfg(target_os = "windows")]
    {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let ico_file = std::path::Path::new(&manifest_dir).join("../photonix/assets/app-icon.ico");
        println!("cargo:rerun-if-changed={}", ico_file.display());

        let out_dir = std::env::var("OUT_DIR").unwrap();
        let rc_file = std::path::Path::new(&out_dir).join("update-helper.rc");

        let pkg_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
        let version_parts: Vec<&str> = pkg_version.split('.').collect();
        let major = version_parts.first().unwrap_or(&"0");
        let minor = version_parts.get(1).unwrap_or(&"1");
        let patch = version_parts.get(2).unwrap_or(&"0");

        let ico_path_str = ico_file.display().to_string().replace('\\', "/");
        let rc_content = format!(
            r#"1 ICON "{ico_path_str}"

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
            VALUE "CompanyName", "Photonix Contributors\0"
            VALUE "FileDescription", "Photonix Update Helper\0"
            VALUE "FileVersion", "{pkg_version}.0\0"
            VALUE "InternalName", "photonix-update-helper.exe\0"
            VALUE "LegalCopyright", "Copyright (C) 2026 Photonix Contributors\0"
            VALUE "OriginalFilename", "photonix-update-helper.exe\0"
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
        std::fs::write(&rc_file, rc_content).expect("write update-helper.rc");

        embed_resource::compile(rc_file, embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
