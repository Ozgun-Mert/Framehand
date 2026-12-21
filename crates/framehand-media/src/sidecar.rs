use crate::{MediaError, MediaResult};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
const EXE: &str = ".exe";
#[cfg(not(windows))]
const EXE: &str = "";

/// Find a helper program: `env_var` (a file or a folder), next to the running
/// program, then `PATH`.
pub fn find_program(name: &str, env_var: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(v) = std::env::var_os(env_var) {
        let p = PathBuf::from(v);
        if p.is_file() {
            return Some(p);
        }
        dirs.push(p);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.iter()
        .map(|d| d.join(format!("{name}{EXE}")))
        .find(|p| p.is_file())
}

/// Paths to the `ffmpeg` and `ffprobe` programs.
#[derive(Debug, Clone)]
pub struct Sidecar {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl Sidecar {
    /// Look in `FRAMEHAND_FFMPEG_DIR`, next to the running program, then `PATH`.
    pub fn locate() -> MediaResult<Self> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(d) = std::env::var_os("FRAMEHAND_FFMPEG_DIR") {
            dirs.push(PathBuf::from(d));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(d) = exe.parent() {
                dirs.push(d.to_path_buf());
            }
        }
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        let find = |name: &str| {
            dirs.iter()
                .map(|d| d.join(format!("{name}{EXE}")))
                .find(|p| p.is_file())
        };
        Ok(Self {
            ffmpeg: find("ffmpeg").ok_or(MediaError::NotFound)?,
            ffprobe: find("ffprobe").ok_or(MediaError::NotFound)?,
        })
    }

    pub fn command(&self, bin: &Path) -> Command {
        #[allow(unused_mut)]
        let mut c = Command::new(bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c
    }

    /// `ffmpeg -v error -nostdin ...`
    pub(crate) fn ffmpeg(&self) -> Command {
        let mut c = self.command(&self.ffmpeg);
        c.args(["-hide_banner", "-nostdin", "-v", "error"]);
        c
    }

    pub(crate) fn run_ffmpeg(&self, args: &[&std::ffi::OsStr]) -> MediaResult<()> {
        let out = self.ffmpeg().args(args).output()?;
        if !out.status.success() {
            return Err(MediaError::Tool {
                tool: "ffmpeg",
                stderr: String::from_utf8_lossy(&out.stderr).into(),
            });
        }
        Ok(())
    }

    /// First line of `ffmpeg -version`.
    pub fn version(&self) -> MediaResult<String> {
        let out = self.command(&self.ffmpeg).arg("-version").output()?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or_default()
            .to_string())
    }

    /// True if this build has the named encoder (e.g. `libx264`).
    pub fn has_encoder(&self, name: &str) -> bool {
        self.command(&self.ffmpeg)
            .args(["-hide_banner", "-encoders"])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .any(|l| l.split_whitespace().nth(1) == Some(name))
            })
            .unwrap_or(false)
    }
}

/// Seconds as an FFmpeg time argument.
pub(crate) fn ts(secs: f64) -> String {
    format!("{:.6}", secs.max(0.0))
}
