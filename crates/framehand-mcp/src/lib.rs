//! Framehand's MCP server (plan 6.1, M2). It is a thin wrapper: every tool is
//! [`framehand_tools::Workspace::call`], the same layer the `framehand` CLI and
//! (from M4) the app use, so all three edit through one command API (rule 9).
//!
//! Each tool call is one transaction and one undo step (rule 10). Calls run
//! one at a time on a blocking thread, since rendering and exports block.

use base64::Engine;
use framehand_core::Author;
use framehand_tools::{specs, ToolError, Workspace};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    InitializeResult, ListToolsResult, PaginatedRequestParams, ServerCapabilities, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum McpServerError {
    #[error(transparent)]
    Tools(#[from] ToolError),
    #[error("MCP: {0}")]
    Protocol(String),
}

/// The server: one open project, shared by all calls of a session.
#[derive(Clone)]
pub struct FramehandServer {
    ws: Arc<Mutex<Workspace>>,
    tools: Arc<Vec<Tool>>,
}

/// A session that is a video's chat in the app, where the user can be asked.
#[derive(Debug, Clone)]
pub struct Chat {
    /// The app's settings folder.
    pub config: PathBuf,
    pub video: String,
    /// How long one call waits for the user to answer a card.
    pub wait: Duration,
}

/// The tool list as MCP sees it, built from [`specs::all`]. Without the
/// internet there are no web tools.
pub fn tool_list(web: bool) -> Vec<Tool> {
    specs::all()
        .into_iter()
        .filter(|s| web || !s.name.starts_with("web_"))
        .map(|s| {
            let schema = match s.schema {
                serde_json::Value::Object(m) => m,
                _ => serde_json::Map::new(),
            };
            Tool::new(s.name, s.description, Arc::new(schema))
                .with_annotations(ToolAnnotations::new().read_only(s.read_only))
        })
        .collect()
}

impl FramehandServer {
    /// Open the project at `root`. Changes are recorded as made by agent
    /// session `session` (for undo history and "changed by user" checks). The
    /// session can bring in only files of the project's own folder (M9).
    pub fn open(root: &Path, session: &str) -> Result<Self, McpServerError> {
        let ws = Self::workspace(root, session)?.with_config(framehand_tools::access::config_dir());
        Ok(Self::serving(ws))
    }

    /// The same, for a chat in the app: a call that needs the user's answer
    /// waits for it.
    pub fn open_chat(root: &Path, session: &str, chat: Chat) -> Result<Self, McpServerError> {
        let ws = Self::workspace(root, session)?
            // The agent goes on without sound whose license isn't known.
            .with_ask_wait(chat.wait.min(Duration::from_secs(45)))
            .with_config(Some(chat.config))
            .in_chat(&chat.video, chat.wait);
        Ok(Self::serving(ws))
    }

    fn workspace(root: &Path, session: &str) -> Result<Workspace, McpServerError> {
        let author = Author::Agent {
            session: session.to_string(),
        };
        Ok(Workspace::open(root, author)?.fenced())
    }

    fn serving(ws: Workspace) -> Self {
        let web = ws.switches().web;
        Self {
            ws: Arc::new(Mutex::new(ws)),
            tools: Arc::new(tool_list(web)),
        }
    }

    /// Run one tool call and turn the result into MCP content. Tool errors go
    /// back to the agent as readable error results, not protocol errors.
    pub fn run(&self, name: &str, args: serde_json::Value) -> CallToolResult {
        let mut ws = match self.ws.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        match ws.call(name, &args) {
            Ok(out) => {
                let mut content = vec![ContentBlock::text(out.text)];
                for img in out.images {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&img.data);
                    content.push(ContentBlock::image(b64, img.mime));
                }
                CallToolResult::success(content)
            }
            Err(e) => CallToolResult::error(vec![ContentBlock::text(format!("error: {e}"))]),
        }
    }

    /// Serve over stdin/stdout until the client hangs up.
    pub async fn serve_stdio(self) -> Result<(), McpServerError> {
        let running = self
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| McpServerError::Protocol(e.to_string()))?;
        running
            .waiting()
            .await
            .map_err(|e| McpServerError::Protocol(e.to_string()))?;
        Ok(())
    }
}

impl ServerHandler for FramehandServer {
    fn get_info(&self) -> InitializeResult {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("framehand", env!("CARGO_PKG_VERSION")))
            .with_instructions(specs::INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult {
            tools: (*self.tools).clone(),
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let args = request
            .arguments
            .map(serde_json::Value::Object)
            .unwrap_or_else(|| serde_json::json!({}));
        let me = self.clone();
        let name = request.name.to_string();
        let result = tokio::task::spawn_blocking(move || me.run(&name, args))
            .await
            .map_err(|e| McpError::internal_error(format!("tool task failed: {e}"), None))?;
        Ok(result.into())
    }
}
