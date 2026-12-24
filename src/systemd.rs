use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{self, Command},
};

const UNIT: &str = concat!(env!("CARGO_PKG_NAME"), ".service");
const MANAGED_BY: &str = concat!("# Managed by ", env!("CARGO_PKG_NAME"), "\n");

pub fn available() -> bool {
    Path::new("/run/systemd/system").is_dir()
}

// The unit's environment marker alone must not enable an interactive launch.
pub fn verify_main_pid() -> io::Result<()> {
    let output = Command::new("systemctl")
        .args(["show", "--property=MainPID", "--value", UNIT])
        .output()?;
    if !output.status.success()
        || String::from_utf8_lossy(&output.stdout).trim() != process::id().to_string()
    {
        return Err(io::Error::other(format!(
            "Cannot verify this process as the main process of {UNIT}"
        )));
    }
    Ok(())
}

fn executable() -> io::Result<PathBuf> {
    let path = env::current_exe()?;
    if path.is_file() {
        return Ok(path);
    }
    // UPX can expose an anonymous, deleted image through /proc/self/exe.
    let name = env::args_os()
        .next()
        .ok_or_else(|| io::Error::other("Missing executable path"))?;
    if Path::new(&name).components().count() > 1 {
        return fs::canonicalize(name);
    }
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join(&name))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| io::Error::other("Cannot locate executable on PATH"))?
        .canonicalize()
}

fn unit_path(path: &Path) -> io::Result<String> {
    let text = path
        .to_str()
        .ok_or_else(|| io::Error::other("Expected a UTF-8 service path"))?;
    if text
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '\\'))
    {
        return Err(io::Error::other("Unsupported character in systemd path"));
    }
    // Percent signs introduce systemd specifiers even inside quoted values.
    Ok(text.replace('%', "%%"))
}

fn write_unit(path: &Path, contents: &str) -> io::Result<()> {
    let temporary = path.with_file_name(format!(".{UNIT}.{}.tmp", process::id()));
    let mut file = fs::File::create_new(&temporary)?;
    let result = file
        .write_all(contents.as_bytes())
        .and_then(|_| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn systemctl(args: &[&str]) -> io::Result<()> {
    let status = Command::new("systemctl").args(args).status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "systemctl {} failed ({status})",
            args.join(" ")
        )));
    }
    Ok(())
}

fn check(action: &str) -> io::Result<bool> {
    Ok(Command::new("systemctl")
        .args([action, "--quiet", UNIT])
        .status()?
        .success())
}

pub fn start() -> io::Result<()> {
    let directory = env::current_dir()?;
    let contents = format!(
        include_str!(concat!("../deploy/", env!("CARGO_PKG_NAME"), ".service.in")),
        name = env!("CARGO_PKG_NAME"),
        uid = directory.metadata()?.uid(),
        directory = unit_path(&directory)?,
        executable = unit_path(&executable()?)?,
    );
    let path = Path::new("/etc/systemd/system").join(UNIT);
    let previous = match fs::read_to_string(&path) {
        Ok(text) if text.starts_with(MANAGED_BY) => Some(text),
        Ok(_) => {
            return Err(io::Error::other(format!(
                "Refusing to overwrite unmanaged {UNIT}"
            )));
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    let changed = previous.as_deref() != Some(contents.as_str());
    if changed {
        write_unit(&path, &contents).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("Cannot install {UNIT} ({err}). Run as root or with sudo."),
            )
        })?;
        systemctl(&["daemon-reload"])?;
    }
    if changed && previous.is_some() {
        systemctl(&["enable", UNIT])?;
        systemctl(&["restart", UNIT])?;
    } else if changed || !check("is-enabled")? {
        systemctl(&["enable", "--now", UNIT])?;
    } else if !check("is-active")? {
        systemctl(&["start", UNIT])?;
    }
    println!("{UNIT} enabled. View logs with journalctl -u {UNIT} -o cat");
    Ok(())
}
