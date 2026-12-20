//! M0 spike (a): show a wgpu-rendered preview inside a Tauri 2 window (plan P11).
//!
//!   fh-spike-preview            stream mode (b): frames rendered offscreen, read
//!                               back and fetched by the webview over a custom
//!                               protocol, drawn into a <canvas>
//!   fh-spike-preview --native   native mode (a): wgpu draws straight into the
//!                               window; the UI is two child webviews (toolbar and
//!                               timeline) placed around the preview area
//!
//! Both modes show live fps and frame timings in the UI. Compare them on your PC.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gpu;

use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{LogicalPosition, LogicalSize, Manager, WebviewUrl};

const TOP: f64 = 48.0;
const BOTTOM: f64 = 160.0;

#[derive(Default, Serialize, Clone)]
struct Stats {
    mode: String,
    adapter: String,
    width: u32,
    height: u32,
    render_fps: f64,
    gpu_ms: f64,
    readback_ms: f64,
    frames: u64,
    error: Option<String>,
}

struct Frame {
    id: u64,
    rendered_at_ms: f64,
    w: u32,
    h: u32,
    rgba: Arc<Vec<u8>>,
}

#[derive(Clone)]
struct Shared {
    stats: Arc<Mutex<Stats>>,
    frame: Arc<Mutex<Option<Frame>>>,
    /// Size the renderer should use, in physical pixels.
    want_w: Arc<AtomicU32>,
    want_h: Arc<AtomicU32>,
    quit: Arc<AtomicBool>,
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.0
}

