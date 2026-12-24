//! The Framehand desktop app (plan M4). `main.rs` only calls [`run`].

pub mod backend;
pub mod sidebar;
pub mod watch;
#[cfg(windows)]
mod watch_window;

use backend::{Backend, CliModels, FolderPick, Message, Res, Settings, VideoState};
use framehand_agents::detect::CliInfo;
use framehand_agents::session::Attachment;
use framehand_tools::switches::Switches;
use serde_json::{json, Value};
use sidebar::{Choice, SidebarProject, VideoRef};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager, State};

type B<'a> = State<'a, Arc<Backend>>;

/// Run something slow (FFmpeg, a CLI, a big folder) off the async threads, so
/// the other screens stay quick.
async fn slow<T: Send + 'static>(
    b: B<'_>,
    f: impl FnOnce(&Backend) -> Res<T> + Send + 'static,
) -> Res<T> {
    let b = b.inner().clone();
    tauri::async_runtime::spawn_blocking(move || f(&b))
        .await
        .map_err(|e| e.to_string())?
}

/// Whether Framehand closed properly last time, and where its crash logs go.
pub struct AppStatus {
    crashed: bool,
    logs: PathBuf,
}

#[tauri::command]
async fn app_status(s: State<'_, AppStatus>) -> Res<Value> {
    Ok(json!({"crashed_last_time": s.crashed, "logs": s.logs}))
}

/// Keep a note of panics so a crash can be looked into (M6 crash safety).
fn install_crash_log(dir: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::create_dir_all(&dir);
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let text = format!(
            "Framehand {} crashed at {at} (seconds since 1970)\n{info}\n\n{}\n",
            env!("CARGO_PKG_VERSION"),
            std::backtrace::Backtrace::force_capture()
        );
        let _ = std::fs::write(dir.join(format!("crash-{at}.txt")), text);
        previous(info);
    }));
}

#[tauri::command]
async fn settings(b: B<'_>) -> Res<Settings> {
    Ok(b.settings())
}

#[tauri::command]
async fn set_projects_dir(b: B<'_>, dir: PathBuf) -> Res<Settings> {
    b.set_projects_dir(dir)
}

#[tauri::command]
async fn set_hardware(b: B<'_>, hardware: String) -> Res<Settings> {
    b.set_hardware(&hardware)
}

/// A spoken chat message to text (M8).
#[tauri::command]
async fn voice_to_text(b: B<'_>, audio: String, ext: String) -> Res<String> {
    slow(b, move |b| b.voice_to_text(&audio, &ext)).await
}

#[tauri::command]
async fn set_higgsfield_mode(b: B<'_>, mode: String) -> Res<Settings> {
    b.set_higgsfield_mode(&mode)
}

/// The user's answer to a Higgsfield call shown with `approval-ask`.
#[tauri::command]
async fn answer_approval(b: B<'_>, id: u64, allow: bool) -> Res<()> {
    b.approvals.answer(id, allow)
}

#[tauri::command]
async fn set_playback_proxies(b: B<'_>, on: bool) -> Res<Settings> {
    b.set_playback_proxies(on)
}

#[tauri::command]
async fn hardware_found(b: B<'_>) -> Res<Vec<String>> {
    b.hardware_found()
}

#[tauri::command]
async fn clis(b: B<'_>) -> Res<Vec<CliInfo>> {
    Ok(b.clis())
}

/// The model menu as last known. A fresh list follows as `models-changed`.
#[tauri::command]
async fn models(app: tauri::AppHandle, b: B<'_>) -> Res<Vec<CliModels>> {
    let now = b.models();
    let b = b.inner().clone();
    std::thread::spawn(move || {
        let _ = app.emit("models-changed", b.refresh_models());
    });
    Ok(now)
}

#[tauri::command]
async fn choice(b: B<'_>, project: PathBuf, video: String) -> Res<Option<Choice>> {
    Ok(b.choice(&project, &video))
}

#[tauri::command]
async fn set_choice(
    b: B<'_>,
    project: Option<PathBuf>,
    video: Option<String>,
    choice: Choice,
) -> Res<()> {
    b.set_choice(project.as_deref(), video.as_deref(), choice);
    Ok(())
}

