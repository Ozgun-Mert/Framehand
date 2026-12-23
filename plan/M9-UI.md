# M9: a UI that feels like Claude Code

> Part of `plan/PLAN.md`. Written 2026-12-23 after the owner's first real use of
> the app. UI first; other work waits until this is done.

## 1. What's wrong today

| # | Seen in the app | Cause in the code |
|---|---|---|
| 1 | No sidebar. Projects and videos are separate pages reached by a top bar | `App.tsx` has a header and one page at a time |
| 2 | Adding a project or video means filling in a form with name, format and fps | `Home.tsx`, `Project.tsx` |
| 3 | The chat is full of tool names, JSON, revisions, model starts, checkpoints and costs | `Chat.tsx` prints every `AgentEvent` as a log line |
| 4 | The model box is a text field with three aliases and no version numbers. No effort choice | `detect.rs` hard-codes `sonnet`, `opus`, `haiku` |
| 5 | After Stop, a model change or an app restart, the agent forgets the chat ("I haven't made any changes in this session") | `backend.rs` and `session.rs` start a new CLI session each time |

Number 5 isn't only looks: a model picker you can use mid-chat needs it fixed,
so it's part of this milestone.

## 2. Owner's decisions (2026-12-23)

| Topic | Decision |
|---|---|
| Chat detail | Steps fold into **one plain-language line that opens on click** |
| Layout | Sidebar, chat in the middle, **preview in a right pane** that resizes and closes |
| Model picker | **One menu** for Claude and Codex, with version numbers, More models and Effort |
| Projects | **Any folder on the PC**, like Claude Code |
| Media already in the folder | Shown and **used in place**. Framehand's own files go in one `.framehand` subfolder |
| Sidebar actions | Rename, delete, pin, search, and working/done marks |
| Going back | **From your own message**: "Restore video to before this". Undo and Redo stay under the preview |
| Look | Dark only, close to Claude Code. Framehand keeps its own logo and orange accent |

## 3. The screens

### 3.1 Layout

```
+------------------+-------------------------------+------------------+
| [=] Framehand    |  Trial Video v                |  Open in editor  |
|                  |-------------------------------|                  |
| + New video      |                               |   +----------+   |
|   Search  Ctrl+K |      my message               |   |          |   |
|                  |                               |   |  video   |   |
| Pinned           |  I'll switch the font.        |   |          |   |
|   Launch teaser  |    Edited the timeline,       |   +----------+   |
|                  |    checked 2 frames  >        |  > --o---- 0:03  |
| Projects       + |                               |  Undo   Redo     |
|  v formsynced    |  Done: every form uses Inter. |                  |
|     Trial Video *|                               |  Memory change   |
|     Ad, vertical |  +-------------------------+  |  waiting (1)     |
|     Show more    |  | Message the agent       |  |                  |
|  > my-channel    |  | +  mic   Opus 5.6 High ^|  |                  |
| Settings         |  +-------------------------+  |                  |
+------------------+-------------------------------+------------------+
```

- The top bar goes away. The sidebar is on every screen, resizes, and hides
  with a button or Ctrl+B. It starts hidden in the editor, which needs the width.
- The right pane resizes and closes, and remembers both. Below about 1000 px
  wide it closes by itself and a button opens it over the chat.

### 3.2 Sidebar

- **New video** (Ctrl+N), **Search** (Ctrl+K), **Pinned**, **Projects**,
  **Settings** at the bottom.
- Projects are folders that open and close. Videos show newest first, five at
  a time, then "Show more". Hovering a project shows "+" (new video in it) and "...".
- "..." and right-click on a video: Rename, Pin, Open in editor, Show in
  folder, Delete. Delete moves the video to the Recycle Bin after a confirm.
- "..." and right-click on a project: New video, Rename, Pin, Project memory,
  Show in folder, Remove from sidebar. Removing never deletes files.
- Marks: a spinner while the agent works, a dot when it finished and you
  haven't looked yet, and a "needs you" mark while a Higgsfield request waits.
- Several videos can work at the same time.

### 3.3 New video

Works like a new session in Claude Code: no form.

- A centred message box, with small buttons under it: **project** and **format**
  (Landscape, Vertical or Square, and fps).
- The project menu lists recent projects, then "Choose folder...". Picking a
  folder that isn't a project yet makes it one.
- The format starts at the last one used in that project.
- Sending the first message makes the video and opens its chat. Nothing is
  saved before that.
- The name comes from the message at first. The agent then gives it a short
  title with a new `video_rename` tool, unless you already renamed it.

### 3.4 Chat

What shows:

- Your messages (right, soft bubble) and the agent's text (no bubble, with
  lists, bold and code formatted).
- Steps between two texts as **one line**, such as "Edited the timeline,
  checked 2 frames". While running it shows the current step ("Moving 2 items...").
- Click the line for the list of steps. Click a step for its raw input and answer.
- Failed steps: the agent usually fixes these itself, so they only show inside
  the opened list. An error that ends the turn shows in the chat in plain words.
- "Stopped" as a quiet line after Stop.
- Memory changes and Higgsfield requests as cards with buttons, since they need you.

What no longer shows: tool names, JSON, ids, revisions, "started", checkpoints,
token counts and cost. Usage moves to a tooltip on the finished turn's "..." menu.

Plain words for steps come from one table in the UI, keyed by tool name:

