use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

fn newest_sdk_rc() -> Option<PathBuf> {
    let bin = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    fs::read_dir(bin)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let version = entry
                .file_name()
                .to_str()?
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let rc = entry.path().join("x64/rc.exe");
            rc.is_file().then_some((version, rc))
        })
        .max_by(|left, right| left.0.cmp(&right.0))
        .map(|(_, rc)| rc)
}

fn compile_resource(command: &mut Command, fallback: impl FnOnce() -> PathBuf) {
    let status = match command.status() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Command::new(fallback()).args(command.get_args()).status()
        }
        result => result,
    }
    .unwrap_or_else(|err| panic!("could not launch the Windows resource compiler: {err}"));
    assert!(
        status.success(),
        "Windows resource compiler exited with {status}"
    );
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    println!("cargo:rerun-if-changed=assets/wrenaudio.rc");
    println!("cargo:rerun-if-changed=assets/wrenaudio.ico");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR"));
    let resource = Path::new("assets/wrenaudio.rc");

    let output = match env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("gnu") => {
            let output = out_dir.join("wrenaudio_res.o");
            compile_resource(
                Command::new("windres")
                    .args(["-I", "assets", "-O", "coff", "-i"])
                    .arg(resource)
                    .arg("-o")
                    .arg(&output),
                || PathBuf::from("x86_64-w64-mingw32-windres"),
            );
            output
        }
        Ok("msvc") => {
            let output = out_dir.join("wrenaudio.res");
            compile_resource(
                Command::new("rc.exe")
                    .args(["/nologo", "/I", "assets", "/fo"])
                    .arg(&output)
                    .arg(resource),
                || newest_sdk_rc().expect("rc.exe not found on PATH or in the Windows 10 SDK"),
            );
            output
        }
        _ => return,
    };
    println!("cargo:rustc-link-arg-bin=wrenaudio={}", output.display());
}
