//! What agents may read (plan/M10-AGENT.md section 4): the project's folder,
//! and other folders the user allowed for that project. Files that look like
//! passwords or keys are left out everywhere (RULES 5). The list of allowed
//! folders is in the app's settings folder, never in the project, so copying
//! a project carries no permission along.

use framehand_core::project::write_json_atomic;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The app's settings folder, for agents that start Framehand's tools
/// themselves. The app passes its own to the agents it starts.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("FRAMEHAND_CONFIG_DIR") {
        return Some(d.into());
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    Some(base?.join("dev.framehand.app"))
}

/// A path as people write it, without Windows' `\\?\` prefix.
pub fn plain(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

fn canon(p: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(p).ok()
}

/// One name for a project, however its path is written.
pub fn project_key(project: &Path) -> String {
    let p = plain(&canon(project).unwrap_or_else(|| project.to_path_buf()));
    if cfg!(windows) {
        p.to_lowercase()
    } else {
        p
    }
}

/// The folders each project's agents may read, in `folders.json`.
#[derive(Debug, Clone)]
pub struct Access {
    file: PathBuf,
}

type Folders = BTreeMap<String, Vec<String>>;

impl Access {
    pub fn new(config: &Path) -> Self {
        Self {
            file: config.join("folders.json"),
        }
    }

    fn load(&self) -> Folders {
        std::fs::read(&self.file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Folders the user allowed for this project.
    pub fn folders(&self, project: &Path) -> Vec<PathBuf> {
        self.load()
            .remove(&project_key(project))
            .unwrap_or_default()
            .into_iter()
            .map(PathBuf::from)
            .collect()
    }

    /// The user allowed a folder. Only the app calls this, on their click.
    pub fn allow(&self, project: &Path, folder: &Path) -> Result<(), String> {
        let real = check_grant(folder)?;
        self.change(project, |list| {
            let name = plain(&real);
            if !list.contains(&name) {
                list.push(name);
            }
        })
    }

    pub fn remove(&self, project: &Path, folder: &Path) -> Result<(), String> {
        let name = plain(folder);
        self.change(project, |list| list.retain(|f| *f != name))
    }

    fn change(&self, project: &Path, f: impl FnOnce(&mut Vec<String>)) -> Result<(), String> {
        // The app answers cards on several threads.
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.load();
        let list = all.entry(project_key(project)).or_default();
        f(list);
        if list.is_empty() {
            all.remove(&project_key(project));
        }
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        write_json_atomic(&self.file, &all).map_err(|e| e.to_string())
    }
}

/// Whether a folder can be opened to agents at all, and its real path.
pub fn check_grant(folder: &Path) -> Result<PathBuf, String> {
    framehand_core::folder::check_shared(folder).map_err(|e| e.to_string())?;
    let real = canon(folder).ok_or("that folder doesn't exist")?;
    let inside = real
        .components()
        .any(|c| secret_folder(&c.as_os_str().to_string_lossy()));
    if inside || in_app_data(&real) {
        return Err(
            "that folder holds sign-ins or other apps' private data, so agents can't read it"
                .into(),
        );
    }
    Ok(real)
}

/// Where apps keep their own data on Windows, sign-ins included. Temporary
/// files are in there too, and are fine.
fn in_app_data(real: &Path) -> bool {
    let Some(data) = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .and_then(|p| canon(p.parent()?))
    else {
        return false;
    };
    let temp = canon(&std::env::temp_dir());
    real.starts_with(&data) && !temp.is_some_and(|t| real.starts_with(t))
}

/// Folders that hold sign-ins, keys or a browser's data.
fn secret_folder(name: &str) -> bool {
    let n = name.to_lowercase();
    matches!(
        n.as_str(),
        ".ssh"
            | ".gnupg"
            | ".aws"
            | ".azure"
            | ".kube"
            | ".docker"
            | ".claude"
            | ".codex"
            | ".password-store"
            | "gcloud"
            | "1password"
            | "bitwarden"
            | "keepass"
            | "user data"
            | "mozilla"
            | ".mozilla"
            | "google-chrome"
            | "chromium"
    )
}

const SECRET_NAMES: &[&str] = &[
    ".netrc",
    "_netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".pgpass",
    ".htpasswd",
    ".dockercfg",
    "credentials",
    ".credentials",
    "auth.json",
    "login data",
    "cookies",
    "cookies.sqlite",
    "logins.json",
    "key3.db",
    "key4.db",
    "wallet.dat",
];

const SECRET_ENDINGS: &[&str] = &[
    "pem", "key", "pfx", "p12", "jks", "keystore", "kdbx", "kdb", "ppk", "ovpn", "tfstate",
    "tfvars",
];

/// Files whose name says they hold passwords or keys.
fn secret_file(name: &str) -> bool {
    let n = name.to_lowercase();
    if SECRET_NAMES.contains(&n.as_str()) {
        return true;
    }
    if n == ".env" || n.starts_with(".env.") || n.ends_with(".env") {
        // Samples show which settings exist, without their values.
        return ![".example", ".sample", ".template"]
            .iter()
            .any(|e| n.ends_with(e));
    }
    if ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"]
        .iter()
        .any(|k| n.starts_with(k))
    {
        return true;
    }
    let (stem, ext) = n.rsplit_once('.').unwrap_or((n.as_str(), ""));
    if SECRET_ENDINGS.contains(&ext) {
        return true;
    }
    // "passwords.txt" is a list of them; "password_reset.ts" is code.
    let data = matches!(
        ext,
        "" | "txt"
            | "md"
            | "csv"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "ini"
            | "xml"
            | "docx"
            | "xlsx"
            | "pdf"
    );
    data && [
        "password",
        "passwd",
        "secret",
        "credential",
        "service-account",
        "service_account",
        "serviceaccount",
        "recovery-codes",
        "recovery codes",
        "seed phrase",
        "api-key",
        "api_key",
        "apikey",
    ]
    .iter()
    .any(|w| stem.contains(w))
}

/// Whether something inside an allowed folder must stay unread. `rel` is its
/// path from that folder.
pub fn is_secret(rel: &Path) -> bool {
    let mut parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let last = parts.pop();
    parts.iter().any(|p| secret_folder(p))
        || last.is_some_and(|n| secret_file(&n) || secret_folder(&n))
}

/// Text that holds a private key, whatever its file is called.
pub fn has_private_key(text: &str) -> bool {
    text.lines()
        .any(|l| l.contains("-----BEGIN ") && l.contains("PRIVATE KEY"))
}

/// Starts of well-known access tokens.
const TOKENS: &[&str] = &[
    "sk-",
    "sk_live_",
    "rk_live_",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xapp-",
    "AKIA",
    "ASIA",
    "AIza",
    "hf_",
    "npm_",
    "SG.",
];

/// The same text with access tokens written in it blanked out.
pub fn mask(text: &str) -> String {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(part) {
        out.push_str(&rest[..start]);
        let word = &rest[start..];
        let end = word.find(|c: char| !part(c)).unwrap_or(word.len());
        let (word, after) = word.split_at(end);
        let token = word.len() >= 20
            && TOKENS.iter().any(|t| word.starts_with(t))
            && word.bytes().any(|b| b.is_ascii_digit());
        out.push_str(if token { "[hidden key]" } else { word });
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_and_key_files_are_secret() {
        for s in [
            ".env",
            ".env.local",
            "server/.ENV.production",
            "certs/site.pem",
            "deploy.key",
            "id_ed25519",
            "id_rsa.pub",
            "Passwords.txt",
            "my passwords.xlsx",
            "secrets.yaml",
            "client_secret_12.json",
            "credentials.json",
            ".ssh/config",
            ".claude/.credentials.json",
            "backup/.codex/auth.json",
            ".npmrc",
            "terraform.tfstate",
        ] {
            assert!(is_secret(Path::new(s)), "{s}");
        }
        for s in [
            "README.md",
            ".env.example",
            "src/password_reset.ts",
            "src/keys.ts",
            "monkey.png",
            "package.json",
            "docs/environment.md",
            "tokens.css",
        ] {
            assert!(!is_secret(Path::new(s)), "{s}");
        }
    }

    #[test]
    fn keys_inside_other_files_are_hidden() {
        assert!(has_private_key("x\n-----BEGIN RSA PRIVATE KEY-----\nabc"));
        assert!(!has_private_key("-----BEGIN PUBLIC KEY-----"));
        // Put together here, so that no scanner takes it for a real one.
        let token = format!("{}{}", "ghp_", "a1b2c3d4e5f6g7h8i9j0k1l2");
        let t = mask(&format!("const k = \"{token}\"; // héllo"));
        assert_eq!(t, "const k = \"[hidden key]\"; // héllo");
        let same = "sk-short and some-ordinary-long-name-with-1-digit";
        assert_eq!(mask(same), same);
    }

    #[test]
    fn folders_are_kept_per_project_and_outside_it() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, shared) = (
            d.path().join("a"),
            d.path().join("b"),
            d.path().join("shared"),
        );
        for p in [&a, &b, &shared, &d.path().join(".ssh")] {
            std::fs::create_dir_all(p).unwrap();
        }
        let access = Access::new(&d.path().join("config"));
        access.allow(&a, &shared).unwrap();
        access.allow(&a, &shared).unwrap();
        let list = access.folders(&a);
        assert_eq!(list.len(), 1, "once");
        assert!(access.folders(&b).is_empty(), "only for that project");
        assert!(access.allow(&a, &d.path().join(".ssh")).is_err());
        assert!(access.allow(&a, &d.path().join("nope")).is_err());
        access.remove(&a, &list[0]).unwrap();
        assert!(access.folders(&a).is_empty());
    }

    #[test]
    fn paths_read_naturally() {
        assert_eq!(plain(Path::new(r"\\?\C:\Videos")), r"C:\Videos");
        assert_eq!(plain(Path::new(r"\\?\UNC\nas\v")), r"\\nas\v");
        assert_eq!(plain(Path::new("/home/me")), "/home/me");
    }
}
