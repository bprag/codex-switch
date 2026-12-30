//! Release checks and native packaging. This tool is never bundled with the app.
mod icons;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{env, fs, path::Path, process::Command};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct Approval {
    version: String,
    #[serde(rename = "macos-arm64")]
    mac: SignOff,
    #[serde(rename = "windows-x64")]
    windows: SignOff,
}
#[derive(Deserialize)]
struct SignOff {
    reviewers: Vec<String>,
    evidence: Vec<String>,
    dual_account_roundtrip: bool,
    accepted: bool,
}

fn is_beta(tag: &str) -> bool {
    tag.strip_prefix(&format!("v{VERSION}-beta."))
        .is_some_and(|n| {
            !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())
        })
}

fn check_release(tag: &str, approval: &Approval) -> Result<()> {
    ensure!(
        tag == format!("v{VERSION}"),
        "Tag must match the workspace version"
    );
    ensure!(
        approval.version == VERSION,
        "Release evidence is for another version"
    );
    for (platform, record) in [
        ("macos-arm64", &approval.mac),
        ("windows-x64", &approval.windows),
    ] {
        let present =
            |items: &[String]| !items.is_empty() && items.iter().all(|s| !s.trim().is_empty());
        ensure!(
            record.accepted
                && record.dual_account_roundtrip
                && present(&record.reviewers)
                && present(&record.evidence),
            "Release blocked on {platform}"
        );
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .with_context(|| format!("Cannot run {program}"))?;
    ensure!(status.success(), "{program} exited with {status}");
    Ok(())
}

fn package(debug: bool) -> Result<()> {
    ensure!(
        cfg!(any(
            all(target_os = "macos", target_arch = "aarch64"),
            all(target_os = "windows", target_arch = "x86_64")
        )),
        "Packaging requires macOS arm64 or Windows x64"
    );
    ensure!(
        !debug || cfg!(target_os = "macos"),
        "Debug bundle requires macOS arm64"
    );
    let mut build = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    build.args([
        "build",
        "--locked",
        "--package",
        "codex-switch",
        "--target-dir",
        "target",
    ]);
    if !debug {
        build.arg("--release");
    }
    run(&mut build)?;
    if !debug {
        fs::create_dir_all("target/packages")?;
    }
    #[cfg(target_os = "macos")]
    bundle_macos(debug)?;
    #[cfg(windows)]
    bundle_windows(
        Path::new("target/release"),
        Path::new(&format!("target/packages/Codex-Switch-{VERSION}-x64.zip")),
    )?;
    Ok(())
}

#[cfg(any(windows, test))]
fn bsdtar() -> Command {
    // Git for Windows can put GNU tar on PATH. Use the system ZIP-capable tar.
    #[cfg(windows)]
    let tar = Path::new(&env::var_os("SystemRoot").expect("Missing Windows system root"))
        .join("System32")
        .join("tar.exe");
    #[cfg(not(windows))]
    let tar = "/usr/bin/tar";
    Command::new(tar)
}

#[cfg(any(windows, test))]
fn bundle_windows(source: &Path, archive: &Path) -> Result<()> {
    // Both supported hosts ship bsdtar. Include only the executable, never
    // the build directory, symbols, local profiles or a second ZIP.
    let exe = source.join("codex-switch.exe");
    let info = exe
        .symlink_metadata()
        .context("Missing Windows executable")?;
    ensure!(
        info.is_file() && info.len() > 0,
        "Invalid Windows executable"
    );
    run(bsdtar()
        .args(["--format=zip", "-cf"])
        .arg(archive)
        .arg("-C")
        .arg(source)
        .arg("codex-switch.exe"))
}

#[cfg(target_os = "macos")]
fn bundle_macos(debug: bool) -> Result<()> {
    let output = Path::new("target").join(if debug { "debug" } else { "release" });
    let stage = output.join("bundle");
    let app = stage.join("Codex Switch.app");
    let contents = app.join("Contents");
    let bin = contents.join("MacOS");
    fs::create_dir_all(&bin)?;
    let resources = contents.join("Resources");
    fs::create_dir_all(&resources)?;
    fs::copy(
        "assets/icons/macos/AppIcon.icns",
        resources.join("AppIcon.icns"),
    )?;
    // Replace the executable atomically, even if an earlier build is running.
    let next = bin.join("codex-switch.new");
    fs::copy(output.join("codex-switch"), &next)?;
    fs::rename(next, bin.join("codex-switch"))?;
    let plist = fs::read_to_string("packaging/Info.plist")?.replace("VERSION_PLACEHOLDER", VERSION);
    fs::write(contents.join("Info.plist"), plist)?;
    run(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app))?;
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(&app))?;
    if !debug {
        let link = stage.join("Applications");
        if !link.is_symlink() {
            std::os::unix::fs::symlink("/Applications", &link)?;
        }
        ensure!(
            fs::read_link(&link)? == Path::new("/Applications"),
            "Unexpected Applications link"
        );
        let dmg = format!("target/packages/Codex-Switch-{VERSION}-arm64.dmg");
        run(Command::new("/usr/bin/hdiutil")
            .args(["create", "-ov", "-srcfolder"])
            .arg(stage)
            .args(["-volname", "Codex Switch", "-format", "UDZO", &dmg]))?;
        run(Command::new("/usr/bin/hdiutil").args(["verify", &dmg]))?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    env::set_current_dir(root)?;
    let mut args = env::args().skip(1);
    let cmd = args.next();
    let opt = args.next();
    match (cmd.as_deref(), opt.as_deref(), args.next()) {
        (Some("icons"), None, None) => icons::generate(),
        (Some("check-release"), None, None) => {
            let tag = env::var("GITHUB_REF_NAME").context("Missing release tag")?;
            let prerelease = is_beta(&tag);
            if !prerelease {
                let approval = serde_json::from_slice(&fs::read("packaging/approval.json")?)?;
                check_release(&tag, &approval)?;
            }
            println!("prerelease={prerelease}");
            Ok(())
        }
        (Some("package"), None | Some("release"), None) => package(false),
        (Some("package"), Some("debug"), None) => package(true),
        _ => bail!("Usage: cargo xtask icons | check-release | package [debug|release]"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn windows_zip_contains_only_the_executable_at_the_root() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("release files");
        fs::create_dir(&source).unwrap();
        let archive = tmp.path().join("test.zip");
        let exe = source.join("codex-switch.exe");
        fs::write(source.join("codex-switch.pdb"), b"not for release").unwrap();
        assert!(bundle_windows(&source, &archive).is_err());
        fs::write(&exe, []).unwrap();
        assert!(bundle_windows(&source, &archive).is_err());
        for contents in ["first build", "replacement"] {
            fs::write(&exe, contents).unwrap();
            bundle_windows(&source, &archive).unwrap();
            assert!(fs::read(&archive).unwrap().starts_with(b"PK\x03\x04"));
            let read = |mode| bsdtar().arg(mode).arg(&archive).output().unwrap();
            let list = read("-tf");
            assert!(list.status.success());
            assert_eq!(
                String::from_utf8(list.stdout).unwrap().trim(),
                "codex-switch.exe"
            );
            let extracted = read("-xOf");
            assert!(extracted.status.success());
            assert_eq!(extracted.stdout, contents.as_bytes());
        }
    }

    fn sample() -> Value {
        let pass = json!({"reviewers":["tester"],"evidence":["test-result"],
            "dual_account_roundtrip":true,"accepted":true});
        json!({"version":VERSION,"macos-arm64":pass,"windows-x64":pass})
    }

    #[test]
    fn only_numbered_betas_of_this_version_skip_sign_off() {
        assert!(is_beta(&format!("v{VERSION}-beta.1")));
        assert!(is_beta(&format!("v{VERSION}-beta.12")));
        assert!(!is_beta("v0.0.0-beta.1"));
        for suffix in [
            "", "-beta", "-beta.", "-beta.0", "-beta.01", "-beta.1a", "-rc.1",
        ] {
            assert!(!is_beta(&format!("v{VERSION}{suffix}")));
        }
    }

    #[test]
    fn tag_and_both_approvals_must_match_this_version() {
        let tag = format!("v{VERSION}");
        let mut approval: Approval = serde_json::from_value(sample()).unwrap();
        assert!(check_release(&tag, &approval).is_ok());
        assert!(check_release("vwrong", &approval).is_err());
        approval.version = "other".into();
        assert!(check_release(&tag, &approval).is_err());
    }

    #[test]
    fn incomplete_evidence_on_either_platform_blocks_release() {
        for platform in ["macos-arm64", "windows-x64"] {
            for (field, bad) in [
                ("reviewers", json!([])),
                ("evidence", json!([" "])),
                ("dual_account_roundtrip", json!(false)),
                ("accepted", json!(false)),
            ] {
                let mut approval = sample();
                approval[platform][field] = bad;
                let approval: Approval = serde_json::from_value(approval).unwrap();
                assert!(check_release(&format!("v{VERSION}"), &approval).is_err());
            }
        }
    }
}
