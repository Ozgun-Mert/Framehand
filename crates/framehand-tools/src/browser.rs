//! Pictures and clips of public web pages (plan/M10-AGENT.md section 5). The
//! Edge or Chrome that's on the PC opens the page in a hidden window of its
//! own: an empty, throwaway profile, so no cookies or sign-ins, nothing it
//! may download, and a way out that only leads to public https addresses.
//! Framehand never signs in, fills in forms or gets past a check for people.

use crate::web::{is_public, Reach};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

type Res<T> = Result<T, String>;

/// The longest a page may take to load.
const LOAD: Duration = Duration::from_secs(25);
/// The most of a long page that's pictured, in the page's own pixels.
const TALLEST: f64 = 8000.0;

/// How the page is looked at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Device {
    Desktop,
    Phone,
}

impl Device {
    /// Width, height and pixels per page pixel: 1920 and 1080 wide pictures.
    fn view(self) -> (u32, u32, f64) {
        match self {
            Device::Desktop => (1440, 810, 4.0 / 3.0),
            Device::Phone => (390, 844, 1080.0 / 390.0),
        }
    }
}

/// What of the page to show.
#[derive(Debug, Clone, Default)]
pub struct Part {
    pub selector: Option<String>,
    pub text: Option<String>,
}

/// The Edge or Chrome on this PC.
pub fn find() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FRAMEHAND_BROWSER").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let mut places: Vec<PathBuf> = vec![];
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            let Some(root) = std::env::var_os(var).map(PathBuf::from) else {
                continue;
            };
            places.push(root.join(r"Microsoft\Edge\Application\msedge.exe"));
            places.push(root.join(r"Google\Chrome\Application\chrome.exe"));
        }
    } else if cfg!(target_os = "macos") {
        for p in [
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ] {
            places.push(Path::new("/Applications").join(p));
        }
    } else {
        let path = std::env::var_os("PATH").unwrap_or_default();
        for name in [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
        ] {
            places.extend(std::env::split_paths(&path).map(|d| d.join(name)));
        }
    }
    places.into_iter().find(|p| p.is_file())
}

/// The browser's only way out: a tunnel to public https addresses. Names are
/// looked up here, so one that leads to this PC or the home network is
/// refused for every picture, script and redirect too.
struct Gate {
    port: u16,
    closed: Arc<AtomicBool>,
}

impl Gate {
    fn open() -> Res<Self> {
        let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        let closed = Arc::new(AtomicBool::new(false));
        let stop = closed.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(c) = c {
                    std::thread::spawn(move || tunnel(c));
                }
            }
        });
        Ok(Self { port, closed })
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        // Wakes the thread that waits for the next connection.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// Where "CONNECT host:443" may go.
fn target(head: &str) -> Option<std::net::SocketAddr> {
    let mut first = head.lines().next()?.split(' ');
    if first.next()? != "CONNECT" {
        return None;
    }
    let to = first.next()?;
    if !to.ends_with(":443") {
        return None;
    }
    let all: Vec<_> = to.to_socket_addrs().ok()?.collect();
    if all.iter().any(|a| !is_public(a.ip())) {
        return None;
    }
    // IPv4 first: many home networks have no working IPv6.
    all.iter().find(|a| a.is_ipv4()).or(all.first()).copied()
}

fn tunnel(mut c: TcpStream) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(10)));
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 || !matches!(c.read(&mut byte), Ok(1)) {
            return;
        }
        head.push(byte[0]);
    }
    let out = target(&String::from_utf8_lossy(&head))
        .and_then(|a| TcpStream::connect_timeout(&a, Duration::from_secs(10)).ok());
    let Some(mut out) = out else {
        let _ = c.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    let _ = c.set_read_timeout(None);
    if c.write_all(b"HTTP/1.1 200 OK\r\n\r\n").is_err() {
        return;
    }
    let (Ok(mut c2), Ok(mut out2)) = (c.try_clone(), out.try_clone()) else {
        return;
    };
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut c2, &mut out2);
        let _ = out2.shutdown(Shutdown::Write);
    });
    let _ = std::io::copy(&mut out, &mut c);
    let _ = c.shutdown(Shutdown::Both);
}

