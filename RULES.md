# Framehand rules

Hard rules for anyone working on Framehand, human or agent. They come from
`plan/PLAN.md`; when a rule here and the plan differ, the plan wins and this
file gets fixed.

## Scope and providers

1. Framehand **edits**. It never calls outside video-, image- or audio-generation
   services (Higgsfield, Runway, Kling and the like).
2. Built-in generation is allowed only when the active model can do it through
   its own CLI and plan. Results are imported into `media/` with their prompt,
   model and character IDs recorded.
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
8. Pre-approve only Framehand's own MCP tools in each CLI's config.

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

## Working on the repo

17. Never push to `main`. Work on a branch and open a pull request; the owner
    merges.
18. If the plan or spec doesn't settle a choice, ask the owner before making it.
19. Don't add AI-tool attribution anywhere in the repo: no "written with"
    or "generated with" notes, no co-author trailers for AI tools, in files,
    commits or pull requests.
20. `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test` pass before a PR
    is opened.
