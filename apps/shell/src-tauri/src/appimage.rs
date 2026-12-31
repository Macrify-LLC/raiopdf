//! A connector command that outlives an AppImage's mount.
//!
//! An AppImage mounts itself on a new `/tmp/.mount_*` directory every time it
//! starts, and the mount goes away when RaioPDF closes. The bundled
//! `raiopdf-mcp` therefore has no path an AI client can keep in its saved
//! configuration. The client gets a small script at a fixed path instead; it
//! starts the connector through the AppImage file, which mounts itself again.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const LAUNCHER_FILE: &str = "raiopdf-mcp";

/// First argument that makes the AppImage start the connector instead of the
/// app. `AppRun` in `scripts/build-linux-appimage.sh` handles it; change both
/// together.
const MCP_ARG: &str = "--raiopdf-mcp";

/// The AppImage file this process runs from, or `None` for any other install.
pub fn running_from() -> Option<PathBuf> {
    appimage_holding(
        &env::current_exe().ok()?,
        &PathBuf::from(env::var_os("APPDIR")?),
        PathBuf::from(env::var_os("APPIMAGE")?),
    )
}

/// The AppImage runtime sets `APPDIR` and `APPIMAGE`, and every child process
/// inherits them. An installed RaioPDF started from some other AppImage (a
/// terminal, an editor) sees them too, so only trust them when they describe
/// the directory this executable is in.
fn appimage_holding(exe: &Path, appdir: &Path, appimage: PathBuf) -> Option<PathBuf> {
    let appdir = fs::canonicalize(appdir).ok()?;
    (exe.starts_with(appdir) && appimage.is_absolute()).then_some(appimage)
}

pub fn launcher_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(LAUNCHER_FILE)
}

/// Points the launcher at `appimage`, replacing whatever it pointed at before.
pub fn write_launcher(app_data_dir: &Path, appimage: &Path) -> io::Result<()> {
    fs::create_dir_all(app_data_dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(app_data_dir)?;
    temp.write_all(&launcher_script(appimage))?;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    temp.persist(launcher_path(app_data_dir))
        .map_err(|error| error.error)?;
    Ok(())
}

fn launcher_script(appimage: &Path) -> Vec<u8> {
    let mut script = b"#!/bin/sh\n\
        # Written by RaioPDF: starts the MCP connector inside the AppImage.\n\
        appimage="
        .to_vec();
    script.extend(shell_quote(appimage.as_os_str()));
    script.extend(
        format!(
            r#"
if [ ! -x "$appimage" ]; then
  printf '%s\n' "RaioPDF is no longer at $appimage. Open RaioPDF once from its new location, then restart this AI client." >&2
  exit 127
fi
exec "$appimage" {MCP_ARG} "$@"
"#
        )
        .into_bytes(),
    );
    script
}

fn shell_quote(value: &OsStr) -> Vec<u8> {
    let mut quoted = vec![b'\''];
    for &byte in value.as_bytes() {
        if byte == b'\'' {
            quoted.extend_from_slice(br"'\''");
        } else {
            quoted.push(byte);
        }
    }
    quoted.push(b'\'');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Output};

    /// Stands in for an AppImage: prints the arguments it was started with.
    fn fake_appimage(path: &Path) {
        fs::write(path, "#!/bin/sh\nprintf '%s|' \"$0\" \"$@\"\n").expect("write fake AppImage");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    fn run_launcher(app_data_dir: &Path) -> Output {
        Command::new(launcher_path(app_data_dir))
            .arg("extra arg")
            .output()
            .expect("run launcher")
    }

    #[test]
    fn launcher_starts_the_connector_through_the_appimage() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = dir.path().join("data");
        let appimage = dir.path().join("it's $HOME \"Raio\" PDF.AppImage");
        fake_appimage(&appimage);

        write_launcher(&data, &appimage).expect("write launcher");

        let output = run_launcher(&data);
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{}|--raiopdf-mcp|extra arg|", appimage.display())
        );
    }

    #[test]
    fn launcher_keeps_its_path_when_the_appimage_moves() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = dir.path().join("RaioPDF_1.AppImage");
        let new = dir.path().join("RaioPDF_2.AppImage");
        fake_appimage(&old);
        write_launcher(dir.path(), &old).expect("write launcher");
        fs::rename(&old, &new).expect("move AppImage");

        let stale = run_launcher(dir.path());
        assert_eq!(stale.status.code(), Some(127));
        assert!(stale.stdout.is_empty());
        assert!(String::from_utf8_lossy(&stale.stderr).contains("Open RaioPDF once"));

        write_launcher(dir.path(), &new).expect("rewrite launcher");
        assert!(run_launcher(dir.path()).status.success());
    }

    #[test]
    fn appimage_variables_count_only_for_the_executable_they_hold() {
        let dir = tempfile::tempdir().expect("tempdir");
        let appdir = fs::canonicalize(dir.path()).expect("canonical tempdir");
        let appimage = PathBuf::from("/home/me/RaioPDF.AppImage");
        let holding =
            |exe: &Path, appimage: &Path| appimage_holding(exe, &appdir, appimage.to_path_buf());

        let mounted = appdir.join("usr/bin/raiopdf-shell");
        assert_eq!(holding(&mounted, &appimage), Some(appimage.clone()));
        assert_eq!(
            holding(Path::new("/usr/bin/raiopdf-shell"), &appimage),
            None
        );
        assert_eq!(holding(&mounted, Path::new("RaioPDF.AppImage")), None);
    }
}
