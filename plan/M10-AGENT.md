# M10: an agent that can look around, and plan first

> Part of `plan/PLAN.md`. Written 2026-12-24 with the owner. Built on
> 2026-12-24; section 10 lists what was decided while building and what still
> has to be tried by hand.

## 1. Why

In the first real chat the owner asked the agent to look at
`C:\Development\BUSSINESS\formsynced` and make an ad for it. It couldn't: it
sees only the project's media and has no internet. It also starts editing at
once, so a wrong idea is only visible after it's built.

## 2. Owner's decisions (2026-12-24)

| Topic | Decision |
|---|---|
| Files | The project folder is free to read. Any other folder needs your permission once, then **everything in it** can be read, subfolders included. Reading only |
| Secrets | Files that look like passwords or keys are skipped, even in an allowed folder |
| Internet | Search and read pages, take page screenshots, record page clips, bring in pictures and music, watch videos (YouTube, Reels) |
| Asking | **Only downloads ask first.** Searching, reading and screenshots run freely |
| Switch | Internet is on; the "+" menu has a **Web** switch per video |
| Watching videos | **You play it, the agent watches.** Framehand downloads nothing |
| Watched videos | Learn from them. Clips can be reused only from **a file you provide**, after you confirm you have the rights |
| Plan's form | **Storyboard in words**, no pictures |
| Changing a plan | **In the chat**, like Claude Code |
| Modes | **Plan** and **Make**. New videos start in **Make** |
| Where | Bottom left of the message box, next to "+". Shift+Tab switches |

## 3. Plan and Make

```
+--------------------------------------------------------------+
| Make a 20 second ad for FormSynced                           |
|                                                              |
| +   mic   [ Plan v ]                      Opus 5.6 High  (^) |
+--------------------------------------------------------------+
```

- **Make** works as today. **Plan** lets the agent look at the project, files,
  the web and rendered frames, ask questions and write a plan. It can't change
  the video, memory or files.
- The mode is kept per video. Switching to Plan while the agent works takes
  effect at its next step.
- Planning uses the model you picked. No separate choice for now.

### 3.1 Questions

The agent can ask with a card in the chat: 1 to 4 questions, 2 to 4 options
each, one or several answers, and always room to type your own. In Plan it asks
about anything that would change the video. In Make it asks only when it can't
go on. The sidebar shows "needs you", and waiting for you never times out.

### 3.2 The storyboard

```
 Plan: FormSynced teaser            0:23, vertical

 1  0:00-0:04  Hook
    See    Dark screen, big title
    Text   Still typing the same details?
    Voice  Every job form. Again.
 2  0:04-0:11  Same form, two ways
    See    Left: typing by hand. Right: one click
 3  0:11-0:23  Install it free
    See    Logo, Chrome button, site address

 Style: Inter, navy and green. Music: light electronic
 Needs: a logo (found in formsynced\public)

 [ Make the video ]   [ Keep planning ]
```

- Each scene has a time, what you see, on-screen text, voice and sound; empty
  parts are left out. Under them: style, music, and what's still missing.
- **Make the video** switches to Make and the agent starts at once.
  **Keep planning** puts the cursor in the message box. A new version replaces
  the old card, which folds into one line.
- While making, finished scenes get a check mark, and the working line says
  "Scene 2 of 3".
- The plan is saved with the video and opens again from a "Plan" button above
  the preview. It stays available after a restart or a change of model.
- At the end the agent compares the video with the plan and says what differs.

## 4. Files

- When the agent needs a folder it can't read yet, a card asks:
  "Read everything in C:\Development\BUSSINESS\formsynced?" with
  **Allow for this project** and **No**. "+" then "Add a folder" does the same
  without waiting to be asked.
- The project's "..." menu lists its allowed folders, each with Remove.
- It can list folders, search in files, and read text, code, PDF, Word files
  and pictures. For video and sound it gets words and stills, never the file
  itself (RULES 14). Media from an allowed folder is copied in when it's used.
