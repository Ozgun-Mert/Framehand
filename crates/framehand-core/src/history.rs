//! Transactions, undo/redo and conflict detection (plan P9).
//!
//! Each transaction is a list of commands applied atomically: all or nothing,
//! one undo step. Items carry the timeline revision that last changed them; an
//! agent can pass the revisions it read, and the transaction fails with
//! [`EditError::ChangedSinceRead`] if someone changed those items meanwhile.

use crate::commands::{self, Command, Ctx, EditError, EditResult, Effects};
use crate::ids::IdGen;
use crate::timeline::{Item, Timeline};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Who made a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    User,
    Agent { session: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transaction {
    pub label: String,
    pub author: Author,
    pub commands: Vec<Command>,
    /// Item id → revision the author last saw.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub expect: BTreeMap<String, u64>,
}

impl Transaction {
    pub fn user(label: impl Into<String>, commands: Vec<Command>) -> Self {
        Self {
            label: label.into(),
            author: Author::User,
            commands,
            expect: BTreeMap::new(),
        }
    }

    pub fn agent(
        session: impl Into<String>,
        label: impl Into<String>,
        commands: Vec<Command>,
    ) -> Self {
        Self {
            label: label.into(),
            author: Author::Agent {
                session: session.into(),
            },
            commands,
            expect: BTreeMap::new(),
        }
    }

    pub fn expecting(mut self, id: impl Into<String>, rev: u64) -> Self {
        self.expect.insert(id.into(), rev);
        self
    }
}

/// Result of a transaction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    /// Timeline revision after the change.
    pub rev: u64,
    pub created: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Step {
    label: String,
    author: Author,
    before: Timeline,
}

/// Undo/redo history that can be saved next to a timeline, so undo works
/// across processes (the app, the MCP server and the CLI).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct History {
    /// Revision of the timeline this history belongs to.
    pub rev: u64,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl History {
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
}

/// Holds a timeline and its undo/redo history.
#[derive(Debug)]
pub struct Editor {
    timeline: Timeline,
    undo: Vec<Step>,
    redo: Vec<Step>,
    ids: IdGen,
    /// Maximum undo steps kept in memory.
    pub max_undo: usize,
}

impl Editor {
    pub fn new(timeline: Timeline) -> Self {
        Self::with_ids(timeline, IdGen::default())
    }

    pub fn with_ids(timeline: Timeline, ids: IdGen) -> Self {
        Self {
            timeline,
            undo: vec![],
            redo: vec![],
            ids,
            max_undo: 500,
        }
    }

    /// An editor that continues a saved history. The history is used only
    /// if it belongs to this exact timeline revision; otherwise it starts
    /// empty (the timeline was changed by something that kept no history).
    pub fn with_history(timeline: Timeline, history: History) -> Self {
        let mut e = Self::new(timeline);
        if history.rev == e.timeline.rev {
            e.undo = history.undo;
            e.redo = history.redo;
        }
        e
    }

    /// The history to save, keeping the newest `keep` undo and redo steps.
    pub fn history(&self, keep: usize) -> History {
        let tail = |v: &Vec<Step>| v[v.len().saturating_sub(keep)..].to_vec();
        History {
            rev: self.timeline.rev,
            undo: tail(&self.undo),
            redo: tail(&self.redo),
        }
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    pub fn into_timeline(self) -> Timeline {
        self.timeline
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Labels of the undo stack, newest last.
    pub fn undo_labels(&self) -> Vec<(String, Author)> {
        self.undo
            .iter()
            .map(|s| (s.label.clone(), s.author.clone()))
            .collect()
    }

    /// Apply a transaction atomically.
    pub fn apply(&mut self, txn: &Transaction) -> EditResult<Applied> {
        for (id, expected) in &txn.expect {
            let actual = self
                .timeline
                .item(id)
                .map(Item::rev)
                .ok_or_else(|| EditError::UnknownItem(id.clone()))?;
            if actual != *expected {
                return Err(EditError::ChangedSinceRead {
                    id: id.clone(),
                    expected: *expected,
                    actual,
                });
            }
        }
        if txn.commands.is_empty() {
            return Err(EditError::Invalid("transaction has no commands".into()));
        }
        let before = self.timeline.clone();
        let mut next = self.timeline.clone();
        let mut ctx = Ctx {
            fps: next.format.fps,
            ids: &mut self.ids,
            taken: next.all_ids(),
            effects: Effects::default(),
        };
        for (i, cmd) in txn.commands.iter().enumerate() {
            commands::apply(&mut next, cmd, &mut ctx).map_err(|e| match e {
                EditError::Invalid(m) if txn.commands.len() > 1 => {
                    EditError::Invalid(format!("command {}: {m}", i + 1))
                }
                other => other,
            })?;
        }
        let effects = ctx.effects;
        let rev = before.rev + 1;
        next.rev = rev;
        let changed = stamp_revs(&before, &mut next, rev);
        self.timeline = next;
        self.undo.push(Step {
            label: txn.label.clone(),
            author: txn.author.clone(),
            before,
        });
        if self.undo.len() > self.max_undo {
            self.undo.remove(0);
        }
        self.redo.clear();
        let created: Vec<String> = effects
            .created
            .into_iter()
            .filter(|id| {
                self.timeline.item(id).is_some()
                    || self.timeline.track(id).is_some()
                    || self.timeline.markers.iter().any(|m| &m.id == id)
            })
            .collect();
        Ok(Applied {
            rev,
            changed: changed
                .into_iter()
                .filter(|c| !created.contains(c))
                .collect(),
            created,
            removed: effects.removed,
        })
    }

    /// Put a whole earlier timeline in place (restoring a checkpoint) as one
    /// undo step, so Undo brings back what was there.
    pub fn replace(&mut self, timeline: Timeline, label: &str, author: Author) {
        let current = std::mem::replace(&mut self.timeline, timeline);
        self.restore_revs(&current);
        self.undo.push(Step {
            label: label.into(),
            author,
            before: current,
        });
        if self.undo.len() > self.max_undo {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Undo the last transaction. Returns its label.
    pub fn undo(&mut self) -> Option<String> {
        let step = self.undo.pop()?;
        let current = std::mem::replace(&mut self.timeline, step.before.clone());
        self.restore_revs(&current);
        let label = step.label.clone();
        self.redo.push(Step {
            label: step.label,
            author: step.author,
            before: current,
        });
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let step = self.redo.pop()?;
        let current = std::mem::replace(&mut self.timeline, step.before.clone());
        self.restore_revs(&current);
        let label = step.label.clone();
        self.undo.push(Step {
            label: step.label,
            author: step.author,
            before: current,
        });
        Some(label)
    }

    /// After undo/redo the timeline moves forward in revision so readers
    /// notice, and every item that differs from what they saw is re-stamped.
    fn restore_revs(&mut self, previous: &Timeline) {
        let rev = previous.rev + 1;
        self.timeline.rev = rev;
        stamp_revs(previous, &mut self.timeline, rev);
    }
}

/// Content of each item without its revision, keyed by id.
fn item_map(tl: &Timeline) -> HashMap<String, serde_json::Value> {
    let mut m = HashMap::new();
    for t in &tl.tracks {
        for i in &t.items {
            if let Some(id) = i.id() {
                let mut v = serde_json::to_value(i).expect("serializable");
                if let Some(o) = v.as_object_mut() {
                    o.remove("rev");
                    // Where it sits counts too: a moved item has changed.
                    o.insert("@track".into(), t.id.clone().into());
                    if let Some(r) = tl.item_range(id) {
                        o.insert("@start".into(), r.start.into());
                    }
                }
                m.insert(id.to_string(), v);
            }
        }
    }
    m
}

/// Set `rev` on every item that is new, differs from `before` or moved.
/// Returns the ids.
fn stamp_revs(before: &Timeline, after: &mut Timeline, rev: u64) -> Vec<String> {
    let old = item_map(before);
    let new = item_map(after);
    let mut changed = vec![];
    for t in &mut after.tracks {
        for i in &mut t.items {
            if let Some(id) = i.id().map(String::from) {
                if old.get(&id) != new.get(&id) {
                    i.set_rev(rev);
                    changed.push(id);
                }
            }
        }
    }
    changed
}
