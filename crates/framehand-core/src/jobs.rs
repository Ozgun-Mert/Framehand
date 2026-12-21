//! Background job queue (plan P15): renders, proxies, transcription, TTS run
//! off the UI thread and report progress; agents poll `jobs.status`.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running { progress: f32, note: String },
    Done { result: serde_json::Value },
    Failed { error: String },
    Cancelled,
}

impl JobStatus {
    pub fn is_finished(&self) -> bool {
        matches!(
            self,
            JobStatus::Done { .. } | JobStatus::Failed { .. } | JobStatus::Cancelled
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobInfo {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub status: JobStatus,
}

/// Handed to a running job to report progress and check for cancellation.
#[derive(Clone)]
pub struct Progress {
    id: String,
    inner: Arc<Inner>,
}

impl Progress {
    /// `fraction` in 0..=1.
    pub fn set(&self, fraction: f32, note: impl Into<String>) {
        let mut st = self.inner.state.lock().unwrap();
        if let Some(j) = st.jobs.get_mut(&self.id) {
            if !j.status.is_finished() {
                j.status = JobStatus::Running {
                    progress: fraction.clamp(0.0, 1.0),
                    note: note.into(),
                };
            }
        }
    }

    pub fn cancelled(&self) -> bool {
        self.inner.state.lock().unwrap().cancel.contains(&self.id)
    }
}

type Work = Box<dyn FnOnce(&Progress) -> Result<serde_json::Value, String> + Send>;

struct State {
    jobs: HashMap<String, JobInfo>,
    order: Vec<String>,
    queue: VecDeque<(String, Work)>,
    cancel: std::collections::HashSet<String>,
    next: u64,
    shutdown: bool,
}

struct Inner {
    state: Mutex<State>,
    wake: Condvar,
    done: Condvar,
}

/// A fixed pool of worker threads.
#[derive(Clone)]
pub struct JobQueue {
    inner: Arc<Inner>,
}

impl JobQueue {
    pub fn new(workers: usize) -> Self {
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                jobs: HashMap::new(),
                order: vec![],
                queue: VecDeque::new(),
                cancel: Default::default(),
                next: 1,
                shutdown: false,
            }),
            wake: Condvar::new(),
            done: Condvar::new(),
        });
        for _ in 0..workers.max(1) {
            let inner = inner.clone();
            std::thread::spawn(move || worker(inner));
        }
        Self { inner }
    }

    pub fn submit(
        &self,
        kind: &str,
        label: &str,
        work: impl FnOnce(&Progress) -> Result<serde_json::Value, String> + Send + 'static,
    ) -> String {
        let mut st = self.inner.state.lock().unwrap();
        let id = format!("job_{}", st.next);
        st.next += 1;
        st.jobs.insert(
            id.clone(),
            JobInfo {
                id: id.clone(),
                kind: kind.into(),
                label: label.into(),
                status: JobStatus::Queued,
            },
        );
        st.order.push(id.clone());
        st.queue.push_back((id.clone(), Box::new(work)));
        self.inner.wake.notify_one();
        id
    }

    pub fn status(&self, id: &str) -> Option<JobInfo> {
        self.inner.state.lock().unwrap().jobs.get(id).cloned()
    }

    /// All jobs, oldest first.
    pub fn list(&self) -> Vec<JobInfo> {
        let st = self.inner.state.lock().unwrap();
        st.order
            .iter()
            .filter_map(|id| st.jobs.get(id).cloned())
            .collect()
    }

    /// Ask a job to stop. Queued jobs stop at once; running ones when they
    /// next check [`Progress::cancelled`].
    pub fn cancel(&self, id: &str) {
        let mut st = self.inner.state.lock().unwrap();
        st.cancel.insert(id.to_string());
        if let Some(pos) = st.queue.iter().position(|(j, _)| j == id) {
            st.queue.remove(pos);
            if let Some(j) = st.jobs.get_mut(id) {
                j.status = JobStatus::Cancelled;
            }
            self.inner.done.notify_all();
        }
    }

    /// Block until a job finishes, returning its final status.
    pub fn wait(&self, id: &str) -> Option<JobStatus> {
        let mut st = self.inner.state.lock().unwrap();
        loop {
            match st.jobs.get(id) {
                None => return None,
                Some(j) if j.status.is_finished() => return Some(j.status.clone()),
                _ => st = self.inner.done.wait(st).unwrap(),
            }
        }
    }
}

impl JobQueue {
    /// Stop the workers once the queue is empty. Running jobs finish first.
    pub fn shutdown(&self) {
        self.inner.state.lock().unwrap().shutdown = true;
        self.inner.wake.notify_all();
    }
}

fn worker(inner: Arc<Inner>) {
    loop {
        let (id, work) = {
            let mut st = inner.state.lock().unwrap();
            loop {
                if st.shutdown {
                    return;
                }
                if let Some(next) = st.queue.pop_front() {
                    break next;
                }
                st = inner.wake.wait(st).unwrap();
            }
        };
        let progress = Progress {
            id: id.clone(),
            inner: inner.clone(),
        };
        progress.set(0.0, "started");
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&progress)));
        let mut st = inner.state.lock().unwrap();
        let cancelled = st.cancel.contains(&id);
        if let Some(j) = st.jobs.get_mut(&id) {
            j.status = match result {
                _ if cancelled => JobStatus::Cancelled,
                Ok(Ok(v)) => JobStatus::Done { result: v },
                Ok(Err(e)) => JobStatus::Failed { error: e },
                Err(_) => JobStatus::Failed {
                    error: "job panicked".into(),
                },
            };
        }
        inner.done.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_and_reports() {
        let q = JobQueue::new(2);
        let a = q.submit("test", "ok", |p| {
            p.set(0.5, "halfway");
            Ok(serde_json::json!({"n": 1}))
        });
        let b = q.submit("test", "fails", |_| Err("nope".into()));
        assert_eq!(
            q.wait(&a),
            Some(JobStatus::Done {
                result: serde_json::json!({"n": 1})
            })
        );
        assert_eq!(
            q.wait(&b),
            Some(JobStatus::Failed {
                error: "nope".into()
            })
        );
        assert_eq!(q.list().len(), 2);
    }

    #[test]
    fn cancel_running() {
        let q = JobQueue::new(1);
        let id = q.submit("test", "loop", |p| {
            for _ in 0..1000 {
                if p.cancelled() {
                    return Err("stopped".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            Ok(serde_json::Value::Null)
        });
        std::thread::sleep(std::time::Duration::from_millis(20));
        q.cancel(&id);
        assert_eq!(q.wait(&id), Some(JobStatus::Cancelled));
    }
}