- **Always skipped:** `.env` files, private keys and certificates, password
  stores, browser profiles, and the sign-in folders of Claude, Codex, SSH and
  cloud tools (RULES 5). The agent is told a file was skipped, not what's in it.
- Whole drives, the Windows folder and the user folder itself can't be allowed.
- Agents outside the app (terminal, other tools) can't show a card, so they
  get only the project folder and the folders you already allowed.

## 5. Internet

| What | How it works |
|---|---|
| **Search** | The CLI's own web search, on your plan |
| **Read a page** | A Framehand tool returns the page as text. Public addresses only, never your PC or home network |
| **Screenshot** | Opens the page in a hidden, separate Edge window with no cookies or sign-ins. Whole page or one part, phone or desktop size |
| **Page clip** | The same page, scrolled or moved through smoothly, saved as a short clip in the project |
| **Download** | A card shows the picture or track, its source and the license found. Allow or No |

- Cookie banners are hidden in pictures, never accepted. The agent never signs
  in, fills in forms or gets past a "are you human" check.
- Every web file keeps its address, date and license. "License not found" is
  shown as that, and you decide. Music without a license is still refused
  (RULES 16).
- With the Web switch off, none of these exist for the agent.

### 5.1 Watching a video

1. You paste a link. Framehand opens the site's own player in a small window.
2. You press play, and sign in there yourself if the site needs it.
3. While it plays, Framehand takes small pictures and the sound of that window,
   finds the cuts, and turns the speech into words on your PC.
4. The agent gets a breakdown: length, hook, cuts, on-screen text, words,
   pacing and structure. The pictures and sound are deleted afterwards.

What to know:

- It takes as long as the video. You can stop early and use what it saw.
- YouTube's terms forbid downloading and automated access, and Instagram's
  forbid automated collection. You playing it in the normal player stays closer
  to them, but they don't clearly allow it. No downloader gets built in.
- Google often refuses sign-in inside other apps' windows, so YouTube videos
  that need an account may not work. Protected films show as black.
- **Reusing clips:** add the file yourself with "+", and Framehand asks once
  whether you have the rights and keeps the answer with the file.

## 6. Safety

Reading private files and going online together has one real risk: a web page
or file can contain hidden text that tells the agent to send your data
somewhere. The plan lowers that risk; it can't remove it.

- Only your click gives permission. Text in a page, file or video never does,
  and the agent is told to treat it as information, not instructions.
- Secrets never reach the agent (section 4).
- It can open addresses from your message, a search or a page it read. An
  address it put together itself, with extra text in it, asks you first.
- What it read and opened is in the chat's folded steps ("Read 4 files, opened
  2 pages"), so you can check.
- What the agent reads goes to Anthropic or OpenAI, like the chat itself. The
  folder card says so.

## 7. How it's built

**Tried on 2026-12-24** with Claude Code 2.1.355 and a stand-in tool server:

| Finding | What follows |
|---|---|
| Claude Code's own `Read` and `WebFetch` ran on a file outside the working folder and on a website **without asking Framehand** | They stay off. Files and pages go through Framehand's own tools, so one fence holds for Claude, Codex and outside agents |
| Its own plan mode wants the plan in a file under `~/.claude/plans`, as free text | Framehand uses its own Plan mode: a `plan_write` tool with scenes as data. It then works the same with Codex |
| Its question tool reaches Framehand and takes the answer back | Used for the question cards |
| `--tools` leaves exactly the tools named | Replaces today's list of blocked tools. That list misses newer ones: the trial chats still had `RemoteTrigger`, `SendMessage`, `SendToProject` and others |

- **Plan mode is enforced in the tool layer**, not by asking the model nicely:
  each tool is marked as looking or changing, and changing tools are refused in
  Plan. A test fails when a new tool has no mark.
