//! M10: the agent looks at files and web pages. It reads the project's folder
//! and folders the user allowed, never passwords or keys, and web pages only
//! while the user has the internet on.

use framehand_core::project::Project;
use framehand_core::{Author, Format, Rational};
use framehand_tools::access::Access;
use framehand_tools::asks::Asks;
use framehand_tools::switches::{SwitchStore, Switches};
use framehand_tools::{Reach, Workspace};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const VIDEO: &str = "vid_1";

struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    /// A project, another folder next to it, and the app's settings folder.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = Self { dir };
        for (f, text) in [
            ("project/notes.md", "# Ad\nThe secret colour is teal."),
            ("project/.env", "KEY=1"),
            ("other/README.md", "FormSynced fills forms.\nIt is fast."),
            ("other/src/app.ts", "export const NAME = 'FormSynced';"),
            ("other/.env.local", "TOKEN=abc"),
            ("other/node_modules/x/index.js", "FormSynced"),
            ("other/key.txt", "-----BEGIN PRIVATE KEY-----\nFormSynced"),
        ] {
            let f = p.at(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let format = Format::new(320, 180, Rational::fps(25));
        Project::create_in_folder(&p.project(), "Ads", format).unwrap();
        p
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn project(&self) -> PathBuf {
        self.at("project")
    }

    fn config(&self) -> PathBuf {
        self.at("config")
    }

    /// An agent in the video's chat.
    fn agent(&self, wait: Duration) -> Workspace {
        self.outside().in_chat(VIDEO, wait)
    }

    /// An agent that isn't in the app.
    fn outside(&self) -> Workspace {
        let a = Author::Agent {
            session: "test".into(),
        };
        Workspace::open(&self.project(), a)
            .unwrap()
            .fenced()
            .with_config(Some(self.config()))
    }
}

fn call(ws: &mut Workspace, name: &str, args: Value) -> String {
    ws.call(name, &args)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .text
}

fn fails(ws: &mut Workspace, name: &str, args: Value) -> String {
    match ws.call(name, &args) {
        Ok(o) => panic!("{name} should fail, but: {}", o.text),
        Err(e) => e.to_string(),
    }
}

/// Answer the next card like the user would, and give back what it said.
fn answer(asks: &Asks, reply: impl FnOnce(&Value) -> Value) -> Value {
    for _ in 0..500 {
        if let Some(a) = asks.list().first() {
            asks.answer(&a.id, &reply(&a.data)).unwrap();
            return a.data.clone();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("nothing was asked");
}

#[test]
fn the_project_folder_is_open_without_its_secrets() {
    let p = Place::new();
    let mut ws = p.outside();
    let list = call(&mut ws, "files_list", json!({}));
    assert!(list.contains("notes.md"), "{list}");
    assert!(!list.contains(".framehand"), "{list}");
    assert!(
        list.contains("skipped, because they look like passwords or keys: .env"),
        "{list}"
    );
    let t = call(&mut ws, "files_read", json!({"path": "notes.md"}));
    assert!(t.contains("teal"), "{t}");
    let e = fails(&mut ws, "files_read", json!({"path": ".env"}));
    assert!(e.contains("never read") && !e.contains("KEY=1"), "{e}");
    let e = fails(
        &mut ws,
        "files_read",
        json!({"path": ".framehand/project.json"}),
    );
    assert!(e.contains("own folder"), "{e}");
    let hits = call(&mut ws, "files_search", json!({"query": "TEAL"}));
    assert!(hits.contains("notes.md:2:"), "{hits}");
}

#[test]
fn another_folder_opens_after_one_yes() {
    let p = Place::new();
    let other = p.at("other");
    let mut ws = p.agent(Duration::from_secs(20));
    let asks = Asks::new(&p.config());
    let user = {
        let (asks, project, folder) = (asks.clone(), p.project(), other.clone());
        let access = Access::new(&p.config());
        std::thread::spawn(move || {
            answer(&asks, |d| {
                assert!(d["folder"].as_str().unwrap().ends_with("other"));
                access.allow(&project, &folder).unwrap();
                json!({"allow": true})
            })
        })
    };
    let list = call(&mut ws, "files_list", json!({"folder": other, "depth": 3}));
    user.join().unwrap();
    assert!(list.contains("src/app.ts"), "{list}");
    assert!(list.contains("node_modules/ (not opened)"), "{list}");
    assert!(list.contains(".env.local"), "told it was skipped: {list}");
    // Everything in it, without asking again.
    let t = call(
        &mut ws,
        "files_read",
        json!({"path": other.join("src/app.ts")}),
    );
    assert!(t.contains("FormSynced"), "{t}");
    let hits = call(
        &mut ws,
        "files_search",
        json!({"query": "formsynced", "folder": other}),
    );
    assert_eq!(hits.lines().count(), 2, "{hits}");
    for f in [".env.local", "key.txt"] {
        let e = fails(&mut ws, "files_read", json!({"path": other.join(f)}));
        assert!(e.contains("never read"), "{e}");
    }
    assert!(asks.list().is_empty());
    // An agent outside the app may use what was allowed, until it's removed.
    let mut out = p.outside();
    let readme = json!({"path": other.join("README.md")});
    call(&mut out, "files_read", readme.clone());
    let access = Access::new(&p.config());
    let list = access.folders(&p.project());
    access.remove(&p.project(), &list[0]).unwrap();
    let e = fails(&mut out, "files_read", readme);
    assert!(e.contains("outside the project folder"), "{e}");
}

#[test]
fn a_no_is_a_no() {
    let p = Place::new();
    let mut ws = p.agent(Duration::from_secs(20));
    let asks = Asks::new(&p.config());
    let user = {
        let asks = asks.clone();
        std::thread::spawn(move || answer(&asks, |_| json!({"allow": false})))
    };
    let read = json!({"path": p.at("other/README.md")});
    let e = fails(&mut ws, "files_read", read.clone());
    user.join().unwrap();
    assert!(e.contains("said no"), "{e}");
    // Not asked twice, and the file next to it is no way around.
    assert!(fails(&mut ws, "files_read", read).contains("said no"));
    assert!(asks.list().is_empty());
    // A yes that the app didn't write down opens nothing.
    let mut ws = p.agent(Duration::from_secs(20));
    let user = std::thread::spawn(move || answer(&asks, |_| json!({"allow": true})));
    let e = fails(&mut ws, "files_list", json!({"folder": p.at("other")}));
    user.join().unwrap();
    assert!(e.contains("outside the project folder"), "{e}");
}

#[test]
fn a_slow_answer_is_picked_up_by_the_next_call() {
    let p = Place::new();
    let mut ws = p.agent(Duration::from_millis(50));
    let q = json!({"questions": [{"question": "How long?", "options": [{"label": "15 s"}, {"label": "30 s"}]}]});
    let e = fails(&mut ws, "ask_user", q.clone());
    assert!(e.contains("same call again"), "{e}");
    let asks = Asks::new(&p.config());
    assert_eq!(asks.list().len(), 1);
    answer(&asks, |_| json!({"answers": {"How long?": "20 s"}}));
    let t = call(&mut ws, "ask_user", q);
    assert!(t.contains("How long?\n  20 s"), "{t}");
}

/// A web server on this PC that answers every request with one page.
fn serve(kind: &'static str, body: impl Into<Vec<u8>>) -> String {
    let body: Vec<u8> = body.into();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            // Browsers open connections they don't use yet.
            let body = body.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let _ = c.read(&mut buf);
                let _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = c.write_all(&body);
            });
        }
    });
    at
}

