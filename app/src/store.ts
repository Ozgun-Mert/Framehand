// What every screen shares and what changes while you look elsewhere: the
// sidebar, which videos are working, the model menu, and requests that wait
// for you (plan M9 3.2).
import { useSyncExternalStore } from "react";
import {
  api, ApprovalAsk, Ask, Choice, CliModels, LicenseAsk, onAgentDone, onAgentEvent, onApprovalAsk, onModelsChanged,
  SidebarProject, videoKey, VideoPlan, VideoRef,
} from "./api";
import { plans, renames } from "./chat/steps";

export interface LicenseWait extends LicenseAsk { project: string }

interface State {
  /** null until the first answer. */
  projects: SidebarProject[] | null;
  running: Set<string>;
  models: CliModels[];
  approvals: ApprovalAsk[];
  licenses: LicenseWait[];
  asks: Ask[];
  /** Storyboards by video, oldest first. */
  plans: Record<string, VideoPlan[]>;
  /** The video on screen: it needs no "finished" dot. */
  watching: string | null;
}

let state: State = { projects: null, running: new Set(), models: [], approvals: [], licenses: [], asks: [], plans: {}, watching: null };
const listeners = new Set<() => void>();

function set(change: Partial<State>) {
  state = { ...state, ...change };
  listeners.forEach((l) => l());
}

export function useStore<T>(pick: (s: State) => T): T {
  return useSyncExternalStore((l) => { listeners.add(l); return () => listeners.delete(l); }, () => pick(state));
}

export async function refreshSidebar(): Promise<void> {
  try { set({ projects: await api.sidebar() }); } catch { if (!state.projects) set({ projects: [] }); }
}

async function refreshAsks(): Promise<void> {
  try {
    const asks = await api.asks();
    if (JSON.stringify(asks) !== JSON.stringify(state.asks)) set({ asks });
  } catch { /* next time */ }
}

export async function answerAsk(ask: Ask, answer: unknown) {
  await api.answerAsk(ask.id, answer);
  set({ asks: state.asks.filter((a) => a.id !== ask.id) });
}

export async function loadPlans(v: VideoRef): Promise<void> {
  try { set({ plans: { ...state.plans, [videoKey(v)]: await api.plans(v.project, v.video) } }); } catch { /* no video there */ }
}

async function refreshLicenses(): Promise<void> {
  // Agents ask from their own process, so look while one works.
  const open = new Set([...state.running, ...(state.watching ? [state.watching] : [])].map((k) => k.slice(0, k.lastIndexOf("|"))));
  const all: LicenseWait[] = [];
  for (const project of open) {
    try { all.push(...(await api.licenseAsks(project)).map((a) => ({ ...a, project }))); } catch { /* project is gone */ }
  }
  if (JSON.stringify(all) !== JSON.stringify(state.licenses)) set({ licenses: all });
}

export function setRunning(v: VideoRef, on: boolean) {
  const running = new Set(state.running);
  if (on) running.add(videoKey(v)); else running.delete(videoKey(v));
  set({ running });
}

export function watch(v: VideoRef | null) {
  set({ watching: v ? videoKey(v) : null });
  if (!v) return;
  api.seen(v.project, v.video).then(refreshSidebar).catch(() => {});
  refreshLicenses();
  loadPlans(v);
}

export async function answerApproval(ask: ApprovalAsk, allow: boolean) {
  set({ approvals: state.approvals.filter((a) => a.id !== ask.id) });
  await api.answerApproval(ask.id, allow);
}

export async function answerLicense(ask: LicenseWait, license: string | null) {
  await api.licenseAnswer(ask.project, ask.media, license);
  set({ licenses: state.licenses.filter((a) => a.media !== ask.media || a.project !== ask.project) });
}

/** True while a video waits for the user's answer. */
export function needsYou(s: State, v: VideoRef): boolean {
  const same = (a: { project: string; video: string }) => a.project === v.project && a.video === v.video;
  return s.approvals.some(same) || s.licenses.some(same) || s.asks.some(same);
}

/** The model to start with where nobody picked one yet. */
export function firstChoice(models: CliModels[]): Choice {
  const cli = models.find((m) => m.installed)?.cli ?? "claude";
  return { cli, model: null, effort: null };
}

/** Listen to the backend; called once when the app starts. */
export function connect(): () => void {
  const off = [
    onAgentEvent((v, e) => { if (renames(e)) refreshSidebar(); if (plans(e)) loadPlans(v); }),
    onAgentDone(async (v) => {
      setRunning(v, false);
      // Nothing can wait in a turn that ended.
      const others = (a: VideoRef) => videoKey(a) !== videoKey(v);
      set({ approvals: state.approvals.filter(others), asks: state.asks.filter(others) });
      if (state.watching === videoKey(v) && document.hasFocus()) await api.seen(v.project, v.video).catch(() => {});
      refreshSidebar();
      refreshLicenses();
    }),
    onApprovalAsk((a) => set({ approvals: [...state.approvals, a] })),
    onModelsChanged((models) => set({ models })),
  ];
  api.models().then((models) => set({ models })).catch(() => {});
  api.running().then((list) => set({ running: new Set(list.map(videoKey)) })).catch(() => {});
  refreshSidebar();
  const t = setInterval(() => { if (state.running.size) refreshLicenses(); }, 1500);
  const t2 = setInterval(() => { if (state.running.size) refreshAsks(); }, 600);
  // Folders can change while you're elsewhere; and coming back to a finished
  // video counts as looking at it.
  const focus = () => {
    const w = state.watching;
    if (w) { const i = w.lastIndexOf("|"); api.seen(w.slice(0, i), w.slice(i + 1)).then(refreshSidebar).catch(() => {}); }
    else refreshSidebar();
  };
  window.addEventListener("focus", focus);
  return () => { off.forEach((p) => p.then((f) => f())); clearInterval(t); clearInterval(t2); window.removeEventListener("focus", focus); };
}