// ---- the sidebar ----

#[tauri::command]
async fn sidebar(b: B<'_>) -> Res<Vec<SidebarProject>> {
    slow(b, |b| b.sidebar()).await
}

#[tauri::command]
async fn running(b: B<'_>) -> Res<Vec<VideoRef>> {
    Ok(b.running())
}

#[tauri::command]
async fn pick_folder(b: B<'_>, folder: PathBuf) -> Res<FolderPick> {
    b.pick_folder(&folder)
}

#[tauri::command]
async fn add_folder(b: B<'_>, folder: PathBuf) -> Res<PathBuf> {
    b.add_folder(&folder, "landscape", 30)
}

#[tauri::command]
async fn new_video(
    b: B<'_>,
    folder: PathBuf,
    message: String,
    aspect: String,
    fps: u32,
) -> Res<VideoRef> {
    b.new_video(&folder, &message, &aspect, fps)
}

#[tauri::command]
async fn rename_video(b: B<'_>, project: PathBuf, video: String, name: String) -> Res<()> {
    b.rename_video(&project, &video, &name)
}

#[tauri::command]
async fn delete_video(b: B<'_>, project: PathBuf, video: String) -> Res<()> {
    slow(b, move |b| b.delete_video(&project, &video)).await
}

#[tauri::command]
async fn rename_project(b: B<'_>, project: PathBuf, name: String) -> Res<()> {
    b.rename_project(&project, &name)
}

#[tauri::command]
async fn remove_project(b: B<'_>, project: PathBuf) -> Res<()> {
    b.remove_project(&project);
    Ok(())
}

#[tauri::command]
async fn pin_project(b: B<'_>, project: PathBuf, on: bool) -> Res<()> {
    b.pin_project(&project, on);
    Ok(())
}

#[tauri::command]
async fn pin_video(b: B<'_>, project: PathBuf, video: String, on: bool) -> Res<()> {
    b.pin_video(VideoRef { project, video }, on);
    Ok(())
}

#[tauri::command]
async fn open_project(b: B<'_>, project: PathBuf, open: bool) -> Res<()> {
    b.open_project(&project, open);
    Ok(())
}

#[tauri::command]
async fn seen(b: B<'_>, project: PathBuf, video: String) -> Res<()> {
    b.seen(VideoRef { project, video });
    Ok(())
}

#[tauri::command]
async fn folder_of(b: B<'_>, project: PathBuf, video: Option<String>) -> Res<PathBuf> {
    b.folder_of(&project, video.as_deref())
}

#[tauri::command]
async fn attach(b: B<'_>, project: PathBuf, files: Vec<PathBuf>) -> Res<Vec<Attachment>> {
    slow(b, move |b| b.attach(&project, &files)).await
}

#[tauri::command]
async fn keep_pasted(b: B<'_>, name: String, data: String) -> Res<PathBuf> {
    b.keep_pasted(&name, &data)
}

#[tauri::command]
async fn license_asks(b: B<'_>, project: PathBuf) -> Res<Value> {
    serde_json::to_value(b.license_asks(&project)?).map_err(|e| e.to_string())
}

#[tauri::command]
async fn license_answer(
    b: B<'_>,
    project: PathBuf,
    media: String,
    license: Option<String>,
) -> Res<()> {
    b.license_answer(&project, &media, license.as_deref())
}

/// Cards waiting for the user (M10): folders, questions and the like.
#[tauri::command]
async fn asks(b: B<'_>) -> Res<Vec<framehand_tools::asks::Ask>> {
    Ok(b.asks())
}

#[tauri::command]
async fn answer_ask(b: B<'_>, id: String, answer: Value) -> Res<()> {
    b.answer_ask(&id, &answer)
}

/// Open the site's own player for a link the user sent, and watch it.
#[tauri::command]
async fn watch_open(app: tauri::AppHandle, b: B<'_>, id: String) -> Res<()> {
    let link = b.watch_link(&id)?;
    open_player(app, b.inner().clone(), id, &link)
}

/// The user is done playing it.
#[tauri::command]
async fn watch_done(b: B<'_>, id: String) -> Res<()> {
    b.watches.end(&id, true);
    Ok(())
}