#[test]
fn pages_are_read_while_the_internet_is_on() {
    let p = Place::new();
    let site = serve(
        "text/html; charset=utf-8",
        "<title>FormSynced</title><p>Fill forms once.</p><a href='/next?page=2&from=home'>More</a>",
    );
    let mut ws = p.agent(Duration::from_millis(50)).reaching(Reach::Anywhere);
    let t = call(&mut ws, "web_read", json!({"address": site}));
    assert!(t.contains("FormSynced") && t.contains("Fill forms once."));
    assert!(t.contains("More: http"), "{t}");
    // A link from the page is fine; the same with more text in it asks.
    let next = format!("{site}/next?page=2&from=home");
    call(&mut ws, "web_read", json!({"address": next}));
    let e = fails(
        &mut ws,
        "web_read",
        json!({"address": format!("{next}&note=the+secret+colour+is+teal")}),
    );
    assert!(e.contains("hasn't answered"), "{e}");
    assert_eq!(Asks::new(&p.config()).list()[0].kind, "address");

    // The switch counts from the next call on.
    let off = Switches {
        plan: false,
        web: false,
    };
    SwitchStore::new(&p.config())
        .set(&p.project(), VIDEO, Some(off))
        .unwrap();
    let e = fails(&mut ws, "web_read", json!({"address": site}));
    assert!(e.contains("switched the internet off"), "{e}");

    // Agents can't reach this PC.
    let mut ws = p.outside();
    let e = fails(&mut ws, "web_read", json!({"address": site}));
    assert!(e.contains("public web address"), "{e}");
}

