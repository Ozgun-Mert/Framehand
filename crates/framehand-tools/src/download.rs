//! `web_download`: a picture, sound or video from the web for the project
//! (plan/M10-AGENT.md section 5). It's fetched to a waiting place first; the
//! user sees what it is, where it's from and the license found, and only
//! their yes brings it in.

use super::*;
use crate::page;
use crate::shots::keep;
use crate::web::{clean, get};
use framehand_core::media::WebSource;
use framehand_core::project::{now_secs, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::time::Duration;

/// Largest file that's downloaded.
const MOST: u64 = 1 << 30;
/// How long a file waits for the user's answer.
const WAITS: u64 = 24 * 60 * 60;

/// A file that waits for the user's yes, with what the card says about it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Waiting {
    address: String,
    file: String,
    name: String,
    license: Option<String>,
    at: u64,
}

/// "clip.mp4" from an address, without what doesn't belong in a name.
fn name_of(address: &str) -> String {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default();
    let name: String = last.chars().take(80).collect();
    if name.is_empty() || !path.contains("://") || path.matches('/').count() < 3 {
        page::host(address)
    } else {
        name
    }
}

impl Workspace {
    fn waiting_place(&self, address: &str) -> PathBuf {
        self.project
            .root()
            .join("cache")
            .join("web")
            .join(framehand_core::folder::id_for(address))
    }

