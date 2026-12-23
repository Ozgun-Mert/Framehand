import { api, Choice, VideoRef } from "../api";
import type { Draft } from "../Composer";
import { setRunning } from "../store";

/** Bring the files into the project, then start the agent's turn. */
export async function sendMessage(at: VideoRef, d: Draft, c: Choice) {
  const files = d.files.length ? await api.attach(at.project, d.files) : [];
  setRunning(at, true);
  try {
    await api.chatSend(at.project, at.video, { ...c, text: d.text, deep_check: d.deep, files });
  } catch (e) { setRunning(at, false); throw e; }
  return files;
}
