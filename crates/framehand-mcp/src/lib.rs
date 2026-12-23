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
use std::path::Path;
use std::sync::{Arc, Mutex};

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

/// The tool list as MCP sees it, built from [`specs::all`].
pub fn tool_list() -> Vec<Tool> {
    specs::all()
        .into_iter()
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
        Self::open_waiting(root, session, std::time::Duration::ZERO)
    }

    /// The same, for the app: a call that needs the user's answer waits this
    /// long for it.
    pub fn open_waiting(
        root: &Path,
        session: &str,
        wait: std::time::Duration,
    ) -> Result<Self, McpServerError> {
        let ws = Workspace::open(
            root,
            Author::Agent {
                session: session.to_string(),
            },
        )?
        .fenced()
        .with_ask_wait(wait);
        Ok(Self {
            ws: Arc::new(Mutex::new(ws)),
            tools: Arc::new(tool_list()),
        })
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
