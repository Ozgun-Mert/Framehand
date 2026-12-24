//! Cards: things only the user can decide while an agent works (M10). A tool
//! asks through [`crate::asks`] and the app shows it in the video's chat.
//! Agents outside the app have no chat there, so nobody is asked and the
//! answer is what the user allowed before.

use super::*;
use crate::access::Access;
use crate::asks::{Asks, Reply};
use crate::switches::{SwitchStore, Switches};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub(crate) struct Link {
    /// The app's settings folder.
    pub config: Option<PathBuf>,
    /// The video whose chat shows this session's cards.
    pub chat: Option<String>,
    /// How long one call waits for a card's answer.
    pub wait: Duration,
    /// What the user said no to, so this session doesn't ask again.
    pub refused: HashSet<String>,
    pub reach: crate::web::Reach,
}

/// What came of a card.
pub(crate) enum Card {
    Answer(Value),
    /// Nobody can be asked: the agent isn't in a Framehand chat.
    Nobody,
}

impl Workspace {
    /// Use the app's settings folder, where the user's permissions are.
    pub fn with_config(mut self, config: Option<PathBuf>) -> Self {
        self.link.config = config;
        self
    }

    /// This session is a video's chat in the app: cards can be shown there,
    /// and a call waits this long for an answer.
    pub fn in_chat(mut self, video: &str, wait: Duration) -> Self {
        self.link.chat = Some(video.into());
        self.link.wait = wait;
        self
    }

    pub(crate) fn access(&self) -> Option<Access> {
        self.link.config.as_deref().map(Access::new)
    }

    /// Plan or Make, and the internet, as the user has them now.
    pub fn switches(&self) -> Switches {
        match (&self.link.config, &self.link.chat) {
            (Some(c), Some(v)) => SwitchStore::new(c).get(self.project.folder(), v),
            _ => Switches::default(),
        }
    }

    /// Ask the user with a card and wait. An answer that takes longer than
    /// one call may last is picked up when the agent makes the same call
    /// again: the question stays in the chat.
    pub(crate) fn ask_card(&self, kind: &str, key: &str, data: Value) -> ToolResult<Card> {
        self.ask_card_for(kind, key, data, self.link.wait)
    }

    pub(crate) fn ask_card_for(
        &self,
        kind: &str,
        key: &str,
        data: Value,
        wait: Duration,
    ) -> ToolResult<Card> {
        let (Some(config), Some(chat)) = (&self.link.config, &self.link.chat) else {
            return Ok(Card::Nobody);
        };
        let asks = Asks::new(config);
        let ask = asks
            .open(self.project.folder(), chat, kind, key, data)
            .map_err(|e| ToolError::BadArgs(format!("couldn't ask the user: {e}")))?;
        match asks.wait(&ask.id, Some(wait)) {
            Reply::Answer(v) => Ok(Card::Answer(v)),
            Reply::Gone => bad("the user stopped here"),
            Reply::Later => bad(
                "The user hasn't answered the card in the chat yet. To keep waiting, make this same call again with the same arguments.",
            ),
        }
    }

    /// A yes-or-no card, asked once per session when the answer is no. None
    /// when nobody can be asked.
    pub(crate) fn ask_ok(
        &mut self,
        kind: &str,
        key: &str,
        data: Value,
        no: &str,
    ) -> ToolResult<Option<()>> {
        let mark = format!("{kind}|{key}");
        if self.link.refused.contains(&mark) {
            return bad(no);
        }
        match self.ask_card(kind, key, data)? {
            Card::Nobody => Ok(None),
            Card::Answer(v) if v["allow"] == true => Ok(Some(())),
            Card::Answer(_) => {
                self.link.refused.insert(mark);
                bad(no)
            }
        }
    }
}