fn main() {
    let native = std::env::args().any(|a| a == "--native");
    let shared = Shared {
        stats: Arc::new(Mutex::new(Stats {
            mode: if native { "native" } else { "stream" }.into(),
            ..Default::default()
        })),
        frame: Arc::new(Mutex::new(None)),
        want_w: Arc::new(AtomicU32::new(1280)),
        want_h: Arc::new(AtomicU32::new(720)),
        quit: Arc::new(AtomicBool::new(false)),
    };
    let proto = shared.clone();
    let setup_shared = shared.clone();

    tauri::Builder::default()
        .register_uri_scheme_protocol("fhframe", move |_ctx, req| serve(&proto, req))
        .setup(move |app| {
            if native {
                setup_native(app, setup_shared)?;
            } else {
                setup_stream(app, setup_shared)?;
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("tauri app")
        .run(move |_app, ev| {
            if let tauri::RunEvent::ExitRequested { .. } = ev {
                shared.quit.store(true, Ordering::Relaxed);
            }
        });
}

/// `fhframe://localhost/frame?w=&h=` returns the newest raw RGBA frame;
/// `fhframe://localhost/stats` returns renderer stats as JSON.
fn serve(shared: &Shared, req: tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let uri = req.uri();
    let base = tauri::http::Response::builder()
        .header("Access-Control-Allow-Origin", "*")
        .header(
            "Access-Control-Expose-Headers",
            "x-frame-id, x-rendered-at, x-width, x-height",
        );
    if uri.path().starts_with("/stats") {
        let s = shared.stats.lock().unwrap().clone();
        return base
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&s).unwrap_or_default())
            .unwrap();
    }
    if let Some(q) = uri.query() {
        for kv in q.split('&') {
            match kv.split_once('=') {
                Some(("w", v)) => {
                    if let Ok(v) = v.parse::<u32>() {
                        shared.want_w.store(v.clamp(64, 3840), Ordering::Relaxed)
                    }
                }
                Some(("h", v)) => {
                    if let Ok(v) = v.parse::<u32>() {
                        shared.want_h.store(v.clamp(64, 2160), Ordering::Relaxed)
                    }
                }
                _ => {}
            }
        }
    }
    let guard = shared.frame.lock().unwrap();
    match guard.as_ref() {
        Some(f) => base
            .header("Content-Type", "application/octet-stream")
            .header("x-frame-id", f.id.to_string())
            .header("x-rendered-at", format!("{:.3}", f.rendered_at_ms))
            .header("x-width", f.w.to_string())
            .header("x-height", f.h.to_string())
            .body(f.rgba.as_ref().clone())
            .unwrap(),
        None => base.status(204).body(Vec::new()).unwrap(),
    }
}

fn set_error(shared: &Shared, e: impl std::fmt::Display) {
    shared.stats.lock().unwrap().error = Some(e.to_string());
}

// ---------- stream mode (b) ----------

fn setup_stream(app: &mut tauri::App, shared: Shared) -> Result<(), Box<dyn std::error::Error>> {
    tauri::WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Framehand preview spike: stream mode")
        .inner_size(1280.0, 900.0)
        .initialization_script("window.FH_MODE = 'stream';")
        .build()?;
    std::thread::spawn(move || {
        if let Err(e) = stream_loop(&shared) {
            set_error(&shared, format!("{e:#}"));
        }
    });
    Ok(())
}

fn stream_loop(shared: &Shared) -> anyhow::Result<()> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let (adapter, device, queue) = gpu::adapter_for(&instance, None)?;
    shared.stats.lock().unwrap().adapter = gpu::describe(&adapter);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let painter = gpu::Painter::new(&device, format);
    let start = Instant::now();
    let mut frame_id = 0u64;
    let mut window_start = Instant::now();
    let mut window_frames = 0u32;
    let target = Duration::from_micros(16_667);
    let mut size = (0, 0);
    let mut tex: Option<(wgpu::Texture, wgpu::Buffer, u32)> = None;
    while !shared.quit.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        let (w, h) = (
            shared.want_w.load(Ordering::Relaxed),
            shared.want_h.load(Ordering::Relaxed),
        );
        if size != (w, h) || tex.is_none() {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("offscreen"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let padded = (w * 4).div_ceil(256) * 256;
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: (padded * h) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            tex = Some((t, b, padded));
            size = (w, h);
        }
        let (t, buf, padded) = tex.as_ref().unwrap();
        let view = t.create_view(&Default::default());
        painter.draw(
            &device,
            &queue,
            &view,
            w,
            h,
            start.elapsed().as_secs_f32(),
            frame_id,
            |enc| {
                enc.copy_texture_to_buffer(
                    t.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: buf,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(*padded),
                            rows_per_image: Some(h),
                        },
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                )
            },
        );
        let gpu_done = Instant::now();
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| anyhow::anyhow!("poll: {e:?}"))?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = slice
                .get_mapped_range()
                .map_err(|e| anyhow::anyhow!("map: {e:?}"))?;
            for row in 0..h {
                let s = (row * padded) as usize;
                rgba.extend_from_slice(&data[s..s + (w * 4) as usize]);
            }
        }
        buf.unmap();
        let done = Instant::now();
        frame_id += 1;
        *shared.frame.lock().unwrap() = Some(Frame {
            id: frame_id,
            rendered_at_ms: now_ms(),
            w,
            h,
            rgba: Arc::new(rgba),
        });
        window_frames += 1;
        if window_start.elapsed() >= Duration::from_secs(1) {
            let mut s = shared.stats.lock().unwrap();
            s.render_fps = window_frames as f64 / window_start.elapsed().as_secs_f64();
            s.gpu_ms = (gpu_done - t0).as_secs_f64() * 1000.0;
            s.readback_ms = (done - gpu_done).as_secs_f64() * 1000.0;
            s.width = w;
            s.height = h;
            s.frames = frame_id;
            window_start = Instant::now();
            window_frames = 0;
        }
        if let Some(rest) = target.checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    Ok(())
}

// ---------- native mode (a) ----------

