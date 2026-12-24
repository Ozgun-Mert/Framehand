//! Watching a video that the user plays (plan/M10-AGENT.md section 5.1). The
//! site's own player opens in a small window with nothing of Framehand in it:
//! no permissions, no cookies kept, no downloads. While it plays, small
//! pictures and the sound of that window alone are taken; the agent's tool
//! turns them into a breakdown and deletes them.

use framehand_tools::asks::Asks;
use framehand_tools::watch::{place, LONGEST, PICTURES};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A video that's being watched, for its card and its thread.
pub struct Watch {
    since: Instant,
    done: AtomicBool,
    dropped: AtomicBool,
    problem: Mutex<Option<String>>,
}

/// What's being watched now, by the card's id.
#[derive(Default)]
pub struct Watches(Mutex<HashMap<String, Arc<Watch>>>);

impl Watches {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Watch>>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Start one, unless it's being watched already.
    pub fn begin(&self, id: &str) -> Option<Arc<Watch>> {
        let mut m = self.map();
        if m.get(id).is_some_and(|w| w.problem().is_none()) {
            return None;
        }
        let w = Arc::new(Watch {
            since: Instant::now(),
            done: AtomicBool::new(false),
            dropped: AtomicBool::new(false),
            problem: Mutex::new(None),
        });
        m.insert(id.into(), w.clone());
        Some(w)
    }

    /// What the card says about it, if it's open.
    pub fn status(&self, id: &str) -> Option<Value> {
        let w = self.map().get(id)?.clone();
        Some(match w.problem() {
            Some(p) => json!({"problem": p}),
            None => json!({"secs": w.since.elapsed().as_secs()}),
        })
    }

    /// The user is done, or doesn't want it after all.
    pub fn end(&self, id: &str, keep: bool) {
        if let Some(w) = self.map().get(id) {
            let flag = if keep { &w.done } else { &w.dropped };
            flag.store(true, Ordering::SeqCst);
        }
    }

    /// Forget the ones whose card is gone.
    pub fn keep_only(&self, ids: &[String]) {
        self.map().retain(|id, w| {
            let there = ids.contains(id);
            if !there {
                w.dropped.store(true, Ordering::SeqCst);
            }
            there
        });
    }
}