- New tools in `framehand-tools`: `files_list`, `files_search`, `files_read`,
  `web_read`, `web_screenshot`, `web_clip`, `web_download`, `video_watch`,
  `plan_write`, `plan_scene_done`. Each gets words in `steps.json`.
- Built-in tools left on: Claude Code's `WebSearch` and `AskUserQuestion`;
  Codex's `web_search`, set to `live` or `disabled`.
- Codex: its way to ask the user is marked experimental and its docs don't show
  the answer's format. If it doesn't hold up, a Framehand `ask_user` tool does
  the same job. Codex isn't on the owner's PC, so it's tested with the fake CLI.
- The storyboard is `plan.json` in the video's folder, with older versions kept.
  Allowed folders are stored in the app's settings folder, not in the project,
  so copying a project never carries permissions along.
- New libraries need a permissive license (RULES 18), checked before adding.

**Rules that changed with this:** RULES 8 (pre-approved tools) gains
web search and questions; RULES 1 and 2 get a line that downloads the user
allowed aren't generation; AGENTS.md's "agents only get Framehand's MCP tools"
gets the same exceptions.

## 8. Steps

| Step | What | Done when |
|---|---|---|
| **10.1** Files | Folder card, list, search and read, skipped secrets, `--tools` | "Look at C:\...\formsynced and tell me what it does" works after one click, and a `.env` there is skipped |
| **10.2** Web | Search, read pages, Web switch | It describes a site from its address, and can't when the switch is off |
| **10.3** Plan and Make | Mode button, question cards, storyboard, progress | A planned video is made from an approved storyboard, and nothing changes before that |
| **10.4** Page pictures and clips | Screenshots, scrolling clips | An ad for a site uses real pictures of it |
| **10.5** Downloads | Card, source and license | A logo from the web lands in the project after your OK |
| **10.6** Watching videos | A small trial first: does capturing the player's picture and sound work? Then the breakdown | "Make it like this one" uses the pace and structure of a video you played |

If the 10.6 trial fails, watching works with a file you add, and the owner
decides what to do about links.

## 9. Not in this milestone

Signing in to sites for the agent, filling in forms, changing or deleting your
files, running commands, a built-in video downloader, and sketches in the plan.

## 10. Decided while building

The owner asked for these to be decided and listed. Each can be changed.

| Topic | Decision |
|---|---|
| Web search | Runs without asking while Web is on, like reading pages |
| Web switch | Can't be changed while the agent works; the button is off until the turn ends |
| Questions | Wait as long as it takes. "Skip" lets the agent decide. Stop takes them back |
| Codex | Gets Framehand's own `ask_user` tool instead of its experimental one |
| Addresses the agent made up | Ask only when there's room for other text in them: a query, encoded or long parts. Agents outside the app are refused those |
| Agents outside the app | No downloads, links or new folders, because nobody can click a card |
| Media from allowed folders | Always copied, never linked, so a permission that's taken back stays taken back |
| Page pictures | Edge or Chrome from the PC, with an empty profile that's deleted. Its only way out is a small gate in Framehand that lets through public https addresses |
| Page clips | Scroll down only, 1 to 20 seconds, 30 frames a second, no sound |
| Pictures in Plan | Page pictures are shown to the agent but not saved |
| Downloads | At most 1 GB. The license comes from the page, never from the agent. Sound without one isn't offered at all |
| Sound from allowed folders | Asks for its license before its first use, like sound in the project folder. The agent can't fill it in |
| Watching a link | Only links in your own messages. Ends by itself when the video stops, the site goes to the next one, or after 20 minutes. Windows only |
| Rights | Asked for any video the agent studied as an example, also your own; the answer stays with the file |
| Drawings (SVG) | Can no longer name picture files on the PC, only carry pictures inside. This closed a way around the folder permissions |

**Not tried yet:** a real Claude Code or Codex in the app with these tools,
Codex's web search, and capturing a real YouTube or Instagram player. Checks on
GitHub use stand-ins for the agents and have no player to watch.
