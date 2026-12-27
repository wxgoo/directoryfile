//! Build Linux / Xinchuang (Kylin, UOS, openEuler) packages with pure Rust.
//!
//! Run on the target architecture after `cargo build --release`:
//!
//!   rustc --edition 2021 -O tools/package_linux.rs -o package_linux
//!   ./package_linux
//!
//! Produces under dist/linux/:
//!   * directoryfile.desktop         FreeDesktop launcher
//!   * directoryfile_<ver>_<arch>.deb  Debian / Kylin / UOS (if dpkg-deb exists)
//!   * directoryfile.spec            RPM spec for openEuler / Kylin

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const DESKTOP: &str = "[Desktop Entry]
Type=Application
Version={version}
Name=Directory File
Name[zh_CN]=Directory File 文件管理器
GenericName=File Manager
GenericName[zh_CN]=文件管理器
Comment=Two-pane file manager
Comment[zh_CN]=双栏文件管理器
Exec=directoryfile %F
Icon=directoryfile
Terminal=false
Categories=Utility;FileManager;
MimeType=inode/directory;
StartupWMClass=DirectoryFile
";

fn version(root: &Path) -> String {
    let text = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let marker = "version = \"";
    let start = text.find(marker).expect("version in Cargo.toml") + marker.len();
    let end = text[start..].find('"').expect("closing quote") + start;
    text[start..end].to_string()
}

fn deb_arch() -> String {
    let machine = env::consts::ARCH.to_ascii_lowercase();
    match machine.as_str() {
        "x86_64" | "amd64" => "amd64",
        "aarch64" | "arm64" => "arm64",
        "loongarch64" => "loong64",
        _ => &machine,
    }
    .to_string()
}

fn rpm_arch() -> &'static str {
    match deb_arch().as_str() {
        "arm64" => "aarch64",
        "loong64" => "loongarch64",
        _ => "x86_64",
    }
}

fn copy_file(from: &Path, to: &Path, mode: u32) {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).expect("create dir");
    }
    fs::copy(from, to).expect("copy file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(to, fs::Permissions::from_mode(mode)).expect("chmod");
    }
    #[cfg(not(unix))]
    let _ = mode;
}

fn main() {
    let root = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().expect("current dir"));
    let bin = root.join("target/release/DirectoryFile");
    let icon = root.join("assets/directoryfile.png");
    if !bin.is_file() {
        eprintln!("build first: cargo build --release");
        std::process::exit(1);
    }
    if !icon.is_file() {
        eprintln!("missing icon: assets/directoryfile.png");
        std::process::exit(1);
    }
    let ver = version(&root);
    let arch = deb_arch();
    let dist = root.join("dist/linux");
    fs::create_dir_all(&dist).expect("create dist/linux");

    let desktop = dist.join("directoryfile.desktop");
    fs::write(&desktop, DESKTOP.replace("{version}", &ver)).expect("write desktop");
    println!("desktop: {}", desktop.display());

    // ---- Debian / Kylin / UOS ------------------------------------------------
    let stage = dist.join("deb-stage");
    if stage.exists() {
        fs::remove_dir_all(&stage).expect("clean deb-stage");
    }
    let dirs = [
        "DEBIAN",
        "usr/bin",
        "usr/share/applications",
        "usr/share/icons/hicolor/256x256/apps",
        "usr/share/doc/directoryfile",
    ];
    for d in dirs {
        fs::create_dir_all(stage.join(d)).expect("create stage dir");
    }
    // Debian control wraps Description continuation lines with a single space;
    // a Rust `\` line continuation would swallow that leading space and make
    // dpkg-deb reject the file, so build the field as joined lines instead.
    let description = [
        "Description: Two-pane file manager written in Rust",
        " A dual-pane desktop file manager with tabs, batch renaming, preview,",
        " built-in archive browsing, bookmarks and customizable shortcuts.",
    ]
    .join("\n");
    let control = format!(
        "Package: directoryfile\n\
         Version: {ver}\n\
         Architecture: {arch}\n\
         Maintainer: Nanjing Zhongchen Management Services Co., Ltd.\n\
         Section: utils\n\
         Priority: optional\n\
         Depends: libc6, libx11-6, libxkbcommon0, libgtk-3-0\n\
         {description}\n"
    );
    fs::write(stage.join("DEBIAN/control"), control).expect("write control");
    copy_file(&bin, &stage.join("usr/bin/directoryfile"), 0o755);
    copy_file(&desktop, &stage.join("usr/share/applications/directoryfile.desktop"), 0o644);
    copy_file(&icon, &stage.join("usr/share/icons/hicolor/256x256/apps/directoryfile.png"), 0o644);
    for name in ["README.md", "README.txt"] {
        let src = root.join(name);
        if src.is_file() {
            copy_file(&src, &stage.join("usr/share/doc/directoryfile").join(name), 0o644);
        }
    }
    let deb = dist.join(format!("directoryfile_{ver}_{arch}.deb"));
    match Command::new("dpkg-deb").arg("--build").arg(&stage).arg(&deb).status() {
        Ok(status) if status.success() => println!("deb: {}", deb.display()),
        Ok(status) => {
            eprintln!("dpkg-deb failed ({status}); staged tree left at {}", stage.display());
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("cannot run dpkg-deb ({e}); staged tree left at {}", stage.display());
            std::process::exit(1);
        }
    }

    // ---- RPM spec (openEuler / Kylin RPM) ------------------------------------
    let spec = format!(
        "Name:           directoryfile\n\
         Version:        {ver}\n\
         Release:        1%{{?dist}}\n\
         Summary:        Two-pane file manager written in Rust\n\
         License:        MIT\n\
         URL:            https://github.com/wxgoo/directoryfile\n\
         Source0:        directoryfile-%{{version}}.tar.gz\n\
         BuildArch:      {rpm}\n\
         Requires:       glibc, libX11, libxkbcommon, gtk3\n\
         %description\n\
         A dual-pane desktop file manager with tabs, batch renaming, preview,\n\
         built-in archive browsing, bookmarks and customizable shortcuts.\n\
         %install\n\
         mkdir -p %{{buildroot}}%{{_bindir}} %{{buildroot}}%{{_datadir}}/applications \\\n\
                  %{{buildroot}}%{{_datadir}}/icons/hicolor/256x256/apps\n\
         install -m 0755 DirectoryFile %{{buildroot}}%{{_bindir}}/directoryfile\n\
         install -m 0644 directoryfile.desktop %{{buildroot}}%{{_datadir}}/applications/\n\
         install -m 0644 directoryfile.png %{{buildroot}}%{{_datadir}}/icons/hicolor/256x256/apps/\n\
         %files\n\
         %{{_bindir}}/directoryfile\n\
         %{{_datadir}}/applications/directoryfile.desktop\n\
         %{{_datadir}}/icons/hicolor/256x256/apps/directoryfile.png\n\
         %changelog\n\
         * Sun Dec 27 2026 Directory File <wxgoo@users.noreply.github.com> - {ver}-1\n\
         - Release {ver}\n",
        rpm = rpm_arch(),
    );
    let spec_path = dist.join("directoryfile.spec");
    fs::write(&spec_path, spec).expect("write rpm spec");
    println!("rpm spec: {}", spec_path.display());
}