#[cfg(windows)]
fn open_player(app: tauri::AppHandle, b: Arc<Backend>, id: String, link: &str) -> Res<()> {
    use tauri::webview::NewWindowResponse;
    let url: tauri::Url = link
        .parse()
        .map_err(|_| "that link can't be opened".to_string())?;
    let Some(w) = b.watches.begin(&id) else {
        // Open already: bring it to the front.
        if let Some(w) = app.get_webview_window(&id) {
            let _ = w.set_focus();
        }
        return Ok(());
    };
    // A profile of its own, so its sound can be told apart, and nothing stays.
    let profile = b.config_dir().join("watch").join(format!("{id}-window"));
    let made = tauri::WebviewWindowBuilder::new(&app, &id, tauri::WebviewUrl::External(url))
        .title("Press play. The agent watches along.")
        .inner_size(1000.0, 680.0)
        .incognito(true)
        .data_directory(profile.clone())
        .on_navigation(|u| matches!(u.scheme(), "https" | "about" | "blob" | "data"))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .build();
    let window = match made {
        Ok(w) => w,
        Err(e) => {
            w.fail("The player's window didn't open.");
            return Err(e.to_string());
        }
    };
    std::thread::spawn(move || {
        let mut player = watch_window::Window::new(window.clone());
        watch::run(&mut player, &w, b.config_dir(), &id);
        let _ = window.destroy();
        // Its programs let go of the files a moment later.
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if std::fs::remove_dir_all(&profile).is_ok() || !profile.exists() {
                break;
            }
        }
    });
    Ok(())
}

#[cfg(not(windows))]
fn open_player(_: tauri::AppHandle, _: Arc<Backend>, _: String, _: &str) -> Res<()> {
    Err("Links can only be watched on Windows for now. Add the video as a file instead.".into())
}

#[tauri::command]
async fn allowed_folders(b: B<'_>, project: PathBuf) -> Res<Vec<PathBuf>> {
    Ok(b.allowed_folders(&project))
}

#[tauri::command]
async fn allow_folder(b: B<'_>, project: PathBuf, folder: PathBuf) -> Res<()> {
    b.allow_folder(&project, &folder)
}

#[tauri::command]
async fn disallow_folder(b: B<'_>, project: PathBuf, folder: PathBuf) -> Res<()> {
    b.disallow_folder(&project, &folder)
}

#[tauri::command]
async fn switches(b: B<'_>, project: PathBuf, video: String) -> Res<Switches> {
    Ok(b.switches(&project, &video))
}

#[tauri::command]
async fn set_switches(b: B<'_>, project: PathBuf, video: String, switches: Switches) -> Res<()> {
    b.set_switches(&project, &video, switches)
}

#[tauri::command]
async fn plans(
    b: B<'_>,
    project: PathBuf,
    video: String,
) -> Res<Vec<framehand_tools::plan::VideoPlan>> {
    b.plans(&project, &video)
}

#[tauri::command]
async fn accept_plan(b: B<'_>, project: PathBuf, video: String, version: u32) -> Res<Switches> {
    b.accept_plan(&project, &video, version)
}

#[tauri::command]
async fn restore_before(
    b: B<'_>,
    project: PathBuf,
    video: String,
    checkpoint: String,
    message: String,
) -> Res<()> {
    b.restore_before(&project, &video, &checkpoint, &message)
}

#[tauri::command]
async fn overview(b: B<'_>, project: PathBuf) -> Res<Value> {
    b.overview(&project)
}

#[tauri::command]
async fn video_state(b: B<'_>, project: PathBuf, video: String) -> Res<VideoState> {
    b.video_state(&project, &video)
}

#[tauri::command]
async fn preview(b: B<'_>, project: PathBuf, video: String, frame: i64, width: u32) -> Res<String> {
    b.preview(&project, &video, frame, width)
}

#[tauri::command]
async fn chat_history(b: B<'_>, project: PathBuf, video: String) -> Res<Vec<Value>> {
    b.chat_history(&project, &video)
}

#[tauri::command]
async fn history(
    b: B<'_>,
    project: PathBuf,
    video: String,
    action: String,
    id: Option<String>,
) -> Res<String> {
    b.history(&project, &video, &action, id.as_deref())
}

