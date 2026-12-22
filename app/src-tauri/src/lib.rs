//! The Framehand desktop app (plan M4). `main.rs` only calls [`run`].

pub mod backend;

use backend::{Backend, CheckpointInfo, ProjectEntry, Res, Settings, VideoState};
use framehand_agents::detect::CliInfo;
use framehand_agents::Cli;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager, State};

type B<'a> = State<'a, Arc<Backend>>;

fn cli(name: &str) -> Res<Cli> {
    match name {
        "claude" => Ok(Cli::Claude),
        "codex" => Ok(Cli::Codex),
        o => Err(format!("unknown CLI {o}")),
    }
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
async fn voice_to_text(b: B<'_>, project: PathBuf, audio: String, ext: String) -> Res<String> {
    let b = b.inner().clone();
    tauri::async_runtime::spawn_blocking(move || b.voice_to_text(&project, &audio, &ext))
        .await
        .map_err(|e| e.to_string())?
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

#[tauri::command]
async fn models(b: B<'_>, cli_name: String) -> Res<Vec<String>> {
    b.models(cli(&cli_name)?)
}

#[tauri::command]
async fn projects(b: B<'_>) -> Res<Vec<ProjectEntry>> {
    b.projects()
}

#[tauri::command]
async fn create_project(b: B<'_>, name: String, aspect: String, fps: u32) -> Res<PathBuf> {
    b.create_project(&name, &aspect, fps)
}

#[tauri::command]
async fn overview(b: B<'_>, project: PathBuf) -> Res<Value> {
    b.overview(&project)
}

#[tauri::command]
async fn create_video(
    b: B<'_>,
    project: PathBuf,
    name: String,
    aspect: Option<String>,
) -> Res<String> {
    b.create_video(&project, &name, aspect.as_deref())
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
async fn checkpoints(b: B<'_>, project: PathBuf, video: String) -> Res<Vec<CheckpointInfo>> {
    b.checkpoints(&project, &video)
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
#[allow(clippy::too_many_arguments)]
async fn chat_send(
    app: tauri::AppHandle,
    b: B<'_>,
    project: PathBuf,
    video: String,
    cli_name: String,
    model: Option<String>,
    message: String,
    deep_check: bool,
) -> Res<()> {
    let c = cli(&cli_name)?;
    let b = b.inner().clone();
    std::thread::spawn(move || {
        let mut emit = |e: &framehand_agents::AgentEvent| {
            let _ = app.emit("agent-event", json!({"video": video, "event": e}));
        };
        let result = b.send(&project, &video, c, model, &message, deep_check, &mut emit);
        let _ = app.emit("agent-done", json!({"video": video, "error": result.err()}));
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
    b.media(&project)
}

#[tauri::command]
async fn media_frame(
    b: B<'_>,
    project: PathBuf,
    media: String,
    secs: f64,
    width: u32,
) -> Res<String> {
    b.media_frame(&project, &media, secs, width)
}

#[tauri::command]
async fn media_peaks(b: B<'_>, project: PathBuf, media: String, buckets: usize) -> Res<Vec<f32>> {
    b.media_peaks(&project, &media, buckets)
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

/// `framehand-app mcp --project <dir> [--session <name>]`: the app doubles as
/// Framehand's MCP server, so the agent CLIs it starts need nothing else
/// installed.
fn run_mcp(args: &[String]) -> Result<(), String> {
    let mut project = PathBuf::from(".");
    let mut session = "mcp".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--project" => {
                project = args.get(i + 1).ok_or("--project needs a folder")?.into();
                i += 1;
            }
            "--session" => {
                session = args.get(i + 1).ok_or("--session needs a name")?.clone();
                i += 1;
            }
            o => return Err(format!("unknown argument {o}")),
        }
        i += 1;
    }
    let server =
        framehand_mcp::FramehandServer::open(&project, &session).map_err(|e| e.to_string())?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(server.serve_stdio())
        .map_err(|e| e.to_string())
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
            projects,
            create_project,
            overview,
            create_video,
            video_state,
            preview,
            chat_history,
            checkpoints,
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