/// Every tool that may run in Plan mode, by hand: a new tool that isn't here
/// has to be thought about.
const IN_PLAN: &[&str] = &[
    "ask_user",
    "checkpoint_list",
    "deep_check_run",
    "export_presets",
    "files_list",
    "files_read",
    "files_search",
    "footage_search",
    "jobs_status",
    "media_inspect",
    "media_list",
    "media_search",
    "media_transcribe",
    "memory_get",
    "plan_write",
    "project_overview",
    "render_contact_sheet",
    "render_frames",
    "template_list",
    "timeline_get",
    "timeline_summary",
    "validate_run",
    "video_watch",
    "web_read",
    "web_screenshot",
];

#[test]
fn nothing_changes_in_plan_mode() {
    let p = Place::new();
    let user = Project::open(&p.project())
        .unwrap()
        .create_video("Ad", None);
    let video = user.unwrap().id;
    let store = SwitchStore::new(&p.config());
    let set = |plan| {
        let s = Switches { plan, web: true };
        store.set(&p.project(), &video, Some(s)).unwrap()
    };
    set(true);
    let mut ws = p.outside().in_chat(&video, Duration::ZERO);
    for t in framehand_tools::specs::all() {
        let refused = ws
            .call(t.name, &json!({}))
            .is_err_and(|e| e.to_string().contains("Plan mode on"));
        assert_eq!(!refused, IN_PLAN.contains(&t.name), "{}", t.name);
    }
    let scenes = json!([
        {"duration": "4s", "title": "Hook", "see": "Dark screen", "text": "Still typing?"},
        {"duration": "2.5s", "title": "End", "see": "The logo"},
    ]);
    let write =
        json!({"video": video, "title": "Teaser", "scenes": scenes, "missing": ["the logo"]});
    let t = call(&mut ws, "plan_write", write.clone());
    assert!(t.contains("plan 1") && t.contains("0:06.5"), "{t}");
    call(&mut ws, "plan_write", write);
    let project = Project::open(&p.project()).unwrap();
    let plans = framehand_tools::plan::plans(&project, &video);
    assert_eq!(plans.len(), 2);
    let (a, b) = (&plans[1].scenes[0], &plans[1].scenes[1]);
    assert_eq!((a.start, a.duration, b.start), (0, 100, 100));
    let note = |plan| framehand_tools::plan::note(&project, &video, plan);
    assert!(note(true).contains("Plan mode is on") && note(true).contains("Still typing?"));
    assert_eq!(note(false), "", "not approved");

    // Approved: only the newest one, then scene by scene.
    assert!(framehand_tools::plan::accept(&project, &video, 1).is_err());
    let done = json!({"video": video, "scene": 1});
    set(false);
    assert!(fails(&mut ws, "plan_scene_done", done.clone()).contains("approved"));
    framehand_tools::plan::accept(&project, &video, 2).unwrap();
    assert!(note(false).contains("approved this plan"));
    let t = call(&mut ws, "plan_scene_done", done);
    assert!(t.contains("next is scene 2"), "{t}");
    assert!(note(false).contains("(done)"));
    call(
        &mut ws,
        "plan_scene_done",
        json!({"video": video, "scene": 2}),
    );
    assert_eq!(note(false), "", "all made");
}