#[tauri::command]
async fn set_auto_approve(b: B<'_>, project: PathBuf, on: bool) -> Res<()> {
    b.set_auto_approve(&project, on)
}

#[tauri::command]
async fn proposals(b: B<'_>, project: PathBuf) -> Res<Value> {
    b.proposals(&project)
}

#[tauri::command]
async fn decide_proposal(b: B<'_>, project: PathBuf, id: String, accept: bool) -> Res<String> {
    b.decide_proposal(&project, &id, accept)
}

/// Start an agent turn. Returns at once; the turn's events arrive as
/// `agent-event` and its end as `agent-done`.
#[tauri::command]
async fn chat_send(
    app: tauri::AppHandle,
    b: B<'_>,
    project: PathBuf,
    video: String,
    message: Message,
) -> Res<()> {
    let b = b.inner().clone();
    std::thread::spawn(move || {
        let mut emit = |e: &framehand_agents::AgentEvent| {
            let _ = app.emit(
                "agent-event",
                json!({"project": project, "video": video, "event": e}),
            );
        };
        let result = b.send(&project, &video, &message, &mut emit);
        let _ = app.emit(
            "agent-done",
            json!({"project": project, "video": video, "error": result.err()}),
        );
    });
    Ok(())
}

#[tauri::command]
async fn chat_stop(b: B<'_>, project: PathBuf, video: String) -> Res<()> {
    b.stop(&project, &video);
    Ok(())
}

#[tauri::command]
async fn timeline(b: B<'_>, project: PathBuf, video: String) -> Res<Value> {
    b.timeline(&project, &video)
}

#[tauri::command]
async fn edit(
    b: B<'_>,
    project: PathBuf,
    video: String,
    commands: Value,
    expect: Option<Value>,
    label: Option<String>,
) -> Res<String> {
    b.edit(&project, &video, commands, expect, label)
}

/// Any agent tool, run as the user (RULES 9: one command API).
#[tauri::command]
async fn tool_call(b: B<'_>, project: PathBuf, name: String, args: Value) -> Res<String> {
    Ok(b.tool(&project, &name, args)?.text)
}

#[tauri::command]
async fn media(b: B<'_>, project: PathBuf) -> Res<Value> {
    slow(b, move |b| b.media(&project)).await
}

#[tauri::command]
async fn media_details(b: B<'_>, project: PathBuf, media: String) -> Res<Value> {
    slow(b, move |b| b.media_details(&project, &media)).await
}

#[tauri::command]
async fn media_frame(
    b: B<'_>,
    project: PathBuf,
    media: String,
    secs: f64,
    width: u32,
) -> Res<String> {
    slow(b, move |b| b.media_frame(&project, &media, secs, width)).await
}

#[tauri::command]
async fn media_peaks(b: B<'_>, project: PathBuf, media: String, buckets: usize) -> Res<Vec<f32>> {
    slow(b, move |b| b.media_peaks(&project, &media, buckets)).await
}

#[tauri::command]
async fn frame_raw(
    b: B<'_>,
    project: PathBuf,
    video: String,
    frame: i64,
    width: u32,
) -> Res<tauri::ipc::Response> {
    Ok(tauri::ipc::Response::new(
        b.frame_raw(&project, &video, frame, width)?,
    ))
}

#[tauri::command]
async fn preview_mix(b: B<'_>, project: PathBuf, video: String) -> Res<tauri::ipc::Response> {
    Ok(tauri::ipc::Response::new(b.preview_mix(&project, &video)?))
}

#[tauri::command]
async fn scopes(b: B<'_>, project: PathBuf, video: String, frame: i64) -> Res<Value> {
    b.scopes(&project, &video, frame)
}

#[tauri::command]
async fn presets(b: B<'_>) -> Res<Value> {
    Ok(b.presets())
}

#[tauri::command]
async fn luts(b: B<'_>, project: PathBuf) -> Res<Vec<String>> {
    b.luts(&project)
}

#[tauri::command]
async fn jobs(b: B<'_>, project: PathBuf) -> Res<Value> {
    b.jobs(&project)
}

