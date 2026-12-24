//! Tool names, descriptions and input schemas (plan 6.1). Names use
//! underscores: Claude's tool names can't contain dots (M0 spike finding).

use serde_json::{json, Value};

pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// Changes nothing (safe to call any time).
    pub read_only: bool,
}

const TIME: &str =
    "Integer = frames. Strings: \"2.5s\" (seconds), \"75f\" (frames), \"00:00:02:15\" (timecode).";

pub(crate) fn time(desc: &str) -> Value {
    json!({"type": ["integer", "string"], "description": format!("{desc} {TIME}")})
}

pub(crate) fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

pub(crate) fn video() -> Value {
    json!({"type": "string", "description": "Video id (vid_...). See project_overview."})
}

fn style_id() -> Value {
    json!({"type": "string", "description": "Text style id from the style kit (memory_get style_kit). Default: the kit's title or caption style. Prefer this to raw style values."})
}

fn memory_kind() -> Value {
    json!({"type": "string", "enum": ["character", "style_kit", "editing_style", "story", "facts", "recipe"]})
}

fn expect_rev() -> Value {
    json!({"type": "integer", "description": "Revision of the item you last read. If someone changed it since, the call fails and you should read it again."})
}

/// Every tool: editing, and looking around (M10).
pub fn all() -> Vec<ToolSpec> {
    let mut v = editing();
    v.extend(crate::specs_m10::all());
    v
}

