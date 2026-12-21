fn main() {
    println!("cargo:rerun-if-changed=assets/directoryfile.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    // Keep the version shown in Explorer's Properties dialog in step with the
    // package version, so a release only has to bump Cargo.toml once.
    let pkg_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".into());
    let mut quad = pkg_version.split('.').map(|s| s.parse::<u16>().unwrap_or(0));
    let (maj, min, pat) = (
        quad.next().unwrap_or(0),
        quad.next().unwrap_or(0),
        quad.next().unwrap_or(0),
    );
    let file_version = format!("{maj},{min},{pat},0");
    // winresource stores the four words in a single u64:
    // MAJOR << 48 | MINOR << 32 | PATCH << 16 | RELEASE.
    let version_bits = ((maj as u64) << 48) | ((min as u64) << 32) | ((pat as u64) << 16);
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/directoryfile.ico");
        res.set("FileDescription", "Directory File - dual-pane file manager");
        res.set("ProductName", "Directory File");
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 Nanjing Zhongchen Management Services Co., Ltd. All rights reserved.",
        );
        res.set_version_info(winresource::VersionInfo::FILEVERSION, version_bits);
        res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, version_bits);

        // winresource normally discovers the SDK through the registry. Some
        // stripped-down build environments have the SDK files but no registry
        // entry, so also check the standard Windows Kits location directly.
        let mut bins = Vec::new();
        for root in [
            r"C:\Program Files (x86)\Windows Kits\10\bin",
            r"C:\Program Files\Windows Kits\10\bin",
        ] {
            if let Ok(entries) = std::fs::read_dir(root) {
                let mut versions: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                versions.sort();
                versions.reverse();
                bins.extend(versions);
            }
        }
        let host_arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else if cfg!(target_arch = "x86") {
            "x86"
        } else {
            "x64"
        };
        let sdk_rc_dir = bins
            .into_iter()
            .map(|version| version.join(host_arch))
            .find(|dir| dir.join("rc.exe").exists());
        if let Some(rc_dir) = &sdk_rc_dir {
            res.set_toolkit_path(&rc_dir.to_string_lossy());
        }

        let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
        if target_env == "msvc" {
            if let Err(error) = res.compile() {
                println!("cargo:warning=Could not embed exe icon/resources: {error}");
            }
        } else {
            // windows-gnu normally uses windres. On machines with only the
            // Windows SDK, rc.exe can emit a COFF .res which rustc links too.
            let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
            let rc_path = std::path::Path::new(&out_dir).join("directoryfile.rc");
            let res_path = std::path::Path::new(&out_dir).join("directoryfile.res");
            let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
            let rc_content = format!(
                "1 ICON \"assets/directoryfile.ico\"\n\
                 1 VERSIONINFO\n\
                 FILEVERSION {file_version}\n\
                 PRODUCTVERSION {file_version}\n\
                 FILEOS 0x40004L\n\
                 FILETYPE 0x1L\n\
                 {{\n\
                 BLOCK \"StringFileInfo\"\n\
                 {{\n\
                 BLOCK \"040904b0\"\n\
                 {{\n\
                 VALUE \"FileDescription\", \"Directory File - dual-pane file manager\"\n\
                 VALUE \"ProductName\", \"Directory File\"\n\
                 VALUE \"FileVersion\", \"{pkg_version}\"\n\
                 VALUE \"LegalCopyright\", \"Copyright (c) 2026 Nanjing Zhongchen Management Services Co., Ltd. All rights reserved.\"\n\
                 }}\n\
                 }}\n\
                 BLOCK \"VarFileInfo\"\n\
                 {{\n\
                 VALUE \"Translation\", 0x409, 1200\n\
                 }}\n\
                 }}\n"
            );
            if std::fs::write(&rc_path, rc_content).is_ok() {
                if let Some(rc_dir) = sdk_rc_dir {
                    let status = std::process::Command::new(rc_dir.join("rc.exe"))
                        .current_dir(&manifest_dir)
                        .arg(format!("/I{manifest_dir}"))
                        .arg(format!("/fo{}", res_path.display()))
                        .arg(&rc_path)
                        .status();
                    match status {
                        Ok(status) if status.success() => {
                            println!("cargo:rustc-link-arg-bins={}", res_path.display());
                        }
                        Ok(status) => println!("cargo:warning=rc.exe failed: {status}"),
                        Err(error) => println!("cargo:warning=Could not run rc.exe: {error}"),
                    }
                }
            }
        }
    }
}
