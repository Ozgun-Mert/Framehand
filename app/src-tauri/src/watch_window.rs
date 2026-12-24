//! The window a video is played in, on Windows: pictures from WebView2's own
//! preview, and the sound of that window's processes alone (never the
//! microphone or other programs).

use crate::watch::Player;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{Manager, WebviewWindow};
use webview2_com::CapturePreviewCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Controller, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
};
use windows::core::{implement, Interface, Ref, Result, HRESULT, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, E_FAIL, E_OUTOFMEMORY, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, IStream, BLOB, COINIT_MULTITHREADED, STREAM_SEEK_END,
    STREAM_SEEK_SET,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::Win32::UI::Shell::SHCreateMemStream;

/// Samples a second, kept as one channel.
const RATE: u32 = 48_000;

pub struct Window {
    window: WebviewWindow,
    sound: Option<Sound>,
}

impl Window {
    pub fn new(window: WebviewWindow) -> Self {
        Self {
            window,
            sound: None,
        }
    }

    /// The window's own browser process: it has a profile of its own, so
    /// nothing else plays there.
    fn process(&self) -> Option<u32> {
        let (tx, rx) = mpsc::channel();
        self.window
            .with_webview(move |v| {
                let mut id = 0u32;
                let got = unsafe {
                    v.controller()
                        .CoreWebView2()
                        .and_then(|w| w.BrowserProcessId(&mut id))
                };
                if got.is_ok() {
                    let _ = tx.send(id);
                }
            })
            .ok()?;
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }
}

impl Player for Window {
    fn picture(&mut self) -> Option<Vec<u8>> {
        let (tx, rx) = mpsc::channel();
        self.window
            .with_webview(move |v| {
                let _ = shoot(&v.controller(), tx);
            })
            .ok()?;
        rx.recv_timeout(Duration::from_secs(1)).ok()
    }

    fn address(&self) -> Option<String> {
        // Asking a closed window for its address may wait for nothing.
        self.window
            .app_handle()
            .get_webview_window(self.window.label())?;
        self.window.url().ok().map(|u| u.to_string())
    }

    fn listen(&mut self, to: &Path) {
        self.sound = self.process().map(|p| Sound::start(p, to));
    }

    fn sounds(&self) -> bool {
        self.sound.as_ref().is_some_and(Sound::now)
    }

    fn hush(&mut self) -> bool {
        self.sound.take().is_some_and(Sound::finish)
    }
}

/// Ask for a picture; it's sent when it's ready.
fn shoot(c: &ICoreWebView2Controller, tx: mpsc::Sender<Vec<u8>>) -> Result<()> {
    unsafe {
        let stream = SHCreateMemStream(None).ok_or(E_OUTOFMEMORY)?;
        let filled = stream.clone();
        let ready = CapturePreviewCompletedHandler::create(Box::new(move |r| {
            r?;
            let _ = tx.send(bytes(&filled)?);
            Ok(())
        }));
        c.CoreWebView2()?.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
            &stream,
            &ready,
        )
    }
}

unsafe fn bytes(s: &IStream) -> Result<Vec<u8>> {
    let mut size = 0u64;
    s.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
    s.Seek(0, STREAM_SEEK_SET, None)?;
    let mut buf = vec![0u8; size as usize];
    let mut got = 0u32;
    s.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut got))
        .ok()?;
    buf.truncate(got as usize);
    Ok(buf)
}

/// The sound of one process and its children, into a WAV file.
struct Sound {
    stop: Arc<AtomicBool>,
    since: Instant,
    /// Milliseconds after `since` when something was last heard, plus one.
    heard: Arc<AtomicU64>,
    thread: JoinHandle<bool>,
}