fn editing() -> Vec<ToolSpec> {
    let style = json!({"type": "object", "description": "Text style: font, size (px), weight (100-900), color (#rrggbb[aa]), align (left|center|right), max_width (px), background (#rrggbb[aa]), padding (px), line_height."});
    vec![
        ToolSpec {
            name: "project_overview",
            description: "Project name, default format, its videos and a media count. Start here.",
            schema: obj(json!({}), &[]),
            read_only: true,
        },
        ToolSpec {
            name: "video_create",
            description: "Create a new video (one video = one chat). Returns its id.",
            schema: obj(json!({
                "name": {"type": "string"},
                "format": {"type": "string", "enum": ["landscape", "vertical", "square"], "description": "1920x1080, 1080x1920 or 1080x1080 at the project's frame rate. Default: the project format."},
                "fps": {"type": "integer", "minimum": 1, "maximum": 240, "description": "Default: the project's frame rate."}
            }), &["name"]),
            read_only: false,
        },
        ToolSpec {
            name: "video_rename",
            description: "Give a video a short title (2 to 5 words). A name the user picked themselves is kept.",
            schema: obj(json!({"video": video(), "name": {"type": "string"}}), &["video", "name"]),
            read_only: false,
        },
        ToolSpec {
            name: "timeline_summary",
            description: "Compact table of a video's tracks and items with ids, frame ranges and revisions. Read this before editing.",
            schema: obj(json!({"video": video()}), &["video"]),
            read_only: true,
        },
        ToolSpec {
            name: "timeline_get",
            description: "Full JSON of items, by id or by time range. Use for exact properties and keyframes.",
            schema: obj(json!({
                "video": video(),
                "ids": {"type": "array", "items": {"type": "string"}},
                "from": time("Range start."),
                "to": time("Range end.")
            }), &["video"]),
            read_only: true,
        },
        ToolSpec {
            name: "media_list",
            description: "All media in the project: id, kind, duration, size, license, tags. Files in the user's folder are listed by path and used in place; their details are read on first use (media_inspect, clip_add).",
            schema: obj(json!({}), &[]),
            read_only: true,
        },
        ToolSpec {
            name: "media_search",
            description: "Find media by words in its name, tags or description.",
            schema: obj(json!({"query": {"type": "string"}}), &["query"]),
            read_only: true,
        },
        ToolSpec {
            name: "media_import",
            description: "Import a file (video, audio, image or SVG) from the project folder. Files already in media_list need no import.",
            schema: obj(json!({
                "path": {"type": "string", "description": "Path of the file, absolute or inside the project folder."},
                "link": {"type": "boolean"},
                "license": {"type": "string", "description": "e.g. own, CC0, royalty-free: <pack>"},
                "tags": {"type": "array", "items": {"type": "string"}}
            }), &["path"]),
            read_only: false,
        },
        ToolSpec {
            name: "media_inspect",
            description: "Details of one media item: format, duration, silent stretches, and a small contact sheet image of evenly spaced frames. Agents never get raw video.",
            schema: obj(json!({
                "media": {"type": "string"},
                "sheet": {"type": "boolean", "description": "Include the contact sheet image (default true)."}
            }), &["media"]),
            read_only: true,
        },
        ToolSpec {
            name: "clip_add",
            description: "Put media on the timeline. Defaults: first video track (audio media: first audio track, created if needed), after the last item, the whole remaining media length.",
            schema: obj(json!({
                "video": video(),
                "media": {"type": "string"},
                "at": time("Where on the timeline."),
                "track": {"type": "string"},
                "source_start": time("Where in the media to start (media seconds, e.g. \"12.5s\")."),
                "duration": time("Length on the timeline."),
                "fit": {"type": "string", "enum": ["contain", "cover", "stretch", "none"]},
                "volume": {"type": "number", "description": "Linear gain, 1 = unchanged."},
                "insert": {"type": "boolean", "description": "Push later items back instead of overwriting."}
            }), &["video", "media"]),
            read_only: false,
        },
        ToolSpec {
            name: "text_add",
            description: "Add a title or text. Position is the offset of the text's centre from the frame centre in pixels ([0, 300] = lower middle).",
            schema: obj(json!({
                "video": video(),
                "text": {"type": "string"},
                "at": time("Start."),
                "duration": time("Length."),
                "track": {"type": "string", "description": "Default: a 'Titles' track on top (created if needed)."},
                "style_id": style_id(),
                "style": style,
                "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                "fade": time("Fade in and out length (default none).")
            }), &["video", "text", "at", "duration"]),
            read_only: false,
        },
        ToolSpec {
            name: "shape_add",
            description: "Add a rectangle or ellipse (bars, boxes, highlights).",
            schema: obj(json!({
                "video": video(),
                "kind": {"type": "string", "enum": ["rect", "ellipse"]},
                "width": {"type": "number"}, "height": {"type": "number"},
                "radius": {"type": "number", "description": "Corner radius (rect)."},
                "fill": {"type": "string"}, "stroke": {"type": "string"}, "stroke_width": {"type": "number"},
                "at": time("Start."), "duration": time("Length."),
                "track": {"type": "string"},
                "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}
            }), &["video", "kind", "width", "height", "at", "duration"]),
            read_only: false,
        },
        ToolSpec {
            name: "svg_add",
            description: "Add vector art: inline SVG markup or an imported .svg media id. Code-drawn characters and graphics.",
            schema: obj(json!({
                "video": video(),
                "svg": {"type": "string", "description": "SVG markup."},
                "media": {"type": "string", "description": "Or an imported SVG media id."},
                "at": time("Start."), "duration": time("Length."),
                "track": {"type": "string"},
                "scale": {"type": "number"},
                "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}
            }), &["video", "at", "duration"]),
            read_only: false,
        },
        ToolSpec {
            name: "captions_add",
            description: "Add captions: one text item per segment on a 'Captions' track, in a readable default style (bold, white on a dark box, lower part of the frame). Segment times are timeline times.",
            schema: obj(json!({
                "video": video(),
                "segments": {"type": "array", "items": {"type": "object", "properties": {
                    "text": {"type": "string"}, "start": time("Start."), "end": time("End.")
                }, "required": ["text", "start", "end"]}},
                "style_id": style_id(),
                "style": style,
                "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}
            }), &["video", "segments"]),
            read_only: false,
        },
        ToolSpec {
            name: "item_move",
            description: "Move an item to a new start (and optionally another track), overwriting what is there.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}, "at": time("New start."), "track": {"type": "string"}, "expect_rev": expect_rev()}), &["video", "id", "at"]),
            read_only: false,
        },
        ToolSpec {
            name: "item_trim",
            description: "Move an item's start or end by delta frames (positive = later). ripple shifts later items on the track.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}, "edge": {"type": "string", "enum": ["start", "end"]}, "delta": time("Change (may be negative, e.g. \"-0.5s\")."), "ripple": {"type": "boolean"}, "expect_rev": expect_rev()}), &["video", "id", "edge", "delta"]),
            read_only: false,
        },
        ToolSpec {
            name: "item_split",
            description: "Cut an item in two at a timeline time. Returns the new right-hand id.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}, "at": time("Cut point."), "expect_rev": expect_rev()}), &["video", "id", "at"]),
            read_only: false,
        },
        ToolSpec {
            name: "item_delete",
            description: "Remove an item. ripple closes the gap.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}, "ripple": {"type": "boolean"}, "expect_rev": expect_rev()}), &["video", "id"]),
            read_only: false,
        },
        ToolSpec {
            name: "prop_set",
            description: "Set any property by JSON pointer, e.g. /transform/opacity, /transform/position, /style/color, /text, /volume, /fit.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}, "path": {"type": "string"}, "value": {}, "expect_rev": expect_rev()}), &["video", "id", "path", "value"]),
            read_only: false,
        },
        ToolSpec {
            name: "effect_add",
            description: "Add colour or an effect to a media clip or adjustment item. effect: {\"type\": \"color\", exposure (stops), contrast (-1..1), saturation (0..2, 1 = as is), temperature (-1..1), tint (-1..1)} | {\"type\": \"lut\", \"file\": \"name.cube\", strength} | {\"type\": \"blur\", \"radius\": px} | {\"type\": \"vignette\", \"amount\": 0..1}. Numbers can be keyframed later at /effects/<i>/<name>.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}, "effect": {"type": "object"}, "index": {"type": "integer", "description": "Position in the stack (default: last)."}, "expect_rev": expect_rev()}), &["video", "id", "effect"]),
            read_only: false,
        },
        ToolSpec {
            name: "effect_remove",
            description: "Remove effect number `index` (from 0) from an item.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}, "index": {"type": "integer"}, "expect_rev": expect_rev()}), &["video", "id", "index"]),
            read_only: false,
        },
        ToolSpec {
            name: "adjustment_add",
            description: "Add an adjustment item: its effects apply to the picture of every track below it, for its time span. Goes on a new top track unless `track` is given.",
            schema: obj(json!({"video": video(), "at": time("Start."), "duration": time("Length."), "effects": {"type": "array", "items": {"type": "object"}}, "track": {"type": "string"}}), &["video", "at", "duration"]),
            read_only: false,
        },
        ToolSpec {
            name: "footage_search",
            description: "Find where words are said in the project's clips (whisper transcripts), e.g. to pick B-roll. Quotes search an exact phrase. Returns media ids with times.",
            schema: obj(json!({
                "query": {"type": "string"},
                "transcribe": {"type": "boolean", "description": "Transcribe clips that have no transcript yet first (slow)."},
                "limit": {"type": "integer"}
            }), &["query"]),
            read_only: true,
        },
        ToolSpec {
            name: "reframe_vertical",
            description: "Make a vertical 1080x1920 copy of a wide video whose footage follows the person on screen (for Shorts, Reels, TikTok). The original stays as it is.",
            schema: obj(json!({"video": video(), "name": {"type": "string"}}), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "generation_import",
            description: "Download a clip, picture or sound you generated with a connected service (Higgsfield) into the project's media, with its prompt and model recorded. Use the result's https address.",
            schema: obj(json!({
                "url": {"type": "string", "description": "https address of the generated file."},
                "prompt": {"type": "string"},
                "model": {"type": "string", "description": "The service's model name."},
                "source": {"type": "string", "description": "Service name, default higgsfield."},
                "job": {"type": "string", "description": "The service's id for the generation."},
                "characters": {"type": "array", "items": {"type": "string"}, "description": "Character ids from memory that appear in it."},
                "name": {"type": "string"},
                "tags": {"type": "array", "items": {"type": "string"}}
            }), &["url", "prompt", "model"]),
            read_only: false,
        },
        ToolSpec {
            name: "lut_import",
            description: "Copy a 3D LUT (.cube) into the project's luts/ folder for lut effects.",
            schema: obj(json!({"path": {"type": "string"}}), &["path"]),
            read_only: false,
        },
        ToolSpec {
            name: "track_set",
            description: "Change a track: name, muted, hidden, locked, volume (mixer fader, linear gain 0..4, 1 = as is).",
            schema: obj(json!({"video": video(), "track": {"type": "string"}, "name": {"type": "string"}, "muted": {"type": "boolean"}, "hidden": {"type": "boolean"}, "locked": {"type": "boolean"}, "volume": {"type": "number"}}), &["video", "track"]),
            read_only: false,
        },
        ToolSpec {
            name: "export_presets",
            description: "List the export presets for render_export.",
            schema: obj(json!({}), &[]),
            read_only: true,
        },
        ToolSpec {
            name: "export_otio",
            description: "Write the video as OpenTimelineIO (.otio) for DaVinci Resolve, Premiere or other editors. Media clips keep their files; titles and graphics become placeholders.",
            schema: obj(json!({"video": video()}), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "media_proxy",
            description: "Make a low-resolution copy of a video for smooth playback in the editor (exports still use the original). Runs as a job unless wait is true.",
            schema: obj(json!({"media": {"type": "string"}, "height": {"type": "integer", "description": "Pixels tall (default 540)."}, "wait": {"type": "boolean"}}), &["media"]),
            read_only: false,
        },
        ToolSpec {
            name: "template_list",
            description: "List templates: built-in title card, lower third and vertical hook, plus ones saved in this project.",
            schema: obj(json!({}), &[]),
            read_only: true,
        },
        ToolSpec {
            name: "template_save",
            description: "Save a video's graphics and titles (its video tracks) as a template for other videos.",
            schema: obj(json!({"video": video(), "name": {"type": "string"}, "description": {"type": "string"}}), &["video", "name"]),
            read_only: false,
        },
        ToolSpec {
            name: "template_apply",
            description: "Copy a template's tracks onto a video at `at` (new tracks on top). Then change its texts with prop_set.",
            schema: obj(json!({"video": video(), "template": {"type": "string"}, "at": time("Where (default 0).")}), &["video", "template"]),
            read_only: false,
        },
        ToolSpec {
            name: "keyframe_set",
            description: "Add or replace a keyframe on a property (t is relative to the item start). Easing: linear, hold, ease_in, ease_out, ease_in_out.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}, "path": {"type": "string"}, "t": time("Time from the item start."), "value": {}, "easing": {"type": "string"}, "expect_rev": expect_rev()}), &["video", "id", "path", "t", "value"]),
            read_only: false,
        },
        ToolSpec {
            name: "transition_add",
            description: "Add a transition at the cut after item `left` (dissolve or dip_to_black).",
            schema: obj(json!({"video": video(), "left": {"type": "string"}, "kind": {"type": "string", "enum": ["dissolve", "dip_to_black"]}, "duration": time("Length.")}), &["video", "left", "duration"]),
            read_only: false,
        },
        ToolSpec {
            name: "cut_remove_silences",
            description: "Cut silent stretches out of a clip and close the gaps (ripple). Good first pass on talking-head footage.",
            schema: obj(json!({
                "video": video(), "id": {"type": "string"},
                "min_silence": {"type": "number", "description": "Seconds of silence to cut (default 0.6)."},
                "threshold_db": {"type": "number", "description": "Below this level counts as silence (default -35)."},
                "keep": {"type": "number", "description": "Seconds of pause to keep at each cut (default 0.15)."}
            }), &["video", "id"]),
            read_only: false,
        },
        ToolSpec {
            name: "format_reframe",
            description: "Change the video's frame shape (9:16 vertical short, 16:9, 1:1, 4:5). Media clips switch to fit=cover so the frame stays filled.",
            schema: obj(json!({"video": video(), "aspect": {"type": "string", "enum": ["9:16", "16:9", "1:1", "4:5"]}}), &["video", "aspect"]),
            read_only: false,
        },
        ToolSpec {
            name: "edit",
            description: "Apply raw edit commands as one undo step (power tool). Commands: add_track, set_track, place, move, trim, split, delete, set_prop, set_keyframe, add_transition, add_marker, rename, set_format. See timeline_get for item JSON.",
            schema: obj(json!({
                "video": video(),
                "commands": {"type": "array", "items": {"type": "object"}},
                "expect": {"type": "object", "description": "Item id -> revision you read.", "additionalProperties": {"type": "integer"}},
                "label": {"type": "string"}
            }), &["video", "commands"]),
            read_only: false,
        },
        ToolSpec {
            name: "undo",
            description: "Undo the last change to a video.",
            schema: obj(json!({"video": video()}), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "redo",
            description: "Redo the last undone change.",
            schema: obj(json!({"video": video()}), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "checkpoint_list",
            description: "List a video's checkpoints (newest last) with their ids and revisions.",
            schema: obj(json!({"video": video()}), &["video"]),
            read_only: true,
        },
        ToolSpec {
            name: "checkpoint_restore",
            description: "Put a video back to a checkpoint. The current state is checkpointed first, so a restore can itself be restored. Every item counts as changed.",
            schema: obj(json!({"video": video(), "id": {"type": "string", "description": "Checkpoint id (cp_...)."}}), &["video", "id"]),
            read_only: false,
        },
        ToolSpec {
            name: "checkpoint",
            description: "Save a named snapshot of the timeline (for example at the end of your turn).",
            schema: obj(json!({"video": video(), "label": {"type": "string"}}), &["video", "label"]),
            read_only: false,
        },
        ToolSpec {
            name: "memory_get",
            description: "Project memory: with no kind, a summary with ids (characters, style kit, recipes...). With kind (and id), the full JSON. Reads the version the video is pinned to when video is given.",
            schema: obj(json!({"kind": memory_kind(), "id": {"type": "string"}, "video": video(), "version": {"type": "string", "description": "e.g. v3"}}), &[]),
            read_only: true,
        },
        ToolSpec {
            name: "memory_propose_update",
            description: "Propose a change to project memory (a character, the style kit, a recipe...). The user accepts it in Framehand unless they turned on auto-approve. Use when the user wants a change kept for future videos; for a one-off, just edit this video. value: the whole new entry (null removes a character or recipe).",
            schema: obj(json!({"kind": memory_kind(), "id": {"type": "string", "description": "Character or recipe id (lower case, e.g. mira)."}, "value": {}, "reason": {"type": "string"}}), &["kind", "value", "reason"]),
            read_only: false,
        },
        ToolSpec {
            name: "memory_pin",
            description: "Move a video to another memory version (default: the latest), e.g. after an accepted memory change it should use.",
            schema: obj(json!({"video": video(), "version": {"type": "string", "description": "\"latest\" or v3."}}), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "character_place",
            description: "Put a code-drawn character (SVG rig from memory) on screen in a pose. Same parts every time, so it always looks the same.",
            schema: obj(json!({
                "video": video(), "character": {"type": "string"}, "pose": {"type": "string", "description": "Default: the rig's default pose."},
                "at": time("Start."), "duration": time("Length."),
                "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                "scale": {"type": "number"}, "track": {"type": "string"}
            }), &["video", "character", "at", "duration"]),
            read_only: false,
        },
        ToolSpec {
            name: "character_lipsync",
            description: "Make a character item's mouth move with an audio clip (needs mouth shapes closed and open in the rig).",
            schema: obj(json!({"video": video(), "id": {"type": "string", "description": "The character item (chr_...)."}, "audio": {"type": "string", "description": "The audio or video clip (clip_...)."}, "expect_rev": expect_rev()}), &["video", "id", "audio"]),
            read_only: false,
        },
        ToolSpec {
            name: "voice_tts",
            description: "Speak text with a local voice (Kokoro) onto a 'Voice' track. With character, uses that character's voice from memory; lipsync: true also moves its mouth if it's on screen then.",
            schema: obj(json!({
                "video": video(), "text": {"type": "string"}, "at": time("Start (default: the end of the video)."),
                "character": {"type": "string"}, "voice": {"type": "string", "description": "Kokoro voice, e.g. af_heart (when no character)."},
                "speed": {"type": "number"}, "lipsync": {"type": "boolean"}
            }), &["video", "text"]),
            read_only: false,
        },
        ToolSpec {
            name: "recipe_apply",
            description: "Start a video from a recipe in memory: sets its format and returns the steps to follow.",
            schema: obj(json!({"video": video(), "id": {"type": "string"}}), &["video", "id"]),
            read_only: false,
        },
        ToolSpec {
            name: "music_add",
            description: "Add licensed music from the project (media tagged music, picked by mood tag) under the whole video, looped to length, ducked under speech by default.",
            schema: obj(json!({
                "video": video(), "media": {"type": "string"}, "mood": {"type": "string"},
                "at": time("Start (default 0)."), "duration": time("Length (default: to the end)."),
                "volume": {"type": "number", "description": "Linear gain (default 0.5, about -6 dB)."},
                "duck": {"type": "boolean"}
            }), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "audio_duck",
            description: "Lower the music wherever other tracks have sound (speech, effects). Run again after changing the edit.",
            schema: obj(json!({"video": video(), "track": {"type": "string", "description": "Music track (default: the one named Music)."}, "volume": {"type": "number"}, "ducked_volume": {"type": "number", "description": "Linear gain under speech (default 0.125, about -18 dB)."}}), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "media_transcribe",
            description: "Speech-to-text (whisper, on this computer) of a media item, with times in media seconds. Use for cut decisions. The first use downloads the speech model (about 150 MB).",
            schema: obj(json!({"media": {"type": "string"}, "language": {"type": "string", "description": "e.g. en, de, tr (default: detect)."}}), &["media"]),
            read_only: true,
        },
        ToolSpec {
            name: "captions_generate",
            description: "Transcribe what the video says (whisper) and add timed captions in the kit's caption style. The first use downloads the speech model (about 150 MB).",
            schema: obj(json!({"video": video(), "language": {"type": "string"}, "style_id": style_id(), "style": style.clone(), "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}}), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "deep_check_run",
            description: "Visual check: renders a few key frames plus each on-screen character's reference, and lists the style kit, for you to compare. Costs image tokens: use only when the user turned deep check on or asks.",
            schema: obj(json!({"video": video(), "count": {"type": "integer", "description": "Frames, 1 to 6 (default 4)."}}), &["video"]),
            read_only: true,
        },
        ToolSpec {
            name: "render_frames",
            description: "Render frames of the video as small images, to check your edit visually. Costs tokens: ask for few, small frames.",
            schema: obj(json!({
                "video": video(),
                "times": {"type": "array", "items": {"type": ["integer", "string"]}, "maxItems": 6, "description": format!("Up to 6 times. {TIME}")},
                "width": {"type": "integer", "description": "Pixels wide (default 480, max 1280)."}
            }), &["video", "times"]),
            read_only: true,
        },
        ToolSpec {
            name: "render_contact_sheet",
            description: "One image with a grid of evenly spaced frames from the video (default whole video, 4x3).",
            schema: obj(json!({
                "video": video(), "from": time("Start."), "to": time("End."),
                "cols": {"type": "integer"}, "rows": {"type": "integer"},
                "width": {"type": "integer", "description": "Tile width in pixels (default 240)."}
            }), &["video"]),
            read_only: true,
        },
        ToolSpec {
            name: "validate_run",
            description: "Rule checks: black gaps, missing media, clips past their media, text outside the safe area or off the style kit (fonts, colours), characters and poses missing from memory, letterboxing. With audio: true also measures loudness and peaks of the mix (takes a few seconds). Run before you finish.",
            schema: obj(json!({"video": video(), "audio": {"type": "boolean"}}), &["video"]),
            read_only: true,
        },
        ToolSpec {
            name: "render_export",
            description: "Export the video to a file in videos/<id>/renders/. Runs as a background job; returns a job id unless wait is true.",
            schema: obj(json!({
                "video": video(),
                "preset": {"type": "string", "enum": ["youtube_1080p", "youtube_4k", "youtube_shorts", "tiktok", "instagram_reels", "instagram_feed", "instagram_story", "shorts", "web_720p", "h265", "prores", "h264", "lossless"], "description": "Default h264 at the video's own size. Platform presets set the size and bring the sound to -14 LUFS; export_presets lists their length limits."},
                "loudness": {"description": "LUFS to bring the sound to (-40 to -5), or false to keep the mix as it is. Default: the preset's."},
                "hardware": {"type": "string", "enum": ["auto", "cpu", "nvenc", "amf", "qsv"], "description": "H.264/H.265 encoder: a graphics card's (NVIDIA, AMD, Intel) or the CPU. Default auto: the first card encoder that works here, else the CPU."},
                "wait": {"type": "boolean"}
            }), &["video"]),
            read_only: false,
        },
        ToolSpec {
            name: "jobs_status",
            description: "Status of a background job (or all jobs).",
            schema: obj(json!({"id": {"type": "string"}}), &[]),
            read_only: true,
        },
    ]
}

/// Guidance sent to MCP clients at connection (plan 6.2, short version).
pub const INSTRUCTIONS: &str = "Framehand is a video editor you drive with tools. Workflow: \
1) project_overview (it lists the project memory: characters, style kit, recipes), then timeline_summary for the video you work on. Use memory ids (style_id, character ids, recipes) rather than raw colours and fonts, so videos stay consistent. If the user overrides memory, do it for this video and ask whether to keep it (memory_propose_update). \
2) Inspect media with media_inspect (contact sheets, silences); you never get raw video. \
3) Plan the edit briefly, then use the tools; each write tool is one undo step. \
4) Refer to items by id; pass expect_rev when changing something you read earlier. If a call says the item changed since you read it, read it again. \
5) Times: integers are frames; strings like \"2.5s\" are seconds. \
6) Check your work with render_frames or render_contact_sheet (small images), then validate_run. \
7) Finish with render_export and checkpoint. Keep tool calls and images few: usage is limited.";
