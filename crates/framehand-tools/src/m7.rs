//! M7 tools: bring a clip or picture that the agent generated with a
//! connected generation service (Higgsfield, with the user's own
//! subscription) into the project, with its prompt and model on record
//! (RULES 2). Framehand never calls the service itself; the agent's CLI does,
//! through the service's own MCP server.

use super::*;
use std::io::{Read, Write};

/// Largest file Framehand downloads for one generation.
const MAX_BYTES: u64 = 4 << 30;

/// Check a download address: https only, a host name (no IP addresses, no
/// local names), no user info.
pub fn check_url(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or("the address must start with https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err("the address can't carry a user name".into());
    }
    let host = authority
        .rsplit_once(':')
        .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
        .map(|(h, _)| h)
        .unwrap_or(authority)
        .to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    if host.is_empty()
        || host.starts_with('[')
        || host.parse::<std::net::Ipv4Addr>().is_ok()
        || !host.contains('.')
        || host == "localhost"
        || [".localhost", ".local", ".internal", ".lan", ".home.arpa"]
            .iter()
            .any(|s| host.ends_with(s))
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err(format!("{host:?} isn't a public web address"));
    }
    Ok(())
}

/// File extension for a download: the address's own if it's a media one,
/// otherwise from the content type.
pub(crate) fn extension(url: &str, content_type: &str) -> Option<String> {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let from_url = path
        .rsplit('/')
        .next()
        .and_then(|n| n.rsplit_once('.'))
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| {
            framehand_core::media::kind_from_extension(Path::new(&format!("x.{e}"))).is_some()
        });
    if from_url.is_some() {
        return from_url;
    }
    let ct = content_type.split(';').next().unwrap_or_default().trim();
    Some(
        match ct {
            "video/mp4" => "mp4",
            "video/quicktime" => "mov",
            "video/webm" => "webm",
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            "image/svg+xml" => "svg",
            "audio/ogg" => "ogg",
            "audio/flac" | "audio/x-flac" => "flac",
            "audio/mpeg" => "mp3",
            "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
            "audio/mp4" => "m4a",
            _ => return None,
        }
        .into(),
    )
}

fn download(url: &str, dir: &Path, stem: &str) -> Result<PathBuf, String> {
    // The system's TLS (SChannel on Windows), https only, redirects too.
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .build()
        .into();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("download: {e}"))?;
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let media_type = ["video/", "image/", "audio/"]
        .iter()
        .any(|p| ct.starts_with(p))
        || ct.starts_with("application/octet-stream")
        || ct.starts_with("binary/octet-stream");
    if !media_type {
        return Err(format!(
            "the address gave {ct:?}, not a video, image or sound"
        ));
    }
    let ext = extension(url, &ct).ok_or("couldn't tell what kind of file this is")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{stem}.{ext}"));
    let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut body = resp.into_body();
    let mut reader = body.as_reader();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > MAX_BYTES {
            drop(out);
            let _ = std::fs::remove_file(&path);
            return Err("the file is larger than 4 GB".into());
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    out.flush().map_err(|e| e.to_string())?;
    Ok(path)
}

impl Workspace {
    pub(crate) fn generation_import(&mut self, args: &Value) -> ToolResult<Output> {
        let url = s(args, "url")?;
        let prompt = s(args, "prompt")?;
        let model = s(args, "model")?;
        let source = opt_s(args, "source").unwrap_or("higgsfield");
        if !source
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return bad("source: letters, digits, - or _");
        }
        check_url(url).map_err(ToolError::BadArgs)?;
        let dir = self.project.root().join("cache").join("generated");
        let stem = format!("{source}-{}", now_secs_tool());
        let file = download(url, &dir, &stem).map_err(ToolError::BadArgs)?;
        let res = self.import_generated(&file, args, prompt, model, source);
        let _ = std::fs::remove_file(&file);
        res
    }

    /// Import a generated file that is already on disk (also used by tests).
    pub fn import_generated(
        &mut self,
        file: &Path,
        args: &Value,
        prompt: &str,
        model: &str,
        source: &str,
    ) -> ToolResult<Output> {
        let sc = self.sidecar()?;
        let p = framehand_media::probe(&sc, file)?;
        let mut rec = self
            .project
            .import(file, ImportMode::Copy, p.kind, p.info)?;
        let characters: Vec<String> = arg(args, "characters")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let mut tags: Vec<String> = arg(args, "tags")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        for t in ["generated", source] {
            if !tags.iter().any(|x| x == t) {
                tags.push(t.into());
            }
        }
        if let Some(n) = opt_s(args, "name") {
            rec.name = n.chars().take(80).collect();
        }
        rec.license = Some(format!("generated: {source} (your own subscription)"));
        rec.tags = tags;
        rec.description = Some(prompt.chars().take(80).collect());
        rec.generated = Some(framehand_core::media::Generated {
            prompt: prompt.into(),
            model: model.into(),
            character_ids: characters,
            source: Some(source.into()),
            job: opt_s(args, "job").map(String::from),
        });
        self.project.update_media(&rec)?;
        Ok(Output::text(format!("imported {}", media_line(&rec))))
    }
}

fn now_secs_tool() -> u64 {
    framehand_core::project::now_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_addresses() {
        for ok in [
            "https://cdn.higgsfield.ai/out/abc.mp4",
            "https://d1.cloudfront.net/x.png?sig=1",
            "https://example.com:443/v",
        ] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://cdn.higgsfield.ai/a.mp4",
            "file:///C:/secret.mp4",
            "https://127.0.0.1/a.mp4",
            "https://[::1]/a.mp4",
            "https://localhost/a.mp4",
            "https://printer.local/a.mp4",
            "https://user:pw@example.com/a.mp4",
            "https://intranet/a.mp4",
            "https://169.254.169.254/latest",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn extension_from_address_or_type() {
        assert_eq!(
            extension("https://a.b/c/clip.MP4?x=1", "application/octet-stream").as_deref(),
            Some("mp4")
        );
        assert_eq!(
            extension("https://a.b/c/12345", "video/quicktime").as_deref(),
            Some("mov")
        );
        assert_eq!(
            extension("https://a.b/c/run.exe", "application/octet-stream"),
            None
        );
    }
}