/// Hidden windows that are open now, to close them when the program ends.
static LIVE: Mutex<Vec<Arc<Mutex<Child>>>> = Mutex::new(vec![]);

/// Close every hidden window. For the end of the program: threads that still
/// use one don't get to clean up.
pub fn close_all() {
    for c in LIVE.lock().unwrap_or_else(|p| p.into_inner()).drain(..) {
        if let Ok(mut c) = c.lock() {
            let _ = c.kill();
        }
    }
}

/// A hidden window with one page.
pub struct Browser {
    child: Arc<Mutex<Child>>,
    profile: PathBuf,
    ws: WebSocket<TcpStream>,
    session: Option<String>,
    next: u64,
    device: Device,
    reach: Reach,
    _gate: Option<Gate>,
}

/// Hides what covers a page: cookie questions are hidden, never answered.
const TIDY: &str = r#"(() => {
  if (!document.getElementById('fh-tidy')) {
    const s = document.createElement('style');
    s.id = 'fh-tidy';
    s.textContent = `html { scroll-behavior: auto !important; }
      #onetrust-consent-sdk, #CybotCookiebotDialog, #CybotCookiebotDialogBodyUnderlay, #usercentrics-root,
      #didomi-host, #qc-cmp2-container, #truste-consent-track, #cookiescript_injected, .cc-window, .cky-consent-container,
      .osano-cm-window, #sp_message_container, [id^="sp_message_container"], #cookie-banner, #cookie-consent, .cookie-banner, .cookie-consent
      { display: none !important; }`;
    document.documentElement.append(s);
  }
  for (const e of document.querySelectorAll('div, section, aside, dialog, form')) {
    const c = getComputedStyle(e);
    if (c.position !== 'fixed' && c.position !== 'sticky' && e.tagName !== 'DIALOG') continue;
    const t = (e.innerText || '').slice(0, 3000);
    if (t.length < 3000 && /cookie|consent|gdpr|çerez/i.test(t) && /accept|agree|allow|reject|decline|got it|ok\b|kabul|reddet/i.test(t)) {
      e.style.setProperty('display', 'none', 'important');
    }
  }
  for (const e of [document.documentElement, document.body]) {
    if (e && getComputedStyle(e).overflowY === 'hidden') e.style.setProperty('overflow-y', 'visible', 'important');
  }
})()"#;

/// A page that only asks whether a person is looking.
const CHECK: &str = r#"(() => {
  const text = (document.body?.innerText || '').trim();
  const asks = /^just a moment|verify (that )?you are (a )?human|are you a robot|unusual traffic|checking your browser|attention required/i;
  const frame = document.querySelector('iframe[src*="challenges.cloudflare.com"], iframe[src*="hcaptcha.com"], iframe[title*="captcha" i]');
  return (asks.test(document.title) || asks.test(text)) && text.length < 1500 || (!!frame && text.length < 400);
})()"#;

/// Moving things stand still, and what fades in is there.
const STILL: &str =
    "for (const a of document.getAnimations()) { try { a.finish(); } catch { a.pause(); } }";

/// Finds a part of the page and says where it is.
const FIND: &str = r#"((selector, text) => {
  const seen = (e) => { const r = e.getBoundingClientRect(); return r.width > 4 && r.height > 4 && getComputedStyle(e).visibility !== 'hidden'; };
  let el = null;
  if (selector) { try { el = [...document.querySelectorAll(selector)].find(seen) ?? null; } catch { return null; } }
  else if (text) {
    const want = text.toLowerCase().replace(/\s+/g, ' ').trim();
    const has = (e) => (e.innerText || '').toLowerCase().replace(/\s+/g, ' ').includes(want);
    el = document.body;
    if (!has(el)) return null;
    for (;;) { const next = [...el.children].find((c) => seen(c) && has(c)); if (!next) break; el = next; }
    while (el.parentElement && el.parentElement !== document.body) {
      const r = el.getBoundingClientRect();
      if (r.width >= 280 && r.height >= 90) break;
      el = el.parentElement;
    }
  }
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return { x: r.left + scrollX, y: r.top + scrollY, width: r.width, height: r.height };
})"#;