/// Whether this PC has what page pictures need; CI has both.
fn can_picture() -> bool {
    let ok =
        framehand_tools::browser::find().is_some() && framehand_media::Sidecar::locate().is_ok();
    if !ok {
        eprintln!("skipped: needs Edge or Chrome, and FFmpeg");
    }
    ok
}

const SITE: &str = "<!doctype html><title>FormSynced</title><style>body{margin:0;font:20px sans-serif}
    section{height:900px;background:#0a2540;color:#fff}#price{height:300px;width:600px;background:#22aa66}
    .bar{position:fixed;bottom:0;background:red;width:100%;height:200px}</style>
    <section><h1>Fill forms once</h1></section><div id=price><h2>Prices</h2><p>Free for people</p></div>
    <section>End</section><div class=bar>We use cookies <button>Accept all</button></div>
    <script>document.querySelector('h1').textContent += ' and for all'</script>";

#[test]
fn a_page_becomes_a_picture_and_a_clip() {
    if !can_picture() {
        return;
    }
    let p = Place::new();
    let site = serve("text/html", SITE);
    let project = Project::open(&p.project()).unwrap();
    let mut ws = p.agent(Duration::ZERO).reaching(Reach::Anywhere);

    let o = ws
        .call("web_screenshot", &json!({"address": site}))
        .unwrap();
    assert!(o.text.contains("1920x1080"), "{}", o.text);
    assert_eq!(o.images.len(), 1);
    let media = project.media().unwrap();
    let shot = media.iter().find(|m| m.web.is_some()).unwrap();
    assert!(shot.web.as_ref().unwrap().address.starts_with(&site));
    // The cookie question at the bottom is hidden.
    let sc = framehand_media::Sidecar::locate().unwrap();
    let png = p.project().join(".framehand").join(&shot.path);
    let img = framehand_media::decode_image(&sc, &png, (1920, 1080)).unwrap();
    let at = ((img.height - 40) * img.width + 40) as usize * 4;
    let (r, b) = (img.data[at], img.data[at + 2]);
    assert!(r < 60 && b > 40, "{r} {b}");

    // One part, on a phone, only to look at.
    let look =
        json!({"address": site, "text": "free for people", "device": "phone", "save": false});
    let t = call(&mut ws, "web_screenshot", look);
    assert!(t.contains("only to look at"), "{t}");
    let e = fails(
        &mut ws,
        "web_screenshot",
        json!({"address": site, "text": "not there"}),
    );
    assert!(e.contains("isn't on the page"), "{e}");
    assert_eq!(project.media().unwrap().len(), media.len());

    let clip =
        json!({"address": site, "seconds": 1, "text": "Prices", "wait": true, "name": "Scroll"});
    let t = call(&mut ws, "web_clip", clip);
    assert!(t.contains("1920x1080") && t.contains("1.00s"), "{t}");
}

/// Pages that are empty until their scripts run are read as they're drawn.
#[test]
fn a_page_made_by_scripts_is_read() {
    if !can_picture() {
        return;
    }
    let p = Place::new();
    let site = serve(
        "text/html",
        "<div id=a></div><script>a.innerText = 'Made by a script.'</script>",
    );
    let mut ws = p.agent(Duration::ZERO).reaching(Reach::Anywhere);
    let t = call(&mut ws, "web_read", json!({"address": site}));
    assert!(t.contains("Made by a script."), "{t}");
}

/// A tenth of a second of silence.
fn wav() -> Vec<u8> {
    let data = [0u8; 1600];
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    for v in [1u16, 1] {
        w.extend(v.to_le_bytes());
    }
    for v in [8000u32, 16000] {
        w.extend(v.to_le_bytes());
    }
    for v in [2u16, 16] {
        w.extend(v.to_le_bytes());
    }
    w.extend(b"data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    w
}

#[test]
fn downloads_wait_for_a_yes() {
    if framehand_media::Sidecar::locate().is_err() {
        eprintln!("skipped: needs FFmpeg");
        return;
    }
    let p = Place::new();
    let project = Project::open(&p.project()).unwrap();
    let asks = Asks::new(&p.config());
    let pic = framehand_tools::png_bytes(&framehand_media::RgbaImage {
        width: 64,
        height: 48,
        data: vec![200; 64 * 48 * 4],
    });
    let pic = format!("{}/desk.png", serve("image/png", pic));
    let sound = format!("{}/calm.wav", serve("audio/wav", wav()));
    let page = serve(
        "text/html",
        "<a rel=license href='https://creativecommons.org/licenses/by/4.0/'>CC</a>",
    );
    let web = || {
        let m = project.media().unwrap();
        m.into_iter()
            .filter(|m| m.web.is_some())
            .collect::<Vec<_>>()
    };

    // Nobody to ask: nothing is fetched.
    let mut out = p.outside().reaching(Reach::Anywhere);
    let e = fails(&mut out, "web_download", json!({"address": pic}));
    assert!(e.contains("own chat"), "{e}");

    // A picture without a license: the card says so, and a yes is enough. The
    // answer may come after the call gave up waiting.
    let mut ws = p.agent(Duration::ZERO).reaching(Reach::Anywhere);
    let args = json!({"address": pic, "name": "Desk"});
    let e = fails(&mut ws, "web_download", args.clone());
    assert!(e.contains("same call again"), "{e}");
    assert!(web().is_empty(), "nothing before the yes");
    let card = answer(&asks, |_| json!({"allow": true}));
    assert_eq!(card["license"], Value::Null);
    assert_eq!(card["size"], json!([64, 48]));
    assert!(card["picture"].as_str().unwrap().len() > 100);
    let t = call(&mut ws, "web_download", args);
    assert!(t.contains("no license was found"), "{t}");
    let got = &web()[0];
    assert_eq!(got.web.as_ref().unwrap().address, pic);
    assert_eq!((got.name.as_str(), &got.license), ("Desk", &None));

    // Sound without a license isn't even offered.
    let e = fails(&mut ws, "web_download", json!({"address": sound}));
    assert!(e.contains("no license was found"), "{e}");
    assert!(asks.list().is_empty());

    // With one: a no leaves nothing behind, and isn't asked again.
    let args = json!({"address": sound, "page": page});
    let _ = fails(&mut ws, "web_download", args.clone());
    let card = answer(&asks, |_| json!({"allow": false}));
    assert_eq!(card["license"], "CC BY 4.0");
    for _ in 0..2 {
        let e = fails(&mut ws, "web_download", args.clone());
        assert!(e.contains("doesn't want"), "{e}");
        assert!(asks.list().is_empty());
    }
    let left = p.project().join(".framehand/cache/web");
    assert_eq!(std::fs::read_dir(left).unwrap().count(), 0);
    assert_eq!(web().len(), 1);

    // Another chat may offer it again; the license stays with the file.
    let mut ws = p.agent(Duration::ZERO).reaching(Reach::Anywhere);
    let _ = fails(&mut ws, "web_download", args.clone());
    answer(&asks, |_| json!({"allow": true}));
    call(&mut ws, "web_download", args);
    assert_eq!(web()[1].license.as_deref(), Some("CC BY 4.0"));
}

/// Three shots of 2, 1 and 3 seconds, no sound.
fn three_shots(sc: &framehand_media::Sidecar, to: &Path) {
    let shot = |c: &str, d: u32| {
        format!("color={c}:s=320x180:r=25:d={d},drawbox=x=100:y=60:w=60:h=60:c=gray:t=fill")
    };
    let ok = sc
        .command(&sc.ffmpeg)
        .args(["-v", "error", "-y"])
        .args(["-f", "lavfi", "-i", &shot("black", 2)])
        .args(["-f", "lavfi", "-i", &shot("white", 1)])
        .args(["-f", "lavfi", "-i", &shot("0x404040", 3)])
        .args([
            "-filter_complex",
            "[0][1][2]concat=n=3:v=1[v]",
            "-map",
            "[v]",
        ])
        .args(["-c:v", "mpeg4", "-q:v", "2"])
        .arg(to)
        .status()
        .unwrap();
    assert!(ok.success());
}

#[test]
fn a_watched_video_is_an_example_until_the_user_says_so() {
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("skipped: needs FFmpeg");
        return;
    };
    let p = Place::new();
    three_shots(&sc, &p.project().join("reel.mp4"));
    let mut project = Project::open(&p.project()).unwrap();
    let video = project.create_video("Ad", None).unwrap().id;
    let mut ws = p.outside().in_chat(&video, Duration::ZERO);
    let t = call(&mut ws, "media_import", json!({"path": "reel.mp4"}));
    let id = t.split_whitespace().find(|w| w.starts_with("med_"));
    let id = id.unwrap().to_string();

    let o = ws.call("video_watch", &json!({"media": id})).unwrap();
    assert!(o.text.contains("2 cuts"), "{}", o.text);
    assert!(
        o.text.contains("0:06.0, 320x180") && o.text.contains("no sound"),
        "{}",
        o.text
    );
    assert!(
        o.text.contains("2 0:02.0 1.0s") && o.text.contains("3 0:03.0 3.0s"),
        "{}",
        o.text
    );
    assert_eq!(&o.images[0].data[..2], [0xff, 0xd8], "a JPEG");

    // Saying it's licensed is the user's to do, not the agent's.
    let own = json!({"path": "reel.mp4", "license": "own"});
    call(&mut ws, "media_import", own);
    let add = json!({"video": video, "media": id});
    let e = fails(&mut ws, "clip_add", add.clone());
    assert!(e.contains("same call again"), "{e}");
    let asks = Asks::new(&p.config());
    let card = answer(&asks, |_| json!({"allow": true}));
    assert_eq!(card["name"], "reel.mp4");
    call(&mut ws, "clip_add", add.clone());
    // Once is enough.
    call(&mut ws, "clip_add", add);
    assert!(asks.list().is_empty());
}

#[test]
fn a_link_is_watched_while_the_user_plays_it() {
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("skipped: needs FFmpeg");
        return;
    };
    let p = Place::new();
    let mut project = Project::open(&p.project()).unwrap();
    let video = project.create_video("Ad", None).unwrap().id;
    let link = "https://x.example/watch?v=1";
    let says = json!({"at": 1, "role": "user", "text": format!("Make it like {link}")});
    project.append_chat(&video, &says).unwrap();
    let mut ws = p
        .outside()
        .in_chat(&video, Duration::from_secs(60))
        .reaching(Reach::Anywhere);
    // One that only the agent knows isn't opened.
    let other = json!({"link": "https://x.example/watch?v=2"});
    let e = fails(&mut ws, "video_watch", other);
    assert!(e.contains("only links the user sent"), "{e}");

    // What the app does while the user plays it.
    let (asks, config) = (Asks::new(&p.config()), p.config());
    let app = std::thread::spawn(move || {
        for _ in 0..500 {
            let Some(a) = asks.list().into_iter().next() else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            let dir = framehand_tools::watch::place(&config, &a.id);
            std::fs::create_dir_all(&dir).unwrap();
            let film = dir.join("film.mp4");
            three_shots(&sc, &film);
            let ok = sc
                .command(&sc.ffmpeg)
                .args(["-v", "error", "-i"])
                .arg(&film)
                .args(["-vf", "fps=5", "-start_number", "0"])
                .arg(dir.join("%05d.jpg"))
                .status()
                .unwrap();
            assert!(ok.success());
            std::fs::write(dir.join("sound.wav"), wav()).unwrap();
            let seen = json!({"allow": true, "seen": a.id, "sound": true});
            asks.answer(&a.id, &seen).unwrap();
            return dir;
        }
        panic!("nothing was asked");
    });
    let t = call(&mut ws, "video_watch", json!({"link": link}));
    assert!(t.contains("2 cuts") && t.contains("no sound"), "{t}");
    assert!(!app.join().unwrap().exists(), "what was taken is gone");
}

/// Nothing Framehand's tools do may write to the user's own files.
#[test]
fn looking_changes_nothing() {
    let p = Place::new();
    let other = p.at("other");
    Access::new(&p.config())
        .allow(&p.project(), &other)
        .unwrap();
    let state = |d: &Path| {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| (e.file_name(), std::fs::read(e.path()).unwrap_or_default()))
            .collect();
        v.sort();
        v
    };
    let before = state(&other);
    let mut ws = p.outside();
    call(&mut ws, "files_list", json!({"folder": other}));
    call(
        &mut ws,
        "files_read",
        json!({"path": other.join("README.md")}),
    );
    assert_eq!(state(&other), before);
}
