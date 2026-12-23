// One menu for Claude and Codex (plan M9 3.6). Every name, version, note and
// effort level comes from the installed CLIs (P5).
import { ChevronDown } from "lucide-react";
import type { Choice, CliModels, ModelInfo } from "./api";
import { useStore } from "./store";
import { Entry, under, useMenu } from "./ui/Menu";

const INSTALL = {
  claude: "Claude Code isn't installed. Install it, sign in to it once in a terminal, then restart Framehand.",
  codex: "Codex isn't installed. Install it, sign in to it once in a terminal, then restart Framehand.",
};

/** "xhigh" as people write it. */
export function effortName(e: string): string {
  return e === "xhigh" ? "Extra high" : e.charAt(0).toUpperCase() + e.slice(1);
}

/** The model a pick means. Without one it's the CLI's default. */
export function chosen(models: CliModels[], c: Choice): ModelInfo | null {
  const list = models.find((m) => m.cli === c.cli)?.models ?? [];
  return (c.model ? list.find((m) => m.id === c.model) : list.find((m) => m.default)) ?? null;
}

/** What the button says, such as "Name 1.2 High". */
export function buttonLabel(models: CliModels[], c: Choice): string {
  const m = chosen(models, c);
  // Claude Code's default says in its note which model it is now.
  const now = m?.default ? /\bcurrently ([^)]+)\)/.exec(m.description)?.[1] : undefined;
  const name = now ?? m?.name ?? c.model ?? "Default";
  const effort = c.effort && (!m || m.efforts.includes(c.effort)) ? c.effort : null;
  return effort ? `${name} ${effortName(effort)}` : name;
}

/** The menu's lines. `pick` gets the new choice. */
export function menuEntries(models: CliModels[], c: Choice, pick: (c: Choice) => void): Entry[] {
  let key = 0;
  const isOn = (m: ModelInfo) => m.cli === c.cli && (c.model ? m.id === c.model : m.default);
  const line = (m: ModelInfo, numbered: boolean): Entry => ({
    label: m.name, note: m.description || undefined, checked: isOn(m),
    hint: numbered && ++key <= 9 ? String(key) : undefined,
    onPick: () => pick({
      cli: m.cli,
      // The CLI's own default is asked for by asking for nothing.
      model: m.cli === "claude" && m.default ? null : m.id,
      effort: c.effort && m.efforts.includes(c.effort) ? c.effort : null,
    }),
  });
  const out: Entry[] = [];
  const more: Entry[] = [];
  for (const cli of models) {
    out.push({ title: cli.cli === "claude" ? "Claude" : "Codex" });
    if (!cli.installed) { out.push({ text: INSTALL[cli.cli] }); continue; }
    if (cli.models.length === 0) out.push({ label: "Default", checked: c.cli === cli.cli, onPick: () => pick({ cli: cli.cli, model: null, effort: null }) });
    out.push(...cli.models.filter((m) => !m.more).map((m) => line(m, true)));
    const rest = cli.models.filter((m) => m.more);
    if (rest.length) more.push({ title: cli.cli === "claude" ? "Claude" : "Codex" }, ...rest.map((m) => line(m, false)));
  }
  const m = chosen(models, c);
  const tail: Entry[] = [];
  if (m && m.efforts.length) {
    tail.push({
      label: "Effort", hint: c.effort ? effortName(c.effort) : "Default",
      sub: [
        { label: "Default", note: m.default_effort ? effortName(m.default_effort) : undefined, checked: !c.effort, onPick: () => pick({ ...c, effort: null }) },
        ...m.efforts.map((e): Entry => ({ label: effortName(e), checked: c.effort === e, onPick: () => pick({ ...c, effort: e }) })),
      ],
    });
  }
  if (more.length) tail.push({ label: "More models", sub: more });
  return tail.length ? [...out, "line", ...tail] : out;
}

export default function ModelMenu({ choice, pick, disabled }: { choice: Choice; pick: (c: Choice) => void; disabled?: boolean }) {
  const models = useStore((s) => s.models);
  const menu = useMenu();
  return (
    <>
      <button className="quiet model" disabled={disabled} aria-haspopup="menu" title={disabled ? "You can change the model when the agent is done" : "Model and effort"}
        onClick={(e) => menu.open(under(e.currentTarget, { up: true, right: true }), menuEntries(models, choice, pick), 320)}>
        <span>{buttonLabel(models, choice)}</span> <ChevronDown size={14} />
      </button>
      {menu.node}
    </>
  );
}