impl Browser {
    /// Open a page in a hidden window and wait until it's drawn.
    pub fn open(address: &str, device: Device, reach: Reach) -> Res<Self> {
        let exe = find().ok_or("Edge or Chrome isn't installed, so pages can't be pictured")?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let profile = std::env::temp_dir().join(format!(
            "framehand-page-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&profile);
        std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
        let gate = match reach {
            Reach::Public => Some(Gate::open()?),
            Reach::Anywhere => None,
        };
        let mut cmd = Command::new(exe);
        cmd.args([
            "--headless=new",
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-default-apps",
            "--mute-audio",
            "--hide-scrollbars",
            // Nothing may go around the gate.
            "--disable-quic",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
        ])
        .arg(format!("--user-data-dir={}", profile.display()));
        if let Some(g) = &gate {
            cmd.arg(format!("--proxy-server=http://127.0.0.1:{}", g.port))
                .arg("--proxy-bypass-list=<-loopback>");
        }
        cmd.arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = cmd
            .spawn()
            .map_err(|e| format!("the browser didn't start: {e}"))?;
        let child = Arc::new(Mutex::new(child));
        LIVE.lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(child.clone());
        let ws = match connect(&profile) {
            Ok(ws) => ws,
            Err(e) => {
                end(&child, &profile);
                return Err(e);
            }
        };
        let mut b = Self {
            child,
            profile,
            ws,
            session: None,
            next: 0,
            device,
            reach,
            _gate: gate,
        };
        b.load(address)?;
        Ok(b)
    }

    /// Ask the browser something and wait for the answer.
    fn call(&mut self, method: &str, params: Value) -> Res<Value> {
        self.next += 1;
        let id = self.next;
        self.say(id, method, params)?;
        let start = Instant::now();
        loop {
            if start.elapsed() > Duration::from_secs(40) {
                return Err("the page stopped answering".into());
            }
            let text = match self.ws.read() {
                Ok(Message::Text(t)) => t,
                Ok(_) => continue,
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue
                }
                Err(e) => return Err(format!("the browser closed: {e}")),
            };
            let v: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
            // A page's own pop-up question would stop everything.
            if v["method"] == "Page.javascriptDialogOpening" {
                self.next += 1;
                self.say(
                    self.next,
                    "Page.handleJavaScriptDialog",
                    json!({"accept": false}),
                )?;
                continue;
            }
            if v["id"] == json!(id) {
                if let Some(e) = v["error"]["message"].as_str() {
                    return Err(e.to_string());
                }
                return Ok(v["result"].clone());
            }
        }
    }

    fn say(&mut self, id: u64, method: &str, params: Value) -> Res<()> {
        let mut m = json!({"id": id, "method": method, "params": params});
        if let Some(s) = &self.session {
            m["sessionId"] = json!(s);
        }
        self.ws
            .send(Message::text(m.to_string()))
            .map_err(|e| format!("the browser closed: {e}"))
    }

    fn eval(&mut self, js: &str) -> Res<Value> {
        let r = self.call(
            "Runtime.evaluate",
            json!({"expression": js, "returnByValue": true, "awaitPromise": true}),
        )?;
        if let Some(e) = r["exceptionDetails"]["text"].as_str() {
            return Err(format!("the page: {e}"));
        }
        Ok(r["result"]["value"].clone())
    }

    fn load(&mut self, address: &str) -> Res<()> {
        self.call("Browser.setDownloadBehavior", json!({"behavior": "deny"}))?;
        let t = self.call("Target.createTarget", json!({"url": "about:blank"}))?;
        let s = self.call(
            "Target.attachToTarget",
            json!({"targetId": t["targetId"], "flatten": true}),
        )?;
        self.session = s["sessionId"].as_str().map(String::from);
        self.call("Page.enable", json!({}))?;
        let (w, h, scale) = self.device.view();
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": w, "height": h, "deviceScaleFactor": scale,
                "mobile": self.device == Device::Phone}),
        )?;
        let r = self.call("Page.navigate", json!({"url": address}))?;
        if let Some(e) = r["errorText"].as_str().filter(|e| !e.is_empty()) {
            return Err(format!("the page didn't open ({e})"));
        }
        let start = Instant::now();
        while start.elapsed() < LOAD {
            if self.eval("document.readyState")? == "complete" {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        // Fonts and what the page draws right after loading.
        self.eval("Promise.race([document.fonts.ready.then(() => 1), new Promise((r) => setTimeout(r, 3000))])")?;
        std::thread::sleep(Duration::from_millis(1200));
        if self.reach == Reach::Public && !self.address()?.starts_with("https://") {
            return Err("the page went to an address that can't be opened".into());
        }
        if self.eval(CHECK)? == true {
            return Err("the site first asks whether a person is looking, and Framehand doesn't get past that. The user can add a picture of it themselves.".into());
        }
        self.eval(TIDY)?;
        Ok(())
    }

    /// Where the page is now, after redirects.
    pub fn address(&mut self) -> Res<String> {
        Ok(self
            .eval("location.href")?
            .as_str()
            .unwrap_or_default()
            .into())
    }

    /// The page as it's drawn, for pages that are empty without scripts.
    pub fn html(&mut self) -> Res<String> {
        Ok(self
            .eval("document.documentElement.outerHTML")?
            .as_str()
            .unwrap_or_default()
            .into())
    }

    /// Scroll through once, so pictures that load late are there.
    fn wake(&mut self) -> Res<()> {
        self.eval(
            "(async () => { for (let y = 0, n = 0; y < document.documentElement.scrollHeight && n < 14; y += innerHeight * 0.8, n++) { scrollTo(0, y); await new Promise((r) => setTimeout(r, 130)); } scrollTo(0, 0); await new Promise((r) => setTimeout(r, 350)); })()",
        )?;
        self.eval(TIDY)?;
        self.eval(STILL)?;
        Ok(())
    }

    fn find(&mut self, part: &Part) -> Res<(f64, f64, f64, f64)> {
        let at = self.eval(&format!(
            "{FIND}({}, {})",
            json!(part.selector),
            json!(part.text)
        ))?;
        let n = |k: &str| at[k].as_f64();
        match (n("x"), n("y"), n("width"), n("height")) {
            (Some(x), Some(y), Some(w), Some(h)) => Ok((x.max(0.0), y.max(0.0), w, h)),
            _ => Err("that part isn't on the page".into()),
        }
    }

    fn capture(&mut self, mut params: Value) -> Res<Vec<u8>> {
        use base64::Engine;
        params["optimizeForSpeed"] = json!(true);
        let r = self.call("Page.captureScreenshot", params)?;
        base64::engine::general_purpose::STANDARD
            .decode(r["data"].as_str().unwrap_or_default())
            .map_err(|e| e.to_string())
    }

    /// A PNG of the first screen, the whole page or one part of it.
    pub fn picture(&mut self, part: &Part, whole: bool) -> Res<Vec<u8>> {
        self.wake()?;
        let (w, h, _) = self.device.view();
        let (x, y, w, h) = if part.selector.is_some() || part.text.is_some() {
            self.find(part)?
        } else if whole {
            let tall = self.eval("document.documentElement.scrollHeight")?;
            (0.0, 0.0, w as f64, tall.as_f64().unwrap_or(h as f64))
        } else {
            (0.0, 0.0, w as f64, h as f64)
        };
        self.capture(json!({"format": "png", "captureBeyondViewport": true,
            "clip": {"x": x, "y": y, "width": w.max(1.0), "height": h.clamp(1.0, TALLEST), "scale": 1}}))
    }

    /// Scroll down the page smoothly and keep every frame as a JPEG in `dir`.
    /// Goes to a part of the page, or as far as looks calm in this time.
    pub fn scroll(
        &mut self,
        to: &Part,
        frames: u32,
        fps: u32,
        dir: &Path,
        on: &dyn Fn(f32) -> bool,
    ) -> Res<()> {
        self.wake()?;
        let (_, view, _) = self.device.view();
        let tall = self.eval("document.documentElement.scrollHeight")?;
        let bottom = (tall.as_f64().unwrap_or(0.0) - view as f64).max(0.0);
        let calm = view as f64 * 0.7 * frames as f64 / fps as f64;
        let end = if to.selector.is_some() || to.text.is_some() {
            let (_, y, _, h) = self.find(to)?;
            (y - (view as f64 - h).max(0.0) / 2.0).clamp(0.0, bottom)
        } else {
            bottom.min(calm)
        };
        // Rest a moment at both ends.
        let rest = (fps / 2).min(frames / 6);
        let moving = (frames - 2 * rest).max(1) as f64;
        for i in 0..frames {
            if !on(i as f32 / frames as f32) {
                return Err("stopped".into());
            }
            let t = ((i as f64 - rest as f64) / moving).clamp(0.0, 1.0);
            let y = end * t * t * (3.0 - 2.0 * t);
            self.eval(&format!("scrollTo(0, {y:.2}); {STILL}"))?;
            let jpg = self.capture(json!({"format": "jpeg", "quality": 92}))?;
            std::fs::write(dir.join(format!("{i:05}.jpg")), jpg).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// The browser writes where it listens into its profile folder.
fn connect(profile: &Path) -> Res<WebSocket<TcpStream>> {
    let start = Instant::now();
    let (port, path) = loop {
        let said = std::fs::read_to_string(profile.join("DevToolsActivePort")).unwrap_or_default();
        let mut l = said.lines();
        if let (Some(Ok(port)), Some(path)) = (l.next().map(str::parse::<u16>), l.next()) {
            break (port, path.to_string());
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err("the browser didn't start in time".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let s = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    let _ = s.set_nodelay(true);
    // The first answer is waited for in one piece.
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    // Pictures of long pages are large messages.
    let config = WebSocketConfig::default()
        .max_message_size(None)
        .max_frame_size(None);
    let (ws, _) = tungstenite::client::client_with_config(
        format!("ws://127.0.0.1:{port}{path}"),
        s,
        Some(config),
    )
    .map_err(|e| format!("the browser didn't answer: {e}"))?;
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(500)));
    Ok(ws)
}

/// Close the window and take its throwaway profile away.
fn end(child: &Arc<Mutex<Child>>, profile: &Path) {
    LIVE.lock()
        .unwrap_or_else(|p| p.into_inner())
        .retain(|c| !Arc::ptr_eq(c, child));
    if let Ok(mut c) = child.lock() {
        let _ = c.kill();
        let _ = c.wait();
    }
    // Its helpers let go of the files a moment later.
    for _ in 0..20 {
        if std::fs::remove_dir_all(profile).is_ok() || !profile.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.session = None;
        self.next += 1;
        // Asked nicely, its helper programs end too.
        if self.say(self.next, "Browser.close", json!({})).is_ok() {
            for _ in 0..20 {
                if matches!(self.child.lock().map(|mut c| c.try_wait()), Ok(Ok(Some(_)))) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        end(&self.child, &self.profile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_only_leads_out() {
        for no in [
            "CONNECT localhost:443 HTTP/1.1",
            "CONNECT 127.0.0.1:443 HTTP/1.1",
            "CONNECT [::1]:443 HTTP/1.1",
            "CONNECT 192.168.1.1:443 HTTP/1.1",
            "CONNECT 8.8.8.8:80 HTTP/1.1",
            "GET http://8.8.8.8/ HTTP/1.1",
            "",
        ] {
            assert!(target(no).is_none(), "{no}");
        }
        assert!(target("CONNECT 8.8.8.8:443 HTTP/1.1").is_some());

        let g = Gate::open().unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", g.port)).unwrap();
        c.write_all(b"CONNECT localhost:443 HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut said = String::new();
        c.read_to_string(&mut said).unwrap();
        assert!(said.starts_with("HTTP/1.1 403"), "{said}");
    }
}