impl Watch {
    fn problem(&self) -> Option<String> {
        self.problem
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn fail(&self, why: &str) {
        *self.problem.lock().unwrap_or_else(|p| p.into_inner()) = Some(why.into());
    }
}

/// The window a video plays in.
pub trait Player {
    /// What it shows now, as a JPEG.
    fn picture(&mut self) -> Option<Vec<u8>>;
    /// Where it is; None once the window is closed.
    fn address(&self) -> Option<String>;
    /// Start to take its sound into this WAV file.
    fn listen(&mut self, to: &Path);
    /// Whether it made a sound within the last moment.
    fn sounds(&self) -> bool;
    /// Finish the file; false when the sound couldn't be taken.
    fn hush(&mut self) -> bool;
}

/// How long the picture and sound may stand still before it's over.
const STILL: Duration = Duration::from_secs(15);

/// What makes one video different from the next on the same site.
fn which(address: &str) -> String {
    let address = address.split('#').next().unwrap_or_default();
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let v = query.split('&').find(|p| p.starts_with("v="));
    format!("{}?{}", path.trim_end_matches('/'), v.unwrap_or_default())
}

/// Take pictures and sound until the user is done, the video ends, or its
/// card is taken back. Ok(None) means nothing is wanted any more; Ok(Some)
/// says whether there is sound.
pub fn record(
    player: &mut dyn Player,
    wanted: &dyn Fn() -> bool,
    w: &Watch,
    dir: &Path,
    still: Duration,
) -> Result<Option<bool>, String> {
    let step = Duration::from_millis(1000 / PICTURES as u64);
    let opened = Instant::now();
    let mut last: Vec<u8> = vec![];
    // The clock starts with the first picture, and the sound with it.
    let mut start: Option<Instant> = None;
    let mut n = 0u32;
    let (mut moved, mut loud) = (opened, opened);
    let mut sounded = 0u32;
    let mut playing: Option<String> = None;
    let mut closed = false;
    // Pictures to leave out at the end.
    let mut extra = Duration::ZERO;
    let write = |i: u32, p: &[u8]| {
        std::fs::write(dir.join(format!("{i:05}.jpg")), p).map_err(|e| e.to_string())
    };
    loop {
        let tick = Instant::now();
        if w.dropped.load(Ordering::SeqCst) || !wanted() {
            player.hush();
            return Ok(None);
        }
        if w.done.load(Ordering::SeqCst) {
            break;
        }
        let Some(address) = player.address() else {
            closed = true;
            break;
        };
        if let Some(p) = player.picture().filter(|p| !p.is_empty()) {
            if start.is_none() {
                player.listen(&dir.join("sound.wav"));
                start = Some(Instant::now());
            }
            if p != last {
                moved = Instant::now();
                last = p;
            }
        }
        if player.sounds() {
            loud = Instant::now();
            sounded += 1;
        }
        if let Some(start) = start {
            let now = (start.elapsed().as_secs_f64() * PICTURES as f64) as u32;
            while n <= now {
                write(n, &last)?;
                n += 1;
            }
            if start.elapsed().as_secs_f64() > LONGEST {
                break;
            }
        }
        // Two seconds of sound: the video plays. From here on, another
        // address is the next video, and stillness is the end.
        if sounded >= 2 * PICTURES {
            let here = which(&address);
            match &playing {
                None => playing = Some(here),
                Some(p) if *p != here => {
                    extra = Duration::from_secs(1);
                    break;
                }
                _ => {}
            }
            let quiet = loud.elapsed().min(moved.elapsed());
            if quiet > still {
                extra = quiet.saturating_sub(Duration::from_secs(1));
                break;
            }
        }
        std::thread::sleep(step.saturating_sub(tick.elapsed()));
    }
    let sound = player.hush();
    if closed && playing.is_none() {
        return Err("The window was closed before the video played.".into());
    }
    let keep = n.saturating_sub((extra.as_secs_f64() * PICTURES as f64) as u32);
    for i in keep..n {
        let _ = std::fs::remove_file(dir.join(format!("{i:05}.jpg")));
    }
    if keep < 2 * PICTURES {
        return Err("There was nothing to watch yet. Press play first.".into());
    }
    Ok(Some(sound))
}

/// Watch with this player and answer the card when it's done.
pub fn run(player: &mut dyn Player, w: &Watch, config: &Path, id: &str) {
    let asks = Asks::new(config);
    let dir = place(config, id);
    let _ = std::fs::remove_dir_all(&dir);
    let got = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|_| record(player, &|| asks.get(id).is_some(), w, &dir, STILL));
    let kept = match got {
        Ok(Some(sound)) => asks
            .answer(id, &json!({"allow": true, "seen": id, "sound": sound}))
            .is_ok(),
        Ok(None) => false,
        Err(e) => {
            w.fail(&e);
            false
        }
    };
    if !kept {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A player that shows a new picture each time until it stands still.
    struct Pretend {
        shown: u32,
        moves: u32,
        closes_at: u32,
        next_video_at: u32,
        sound: bool,
    }

    impl Player for Pretend {
        fn picture(&mut self) -> Option<Vec<u8>> {
            self.shown += 1;
            Some(vec![1, self.shown.min(self.moves) as u8])
        }
        fn address(&self) -> Option<String> {
            let v = if self.shown >= self.next_video_at {
                "b"
            } else {
                "a"
            };
            let at = format!("https://x.y/watch?v={v}&t={}", self.shown);
            (self.shown < self.closes_at).then_some(at)
        }
        fn listen(&mut self, _: &Path) {}
        fn sounds(&self) -> bool {
            self.sound && self.shown <= self.moves
        }
        fn hush(&mut self) -> bool {
            self.sound
        }
    }

    fn pretend() -> Pretend {
        Pretend {
            shown: 0,
            moves: 15,
            closes_at: u32::MAX,
            next_video_at: u32::MAX,
            sound: true,
        }
    }

    fn try_it(mut p: Pretend, wanted: bool) -> (Result<Option<bool>, String>, usize) {
        let d = tempfile::tempdir().unwrap();
        let w = Watches::default().begin("a").unwrap();
        let r = record(&mut p, &|| wanted, &w, d.path(), Duration::from_millis(600));
        (r, std::fs::read_dir(d.path()).unwrap().count())
    }

    #[test]
    fn it_ends_by_itself() {
        // The picture and the sound stand still.
        let (r, n) = try_it(pretend(), true);
        assert_eq!(r, Ok(Some(true)));
        assert!((14..=24).contains(&n), "{n}");
        // The site goes on to its next video.
        let (r, n) = try_it(
            Pretend {
                moves: 200,
                next_video_at: 20,
                ..pretend()
            },
            true,
        );
        assert_eq!(r, Ok(Some(true)));
        assert!((12..=20).contains(&n), "{n}");
        // The user closes the window.
        let (r, _) = try_it(
            Pretend {
                moves: 200,
                closes_at: 14,
                ..pretend()
            },
            true,
        );
        assert_eq!(r, Ok(Some(true)));
    }

    #[test]
    fn nothing_is_kept_that_isnt_wanted() {
        let (r, n) = try_it(pretend(), false);
        assert_eq!((r, n), (Ok(None), 0));
        let quiet = Pretend {
            sound: false,
            closes_at: 4,
            ..pretend()
        };
        assert!(try_it(quiet, true).0.is_err());
    }

    #[test]
    fn videos_are_told_apart() {
        let y = |s: &str| which(&format!("https://www.youtube.com/watch?{s}"));
        assert_eq!(y("v=abc&pp=1"), y("app=desktop&v=abc#x"));
        assert_ne!(y("v=abc"), y("v=abd"));
        assert_ne!(
            which("https://www.instagram.com/reel/A/"),
            which("https://www.instagram.com/reel/B/")
        );
    }
}