    /// Fetch a file and find out about it, or take the one that waits already.
    fn fetch(&mut self, address: &str, on: Option<&str>) -> ToolResult<(PathBuf, Waiting)> {
        let dir = self.waiting_place(address);
        let known: Option<Waiting> = std::fs::read(dir.join("about.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        if let Some(w) = known.filter(|w| w.address == address) {
            return Ok((dir, w));
        }
        let fail = |e: String| ToolError::BadArgs(format!("couldn't get {address}: {e}"));
        let license = match on {
            Some(p) => {
                let got = get(p, self.link.reach, Duration::from_secs(30))
                    .map_err(|e| ToolError::BadArgs(format!("couldn't open {p}: {e}")))?;
                let mut html = Vec::new();
                got.body
                    .take(6 << 20)
                    .read_to_end(&mut html)
                    .map_err(|e| fail(e.to_string()))?;
                page::find_license(&String::from_utf8_lossy(&html), &got.address)
            }
            None => page::find_license("", address),
        };
        let mut got = get(address, self.link.reach, Duration::from_secs(600)).map_err(fail)?;
        if got.kind.contains("html") {
            return bad(format!(
                "{address} is a page, not a file. Read it with web_read and use the address of the picture, sound or video itself."
            ));
        }
        let ext = m7::extension(&got.address, &got.kind)
            .or_else(|| m7::extension(address, &got.kind))
            .ok_or_else(|| {
                fail(format!(
                    "it isn't a picture, sound or video ({})",
                    got.kind
                ))
            })?;
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
        let w = Waiting {
            address: address.into(),
            file: format!("file.{ext}"),
            name: name_of(address),
            license,
            at: now_secs(),
        };
        let saved = (|| {
            let mut out = std::fs::File::create(dir.join(&w.file))?;
            let n = std::io::copy(&mut got.body.by_ref().take(MOST + 1), &mut out)?;
            if n > MOST {
                return Err(std::io::Error::other("it's larger than 1 GB"));
            }
            out.flush()
        })();
        if let Err(e) = saved {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(fail(e.to_string()));
        }
        write_json_atomic(&dir.join("about.json"), &w)?;
        Ok((dir, w))
    }

    /// Files nobody said yes or no to for a day.
    fn clear_old_downloads(&self) {
        let place = self.project.root().join("cache").join("web");
        for d in std::fs::read_dir(place).into_iter().flatten().flatten() {
            let at = std::fs::read(d.path().join("about.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Waiting>(&b).ok())
                .map_or(0, |w| w.at);
            if at + WAITS < now_secs() {
                let _ = std::fs::remove_dir_all(d.path());
            }
        }
    }

    pub(crate) fn web_download(&mut self, args: &Value) -> ToolResult<Output> {
        self.web_on()?;
        let address = clean(s(args, "address")?, self.link.reach).map_err(ToolError::BadArgs)?;
        let on = match opt_s(args, "page") {
            Some(p) => Some(clean(p, self.link.reach).map_err(ToolError::BadArgs)?),
            None => None,
        };
        if self.link.chat.is_none() || self.link.config.is_none() {
            return bad("downloads need the user's yes in Framehand's own chat; ask them to add the file themselves");
        }
        if let Some(m) = self
            .project
            .media()?
            .iter()
            .find(|m| m.web.as_ref().is_some_and(|w| w.address == address))
        {
            return Ok(Output::text(format!("already there: {}", media_line(m))));
        }
        self.may_open(&address)?;
        if let Some(p) = &on {
            self.may_open(p)?;
        }
        self.clear_old_downloads();
        let (dir, w) = self.fetch(&address, on.as_deref())?;
        let done = self.offer(&dir, &w, on, args);
        // It stays only while its card still waits.
        let waits = self.link.config.as_deref().is_some_and(|c| {
            asks::Asks::new(c)
                .list()
                .iter()
                .any(|a| a.kind == "download" && a.key == address)
        });
        if !waits {
            let _ = std::fs::remove_dir_all(&dir);
        }
        done
    }

    fn offer(
        &mut self,
        dir: &Path,
        w: &Waiting,
        on: Option<String>,
        args: &Value,
    ) -> ToolResult<Output> {
        use base64::Engine;
        let sc = self.sidecar()?;
        let file = dir.join(&w.file);
        let found = framehand_media::probe(&sc, &file)
            .map_err(|_| ToolError::BadArgs(format!("{} can't be read as media", w.address)))?;
        if found.kind == MediaKind::Audio && w.license.is_none() {
            return bad("no license was found for that sound, and Framehand only uses sound with one. Give the page that names its license, look for another one (such as CC0 music), or ask the user for a file of their own.");
        }
        let picture = match found.kind {
            MediaKind::Image | MediaKind::Video => {
                let at = found.info.duration_secs.unwrap_or(0.0) / 3.0;
                let at = if found.kind == MediaKind::Video { at } else { 0.0 };
                let wide = found.info.width.unwrap_or(480).clamp(16, 480);
                framehand_media::picture(&sc, &file, at, wide)
                    .ok()
                    .map(|j| base64::engine::general_purpose::STANDARD.encode(j))
            }
            _ => None,
        };
        let name = opt_s(args, "name").unwrap_or(&w.name).to_string();
        let data = json!({
            "address": w.address,
            "from": page::host(on.as_deref().unwrap_or(&w.address)),
            "name": name,
            "kind": format!("{:?}", found.kind).to_lowercase(),
            "seconds": found.info.duration_secs.filter(|_| found.kind != MediaKind::Image),
            "size": found.info.width.zip(found.info.height),
            "license": w.license,
            "picture": picture,
        });
        self.ask_ok(
            "download",
            &w.address,
            data,
            "the user doesn't want that file. Go on without it.",
        )?;
        let web = WebSource {
            address: w.address.clone(),
            page: on,
            at: now_secs(),
        };
        let rec = keep(&mut self.project, &sc, &file, &name, web, w.license.clone())?;
        let mut t = format!("the user allowed it. saved {}", media_line(&rec));
        if rec.license.is_none() {
            t.push_str("\nno license was found; tell the user so when you're done");
        }
        Ok(Output::text(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_the_address() {
        assert_eq!(name_of("https://a.b/x/sea.mp4?dl=1"), "sea.mp4");
        assert_eq!(name_of("https://a.b/x/"), "a.b");
        assert_eq!(name_of("https://a.b"), "a.b");
    }
}