impl Sound {
    fn start(process: u32, to: &Path) -> Self {
        let (stop, heard) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
        );
        let since = Instant::now();
        let thread = {
            let (stop, heard, to) = (stop.clone(), Arc::clone(&heard), to.to_path_buf());
            std::thread::spawn(move || unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return false;
                }
                let ok = take(process, &to, since, &stop, &heard).is_ok();
                CoUninitialize();
                ok
            })
        };
        Self {
            stop,
            since,
            heard,
            thread,
        }
    }

    fn now(&self) -> bool {
        let at = self.heard.load(Ordering::Relaxed);
        at > 0 && self.since.elapsed().as_millis() as u64 <= at + 300
    }

    fn finish(self) -> bool {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.join().unwrap_or(false)
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Ready(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// Windows' way to hear one process (Windows 10 version 2004 and later).
unsafe fn client(process: u32) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let mut wish = PROPVARIANT::default();
    let inner = &mut *wish.Anonymous.Anonymous;
    inner.vt = VT_BLOB;
    inner.Anonymous.blob = BLOB {
        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        pBlobData: (&raw mut params).cast(),
    };
    // The blob is on this stack: Windows must not free it.
    let wish = std::mem::ManuallyDrop::new(wish);
    let (tx, rx) = mpsc::channel();
    let ready: IActivateAudioInterfaceCompletionHandler = Ready(tx).into();
    let op = ActivateAudioInterfaceAsync(
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        &IAudioClient::IID,
        Some(&*wish),
        &ready,
    )?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| windows::core::Error::from(E_FAIL))?;
    let (mut result, mut found) = (HRESULT(0), None);
    op.GetActivateResult(&mut result, &mut found)?;
    result.ok()?;
    found
        .ok_or_else(|| windows::core::Error::from(E_FAIL))?
        .cast()
}

/// Closes the event when it's over.
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn header(frames: u32) -> Vec<u8> {
    let bytes = frames.saturating_mul(2);
    let mut h = b"RIFF".to_vec();
    h.extend(bytes.saturating_add(36).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    h.extend([1u8, 0, 1, 0]);
    h.extend(RATE.to_le_bytes());
    h.extend((RATE * 2).to_le_bytes());
    h.extend([2u8, 0, 16, 0]);
    h.extend(b"data");
    h.extend(bytes.to_le_bytes());
    h
}

unsafe fn take(
    process: u32,
    to: &Path,
    since: Instant,
    stop: &AtomicBool,
    heard: &AtomicU64,
) -> Result<()> {
    let client = client(process)?;
    let format = WAVEFORMATEX {
        wFormatTag: 1,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        2_000_000,
        0,
        &format,
        None,
    )?;
    let event = Event(CreateEventW(None, false, false, PCWSTR::null())?);
    client.SetEventHandle(event.0)?;
    let capture: IAudioCaptureClient = client.GetService()?;
    let mut out = std::io::BufWriter::new(std::fs::File::create(to)?);
    out.write_all(&header(0))?;
    let mut written = 0u32;
    // Nothing arrives while nothing plays: keep the file as long as the clock.
    let catch_up = |out: &mut std::io::BufWriter<std::fs::File>, written: &mut u32, ahead: u32| {
        let due = (since.elapsed().as_secs_f64() * RATE as f64) as u32;
        let gap = due.saturating_sub(*written + ahead);
        if gap > RATE / 10 {
            out.write_all(&vec![0u8; gap as usize * 2])?;
            *written += gap;
        }
        std::io::Result::Ok(())
    };
    client.Start()?;
    while !stop.load(Ordering::SeqCst) {
        if WaitForSingleObject(event.0, 200) != WAIT_OBJECT_0 {
            continue;
        }
        while capture.GetNextPacketSize()? > 0 {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
            capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
            let mut mono = Vec::with_capacity(frames as usize * 2);
            let mut top = 0;
            if silent || data.is_null() {
                mono.resize(frames as usize * 2, 0);
            } else {
                let raw = std::slice::from_raw_parts(data, frames as usize * 4);
                for f in raw.as_chunks::<4>().0 {
                    let l = i16::from_le_bytes([f[0], f[1]]) as i32;
                    let r = i16::from_le_bytes([f[2], f[3]]) as i32;
                    let v = (l + r) / 2;
                    top = top.max(v.abs());
                    mono.extend((v as i16).to_le_bytes());
                }
            }
            capture.ReleaseBuffer(frames)?;
            catch_up(&mut out, &mut written, frames)?;
            out.write_all(&mono)?;
            written += frames;
            if top > 130 {
                heard.store(since.elapsed().as_millis() as u64 + 1, Ordering::Relaxed);
            }
        }
    }
    client.Stop()?;
    catch_up(&mut out, &mut written, 0)?;
    out.seek(SeekFrom::Start(0))?;
    out.write_all(&header(written))?;
    out.flush()?;
    Ok(())
}
