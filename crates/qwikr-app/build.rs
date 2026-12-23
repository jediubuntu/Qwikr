use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=qwikr.manifest");
    println!("cargo:rerun-if-changed=assets/qwikr.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let manifest_dir =
            PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR missing"));
        let manifest_path = manifest_dir.join("qwikr.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg=/MANIFESTINPUT:{}",
            manifest_path.display()
        );

        let ico_path = manifest_dir.join("assets").join("qwikr.ico");
        if ico_path.exists() {
            compile_win32_resources(&ico_path);
        }
    }
}

fn compile_win32_resources(ico_path: &Path) {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR missing"));
    let rc_path = out_dir.join("qwikr_app.rc");
    let res_path = out_dir.join("qwikr_app.res");

    let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| String::from("0.2.0"));
    let mut parts = ver.split('.').map(|s| s.parse::<u16>().unwrap_or(0));
    let (v0, v1, v2) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(2),
        parts.next().unwrap_or(0),
    );
    let ico_rc = ico_path.to_string_lossy().replace('\\', "/");

    let rc_content = format!(
        r#"1 ICON "{ico_rc}"

1 VERSIONINFO
FILEVERSION {v0},{v1},{v2},0
PRODUCTVERSION {v0},{v1},{v2},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "Qwikr"
            VALUE "FileDescription", "Qwikr Privacy-First Web Browser"
            VALUE "FileVersion", "{ver}"
            VALUE "InternalName", "qwikr"
            VALUE "OriginalFilename", "qwikr.exe"
            VALUE "ProductName", "Qwikr"
            VALUE "ProductVersion", "{ver}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    std::fs::write(&rc_path, rc_content).expect("failed to write qwikr_app.rc");

    let rc_exe = find_rc_exe().expect("Could not locate Windows SDK rc.exe to embed app icon");
    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .expect("failed to execute Windows SDK rc.exe");
    assert!(
        status.success(),
        "rc.exe failed with exit code {:?}",
        status.code()
    );

    println!("cargo:rustc-link-arg={}", res_path.display());
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let arch_dir = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    if let (Ok(sdk_dir), Ok(sdk_ver)) = (
        std::env::var("WindowsSdkDir"),
        std::env::var("WindowsSDKVersion"),
    ) {
        let ver_clean = sdk_ver.trim_end_matches(['\\', '/']);
        let candidate = PathBuf::from(&sdk_dir)
            .join("bin")
            .join(ver_clean)
            .join(arch_dir)
            .join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    for kits_root in [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ] {
        let root = Path::new(kits_root);
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|v| v.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        for v in versions {
            let candidate = v.join(arch_dir).join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let fallback = root.join(arch_dir).join("rc.exe");
        if fallback.is_file() {
            return Some(fallback);
        }
    }

    None
}