| Tools | Line |
|---|---|
| `timeline_*`, `project_overview`, `memory_get`, `media_list`, `media_search`, `footage_search` | Looked through the project |
| `edit`, `item_*`, `prop_set`, `keyframe_set`, `track_set`, `transition_add`, `effect_*` | Edited the timeline (counts merge) |
| `text_add`, `shape_add`, `svg_add`, `character_place`, `template_apply` | Added titles and graphics |
| `clip_add`, `media_import`, `generation_import` | Added media |
| `render_frames`, `render_contact_sheet`, `deep_check_run` | Checked N frames |
| `captions_*`, `media_transcribe` | Made captions |
| `voice_tts`, `character_lipsync`, `music_add`, `audio_duck` | Worked on sound |
| `validate_run` | Checked the video for problems |
| `render_export` | Exported the video |
| anything not listed | Did one more step (never the raw name) |

A test fails when a tool in `framehand-tools` has no entry, so new tools can't
leak their names into the chat.

Hovering your own message shows **Restore video to before this** and Copy. That
needs a checkpoint made *before* each turn, not only after it, so edits you
made by hand between two messages aren't lost. The old checkpoint list goes.

### 3.5 Message box

- One rounded box that grows with the text. Enter sends, Shift+Enter makes a new line.
- Left: "+" (Add files, Deep check on/off) and a microphone icon for voice.
  Deep check shows as a small chip while on.
- Right: the model button and a round send button that turns into Stop while working.
- Files can also be dropped or pasted into the box.

### 3.6 Model and effort

- One button that reads like "Opus 5.6 High". The menu: Claude models, Codex
  models, then **Effort** and **More models** as side menus. Keys 1 to 9 pick a model.
- Names, version numbers, descriptions, the "More models" group and the effort
  levels **come from the installed CLIs**, never from a list in Framehand (P5).
  - Claude Code: the `initialize` control request in stream-json mode answers
    with `models` (`value`, `displayName`, `description`, `overflow`,
    `supportedEffortLevels`). Tried on 2.1.355: it returns the same list as
    Claude Code's own menu, and no model is called. The answer also has an
    `account` part. Framehand reads only `models` and drops the rest, unlogged (RULES 5).
  - Codex: `model/list` from the App Server, already used today. To check:
    whether it gives display names and effort levels. Codex isn't installed on
    the owner's PC, so this part is tested with the fake CLI first.
- Effort goes to Claude Code as `--effort`. A model without effort levels
  (Haiku 4.5) hides the Effort row.
- The list is kept between starts and refreshed in the background, so the menu
  opens at once. If the CLI can't answer, the button says "Default".
- A CLI that isn't installed shows one gray line with how to install it.
- Claude Code's list doesn't say which models cost extra usage credits, so
  Framehand can't show that badge unless a later version reports it.
- The choice is kept per video, and new videos start with the last one used.

### 3.7 The agent keeps the conversation

- Save the CLI's session id with the video and resume it: `--resume <id>` for
  Claude Code, the App Server's thread resume for Codex. This covers Stop, an
  app restart, and a change of model or effort.
- If a session can't be resumed, start a new one with a short summary of the
  chat so far and say so in one quiet line.
- Claude and Codex can't read each other's sessions. Switching between them
  mid-chat uses the same summary.

### 3.8 Other screens

- **Settings** opens in the middle with its sections on the left. Same options as now.
- **Project memory** gets its own page from the project's "..." menu.
- **Editor**: only colours, buttons and spacing change here. Its tools and
  layout stay as they are.

## 4. Projects as any folder

```
C:\Videos\formsynced\          <- the folder you picked
  talk.mp4, logo.png, ...      <- your files, never moved or changed
  .framehand\                  <- everything Framehand makes
    project.json, memory\, media\, cache\, videos\
```

- Framehand scans the folder for video, audio and picture files and lists them.
  It reads a file's details only when it's shown or used. The scan skips hidden
  folders and `node_modules`, and stops at a set number of files with a note.
- Drives, the Windows folder and the user folder itself are refused as projects.
- Agents reach only media inside the chosen folder. The checks that keep tools
  inside the project get tests for `..`, links and other drives.
- Paths are stored relative to the folder, so moving or renaming it is fine.
- Music still needs a license on record (RULES 16). For music found in the
  folder, Framehand asks once before the first use.
- Projects in `Documents\Framehand` keep their layout and show in the sidebar
  by themselves. Nothing is moved or converted.
- The sidebar's list (folders, pins, open or closed) lives in the app's own
  settings folder.

## 5. How it's built

- React as now. New packages: `lucide-react` (icons, ISC) and `react-markdown`
  (MIT). Menus, panes and dialogs are small components of our own.
- `style.css` splits into colour and size variables plus one file per part.
- All UI changes keep going through the same backend commands (RULES 9).
- Checks: Vitest for step grouping and labels; Rust tests with the fake CLIs
  for models, effort and resume; screenshots of every screen in a browser with
  a pretend backend, at 900, 1280 and 1920 px wide; then one real run with
  Claude Code on the owner's PC.

## 6. Steps

| Step | What | Done when |
|---|---|---|
| **9.1** Look and shell | Colours, icons, sidebar with projects and videos, resizable panes | You move between videos without leaving the screen |
| **9.2** Chat | Folded steps, formatted text, cards, restore from a message | The turn in the owner's screenshot reads as two sentences and one or two gray lines |
| **9.3** Message box and models | New box, model and effort menu from the CLIs | The menu shows the same Claude models as Claude Code |
| **9.4** Keeping the conversation | Resume after Stop, restart and model change | After Stop, "continue" goes on with the same work |
| **9.5** Folders and new video | Any folder as project, media in place, new video without a form | Pick a folder, type a request, get a video |
| **9.6** Sidebar extras | Rename, delete, pin, search, marks, several at once | Two videos work at the same time and both show their state |
| **9.7** Settings, memory page, editor colours | Same look everywhere | No screen still has the old look |

Each step is usable on its own. 9.1 to 9.4 fix what the owner reported and come first.

## 7. Not in this milestone

Light theme, a list of versions with pictures, changes to the editor's tools,
web access or reading other folders for agents, and new video features.