fn setup_native(app: &mut tauri::App, shared: Shared) -> Result<(), Box<dyn std::error::Error>> {
    let window = tauri::window::WindowBuilder::new(app, "main")
        .title("Framehand preview spike: native mode")
        .inner_size(1280.0, 900.0)
        .build()?;
    let size = window
        .inner_size()?
        .to_logical::<f64>(window.scale_factor()?);
    window.add_child(
        tauri::webview::WebviewBuilder::new("ui-top", WebviewUrl::App("index.html".into()))
            .initialization_script("window.FH_MODE = 'native-top';"),
        LogicalPosition::new(0.0, 0.0),
        LogicalSize::new(size.width, TOP),
    )?;
    window.add_child(
        tauri::webview::WebviewBuilder::new("ui-bottom", WebviewUrl::App("index.html".into()))
            .initialization_script("window.FH_MODE = 'native-bottom';"),
        LogicalPosition::new(0.0, size.height - BOTTOM),
        LogicalSize::new(size.width, BOTTOM),
    )?;

    let phys = window.inner_size()?;
    shared.want_w.store(phys.width.max(1), Ordering::Relaxed);
    shared.want_h.store(phys.height.max(1), Ordering::Relaxed);

    let handle = app.handle().clone();
    let resize_shared = shared.clone();
    window.on_window_event(move |ev| {
        if let tauri::WindowEvent::Resized(p) = ev {
            resize_shared
                .want_w
                .store(p.width.max(1), Ordering::Relaxed);
            resize_shared
                .want_h
                .store(p.height.max(1), Ordering::Relaxed);
            if let Some(w) = handle.get_window("main") {
                let scale = w.scale_factor().unwrap_or(1.0);
                let l = p.to_logical::<f64>(scale);
                if let Some(top) = handle.get_webview("ui-top") {
                    let _ = top.set_size(LogicalSize::new(l.width, TOP));
                }
                if let Some(bottom) = handle.get_webview("ui-bottom") {
                    let _ = bottom.set_position(LogicalPosition::new(0.0, l.height - BOTTOM));
                    let _ = bottom.set_size(LogicalSize::new(l.width, BOTTOM));
                }
            }
        }
    });

    let win = window.clone();
    std::thread::spawn(move || {
        if let Err(e) = native_loop(win, &shared) {
            set_error(&shared, format!("{e:#}"));
        }
    });
    Ok(())
}

fn native_loop(window: tauri::Window, shared: &Shared) -> anyhow::Result<()> {
    // Passing the window's display handle to the instance fails on Linux/GTK
    // ("display handle ... does not match"); without it, wgpu takes the
    // handle from the surface target.
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let surface = instance.create_surface(window.clone())?;
    let (adapter, device, queue) = gpu::adapter_for(&instance, Some(&surface))?;
    shared.stats.lock().unwrap().adapter = gpu::describe(&adapter);
    let caps = surface.get_capabilities(&adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb())
        .unwrap_or(caps.formats[0]);
    let painter = gpu::Painter::new(&device, format);
    let mut config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: shared.want_w.load(Ordering::Relaxed),
        height: shared.want_h.load(Ordering::Relaxed),
        present_mode: wgpu::PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: caps.alpha_modes[0],
        view_formats: vec![],
        color_space: Default::default(),
    };
    surface.configure(&device, &config);
    let start = Instant::now();
    let mut frames = 0u64;
    let mut window_start = Instant::now();
    let mut window_frames = 0u32;
    let mut worst_ms = 0.0f64;
    while !shared.quit.load(Ordering::Relaxed) {
        let (w, h) = (
            shared.want_w.load(Ordering::Relaxed),
            shared.want_h.load(Ordering::Relaxed),
        );
        if (w, h) != (config.width, config.height) {
            config.width = w;
            config.height = h;
            surface.configure(&device, &config);
        }
        let t0 = Instant::now();
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&device, &config);
                continue;
            }
            other => {
                std::thread::sleep(Duration::from_millis(16));
                set_error(shared, format!("surface: {other:?}"));
                continue;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        painter.draw(
            &device,
            &queue,
            &view,
            w,
            h,
            start.elapsed().as_secs_f32(),
            frames,
            |_| {},
        );
        queue.present(frame);
        frames += 1;
        window_frames += 1;
        worst_ms = worst_ms.max(t0.elapsed().as_secs_f64() * 1000.0);
        if window_start.elapsed() >= Duration::from_secs(1) {
            let mut s = shared.stats.lock().unwrap();
            s.render_fps = window_frames as f64 / window_start.elapsed().as_secs_f64();
            s.gpu_ms = worst_ms;
            s.width = w;
            s.height = h;
            s.frames = frames;
            window_start = Instant::now();
            window_frames = 0;
            worst_ms = 0.0;
        }
    }
    Ok(())
}