#[tauri::command]
async fn cancel_job(b: B<'_>, project: PathBuf, id: String) -> Res<()> {
    b.cancel_job(&project, &id)
}

/// `framehand-app mcp --project <dir> [--session <name>] [--video <id>
/// --config <dir> --wait <seconds>]`: the app doubles as Framehand's MCP
/// server, so the agent CLIs it starts need nothing else installed. With a
/// video, its chat in the open app shows what the user has to decide.
fn run_mcp(args: &[String]) -> Result<(), String> {
    let mut project = PathBuf::from(".");
    let mut session = "mcp".to_string();
    let (mut video, mut config) = (None, None);
    // Codex gives a tool call 60 seconds.
    let mut wait = 45;
    for pair in args.chunks(2) {
        let [key, value] = pair else {
            return Err(format!("{} needs a value", pair[0]));
        };
        match key.as_str() {
            "--project" => project = value.into(),
            "--session" => session = value.clone(),
            "--video" => video = Some(value.clone()),
            "--config" => config = Some(PathBuf::from(value)),
            "--wait" => wait = value.parse().map_err(|_| "--wait needs seconds")?,
            o => return Err(format!("unknown argument {o}")),
        }
    }
    let server = match (video, config) {
        (Some(video), Some(config)) => framehand_mcp::FramehandServer::open_chat(
            &project,
            &session,
            framehand_mcp::Chat {
                config,
                video,
                wait: std::time::Duration::from_secs(wait),
            },
        ),
        _ => framehand_mcp::FramehandServer::open(&project, &session),
    }
    .map_err(|e| e.to_string())?;
    let done = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(server.serve_stdio())
        .map_err(|e| e.to_string());
    framehand_tools::browser::close_all();
    done
}

/// Start the app, or the MCP server when the first argument is `mcp`.
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("mcp") {
        if let Err(e) = run_mcp(&args[2..]) {
            eprintln!("framehand mcp: {e}");
            std::process::exit(1);
        }
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let config = app.path().app_config_dir()?;
            std::fs::create_dir_all(&config)?;
            let logs = config.join("logs");
            install_crash_log(logs.clone());
            // A marker that only a clean exit removes.
            let marker = config.join("running");
            let crashed = marker.exists();
            std::fs::write(&marker, b"")?;
            app.manage(AppStatus { crashed, logs });
            let exe = std::env::current_exe()?;
            let backend = Arc::new(Backend::new(&config, exe));
            let handle = app.handle().clone();
            backend.approvals.set_notify(move |v| {
                let _ = handle.emit("approval-ask", v);
            });
            app.manage(backend);
            Ok(())
        })
        // A player that's still open doesn't keep the app running.
        .on_window_event(|w, e| {
            if w.label() == "main" && matches!(e, tauri::WindowEvent::Destroyed) {
                for other in w.app_handle().webview_windows().into_values() {
                    let _ = other.destroy();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_status,
            settings,
            set_hardware,
            set_playback_proxies,
            set_higgsfield_mode,
            answer_approval,
            voice_to_text,
            hardware_found,
            set_projects_dir,
            clis,
            models,
            choice,
            set_choice,
            sidebar,
            running,
            pick_folder,
            add_folder,
            new_video,
            rename_video,
            delete_video,
            rename_project,
            remove_project,
            pin_project,
            pin_video,
            open_project,
            seen,
            folder_of,
            attach,
            keep_pasted,
            license_asks,
            license_answer,
            asks,
            answer_ask,
            watch_open,
            watch_done,
            allowed_folders,
            allow_folder,
            disallow_folder,
            switches,
            set_switches,
            plans,
            accept_plan,
            restore_before,
            overview,
            video_state,
            preview,
            chat_history,
            history,
            set_auto_approve,
            proposals,
            decide_proposal,
            chat_send,
            chat_stop,
            timeline,
            edit,
            tool_call,
            media,
            media_details,
            media_frame,
            media_peaks,
            frame_raw,
            preview_mix,
            scopes,
            presets,
            luts,
            jobs,
            cancel_job,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting Framehand")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Ok(dir) = app.path().app_config_dir() {
                    let _ = std::fs::remove_file(dir.join("running"));
                }
            }
        });
}
