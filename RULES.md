# Framehand rules

Hard rules for anyone working on Framehand, human or agent. They come from
`plan/PLAN.md`; when a rule here and the plan differ, the plan wins and this
file gets fixed.

## Scope and providers

1. Framehand **edits**. It never calls outside video-, image- or audio-generation
   services (Runway, Kling and the like) itself. The one exception is
   Higgsfield (M7), and only through the user's own subscription: Higgsfield's
   official MCP server is given to Claude Code or Codex only once the user
   picks a Higgsfield mode in Settings (ask before each generation, or
   generate without asking; until then agents make videos with Framehand's
   own tools), the user signs in inside that CLI, and Framehand never sees, stores or
   asks for a Higgsfield login or API key.
2. Generation is allowed only through the active model's own CLI and plan, or
   through Higgsfield as in rule 1. Results are imported into `media/` with
   their prompt, model, source and character IDs recorded. Pictures of web
   pages and files from the web that the user allowed one by one (M10) aren't
   generation; they keep their address, date and license.
3. Providers are **Anthropic and OpenAI only**. No Google or Gemini driver,
   model or dependency unless the plan's decision in section 11.4 is reopened.

## Logins, tokens and legal (plan section 11)

4. Drive only the **official, unmodified** `claude` and `codex` binaries the user
   signed in to. Never patch, wrap or proxy them.
5. Never read, copy, store or forward credentials or tokens (`~/.claude`,
   `~/.codex` or anything similar). Never offer a Claude.ai or ChatGPT login
   inside Framehand.
6. Never run Claude Code with `--bare` in plan mode (it ignores the plan login).
7. Codex goes through the official App Server with `clientInfo.name = "framehand"`.
   Never reuse Codex's OAuth client or tokens.
8. Pre-approve only Framehand's own MCP tools in each CLI's config, plus the
   CLI's own web search while the user has Web on, and its way to ask the user
   questions (M10). Files, pages and everything else go through Framehand's
   tools, so one fence holds for every agent.

## Architecture

9. Everything goes through **one command API**. UI clicks, the in-app agent and
   external agents (MCP, `framehand` CLI) use the same commands.
10. Each agent tool call is one atomic transaction and one undo step. Each agent
    turn creates a checkpoint. Conflicting edits fail with a clear
    "changed by user" error.
11. Times are rational frames (`frame / fps`), never floats.
12. Every timeline object has a stable short ID (`clip_8f2`).
13. One compositor for preview and export. Golden-frame tests guard it.
14. Agents never get raw video. Tools return compact text summaries and small
    images with IDs.
15. Project memory is structured data with IDs. Memory edits are versioned and
    each video pins the memory version it was made with.
16. Media keeps its license on record. Only clearly licensed music and SFX.

## Licensing (plan section 11.7)

17. Framehand is under the PolyForm Noncommercial License 1.0.0, copyright
    Özgün Mert Sahin. Don't change the license or add another one.
18. **No GPL libraries** linked or built into Framehand's own code (Rust crates,
    web UI packages, anything compiled in). Permissive licenses, MPL-2.0 and
    dynamically linked LGPL are fine. Check a dependency's license before
    adding it.
19. GPL programs are allowed only as **separate sidecar programs** that
    Framehand runs and talks to over pipes, never linked in. The FFmpeg build
    with x264/x265 is the main case. If Framehand is ever shared, each GPL
    sidecar ships with its GPL notice and a link to its source.

## Working on the repo

20. Never push to `main`. Work on a branch and open a pull request; the owner
    merges.
21. If the plan or spec doesn't settle a choice, ask the owner before making it.
22. Don't add AI-tool attribution anywhere in the repo: no "written with"
    or "generated with" notes, no co-author trailers for AI tools, in files,
    commits or pull requests.
23. `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test` pass before a PR
    is opened.
