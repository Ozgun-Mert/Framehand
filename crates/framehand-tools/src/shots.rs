//! `web_screenshot` and `web_clip`: pages as pictures and short scrolling
//! clips, in the project with their address on record (M10).

use super::*;
use crate::browser::{Browser, Device, Part};
use crate::web::clean;
use framehand_core::media::WebSource;
use framehand_core::project::now_secs;
use std::time::{Duration, Instant};

/// Frames per second of a page clip.
const FPS: u32 = 30;

fn device(args: &Value) -> ToolResult<Device> {
    match opt_s(args, "device").unwrap_or("desktop") {
        "desktop" => Ok(Device::Desktop),
        "phone" => Ok(Device::Phone),
        o => bad(format!("device must be desktop or phone, not {o}")),
    }
}

fn part(args: &Value) -> Part {
    Part {
        selector: opt_s(args, "selector").map(String::from),
        text: opt_s(args, "text").map(String::from),
    }
}

/// A folder for files on their way into the project.
pub(crate) fn waiting_room() -> ToolResult<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let d = std::env::temp_dir().join(format!(
        "framehand-web-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&d)
        .map_err(|e| ToolError::BadArgs(format!("{}: {e}", d.display())))?;
    Ok(d)
}

/// Bring a file from the web into the project, with where it's from.
pub(crate) fn keep(
    project: &mut Project,
    sc: &Sidecar,
    file: &Path,
    name: &str,
    web: WebSource,
    license: Option<String>,
) -> ToolResult<MediaRecord> {
    let p = framehand_media::probe(sc, file)?;
    let mut rec = project.import(file, ImportMode::Copy, p.kind, p.info)?;
    rec.name = name.chars().take(80).collect();
    rec.web = Some(web);
    rec.license = license;
    rec.tags = vec!["web".into()];
    project.update_media(&rec)?;
    Ok(rec)
}

impl Workspace {
    fn page_address(&mut self, args: &Value) -> ToolResult<String> {
        self.web_on()?;
        let address = clean(s(args, "address")?, self.link.reach).map_err(ToolError::BadArgs)?;
        self.may_open(&address)?;
        Ok(address)
    }

    pub(crate) fn web_screenshot(&mut self, args: &Value) -> ToolResult<Output> {
        let address = self.page_address(args)?;
        let sc = self.sidecar()?;
        let fail = |e: String| ToolError::BadArgs(format!("couldn't picture {address}: {e}"));
        let mut page = Browser::open(&address, device(args)?, self.link.reach).map_err(fail)?;
        let png = page
            .picture(&part(args), b(args, "whole_page"))
            .map_err(fail)?;
        let at = page.address().map_err(fail)?;
        drop(page);
        let host = page::host(&at);
        let dir = waiting_room()?;
        let file = dir.join(format!("{}.png", host.replace(['.', ':'], "-")));
        let done = (|| {
            std::fs::write(&file, &png)
                .map_err(|e| ToolError::BadArgs(format!("{}: {e}", file.display())))?;
            let info = framehand_media::probe(&sc, &file)?.info;
            let (w, h) = (info.width.unwrap_or(1000), info.height.unwrap_or(1000));
            // Small enough to read, also when the page is long.
            let width = w.min(1000).min((w as u64 * 1500 / h.max(1) as u64) as u32);
            let mut out = Output {
                text: format!("{host}, {w}x{h}"),
                images: vec![Image {
                    data: framehand_media::picture(&sc, &file, 0.0, width.max(64))?,
                    mime: "image/jpeg",
                }],
            };
            if self.switches().plan || arg(args, "save") == Some(&json!(false)) {
                out.text.push_str("\n(only to look at; not in the project)");
                return Ok(out);
            }
            let web = WebSource {
                address: at.clone(),
                page: None,
                at: now_secs(),
            };
            let name = opt_s(args, "name").unwrap_or(&host).to_string();
            let rec = keep(&mut self.project, &sc, &file, &name, web, None)?;
            out.text.push_str(&format!("\nsaved {}", media_line(&rec)));
            Ok(out)
        })();
        let _ = std::fs::remove_dir_all(&dir);
        done
    }

    pub(crate) fn web_clip(&mut self, args: &Value) -> ToolResult<Output> {
        let address = self.page_address(args)?;
        let device = device(args)?;
        let secs = f(args, "seconds").unwrap_or(6.0);
        if !(1.0..=20.0).contains(&secs) {
            return bad("seconds must be 1 to 20");
        }
        let sc = self.sidecar()?;
        let (to, reach) = (part(args), self.link.reach);
        let folder = self.project.folder().to_path_buf();
        let name = opt_s(args, "name").map(String::from);
        let dir = waiting_room()?;
        let label = format!("record {address}");
        let job = self.jobs.submit("page clip", &label, move |p| {
            let made = (|| {
                p.set(0.02, "opening the page");
                let mut page = Browser::open(&address, device, reach)?;
                let at = page.address()?;
                let frames = (secs * FPS as f64).round() as u32;
                page.scroll(&to, frames, FPS, &dir, &|f| {
                    p.set(0.1 + f * 0.8, "recording");
                    !p.cancelled()
                })?;
                drop(page);
                p.set(0.92, "saving");
                let host = page::host(&at);
                let file = dir.join(format!("{}.mp4", host.replace(['.', ':'], "-")));
                framehand_media::stills_to_video(&sc, &dir.join("%05d.jpg"), FPS, &file)
                    .map_err(|e| e.to_string())?;
                let web = WebSource {
                    address: at,
                    page: None,
                    at: now_secs(),
                };
                let mut project = Project::open(&folder).map_err(|e| e.to_string())?;
                let name = name.unwrap_or(host);
                let rec = keep(&mut project, &sc, &file, &name, web, None)
                    .map_err(|e| e.to_string())?;
                Ok(json!({"media": rec.id, "about": media_line(&rec)}))
            })();
            let _ = std::fs::remove_dir_all(&dir);
            made
        });
        // Short ones are ready within one call.
        let start = Instant::now();
        let limit = Duration::from_secs(if b(args, "wait") { 600 } else { 40 });
        while start.elapsed() < limit {
            match self.jobs.status(&job).map(|j| j.status) {
                Some(JobStatus::Done { result }) => {
                    let about = result["about"].as_str().unwrap_or_default();
                    return Ok(Output::text(format!("saved {about}")));
                }
                Some(JobStatus::Failed { error }) => {
                    return bad(format!("couldn't record the page: {error}"))
                }
                Some(JobStatus::Cancelled) | None => return bad("the recording was stopped"),
                _ => std::thread::sleep(Duration::from_millis(200)),
            }
        }
        Ok(Output::text(format!(
            "still recording as {job}; look with jobs_status until it's done"
        )))
    }

    /// A page's words after its scripts ran, for pages that are empty
    /// without them. None when there's no browser or it fails.
    pub(crate) fn drawn_page(&self, address: &str) -> Option<page::Page> {
        let mut b = Browser::open(address, Device::Desktop, self.link.reach).ok()?;
        let at = b.address().ok()?;
        Some(page::read(&b.html().ok()?, &at))
    }
}
