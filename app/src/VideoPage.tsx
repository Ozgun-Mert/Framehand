// A video: its chat in the middle and the preview at the right (plan M9 3.1).
import { ChevronDown, PanelRight } from "lucide-react";
import { ReactNode, useEffect, useState } from "react";
import { videoMenu } from "./actions";
import { videoKey } from "./api";
import type { Route } from "./App";
import Chat, { useProposals } from "./Chat";
import Preview, { useVideoState } from "./Preview";
import { useStore } from "./store";
import { under, useMenu } from "./ui/Menu";
import { Resizer, useKept, useNarrow } from "./ui/panes";

export default function VideoPage({ project, video, go, opener }: { project: string; video: string; go: (r: Route) => void; opener: ReactNode }) {
  const state = useVideoState(project, video);
  const busy = useStore((s) => s.running.has(videoKey({ project, video })));
  const p = useStore((s) => s.projects)?.find((x) => x.path === project);
  const v = p?.videos.find((x) => x.id === video);
  const proposals = useProposals(project);
  const [pane, setPane] = useKept("framehand.preview", { width: 440, shown: true });
  // On a small window the pane closes by itself and opens over the chat.
  const narrow = useNarrow(1000);
  const [over, setOver] = useState(false);
  useEffect(() => setOver(false), [narrow]);
  const shown = narrow ? over : pane.shown;
  const toggle = () => (narrow ? setOver(!over) : setPane({ ...pane, shown: !pane.shown }));
  const menu = useMenu();
  const name = v?.name ?? state?.name ?? "";

  return (
    <div className={"video-page" + (narrow ? " narrow" : "")}>
      <section className="video-chat">
        <div className="topbar">
          {opener}
          <button className="quiet title" disabled={!p || !v} title={p ? `${name} in ${p.name}` : name}
            onClick={(e) => menu.open(under(e.currentTarget), videoMenu(p!, v!, busy, go, () => go({ page: "new", project })))}>
            <span className="name">{name}</span> <ChevronDown size={14} />
          </button>
          <span className="spacer" />
          {!shown && <button className="icon" title="Show the preview" aria-label="Show the preview" onClick={toggle}><PanelRight size={17} /></button>}
        </div>
        <Chat project={project} video={video} proposals={proposals} />
      </section>
      {shown && (
        <>
          {!narrow && <Resizer label="Preview width" side="right" size={pane.width} min={300} max={900} set={(width) => setPane({ ...pane, width })} />}
          {narrow && <div className="shade clear" onClick={toggle} />}
          <div className="preview-pane" style={narrow ? undefined : { width: pane.width }}>
            <Preview project={project} video={video} state={state} busy={busy} waiting={proposals.list.length} close={toggle}
              edit={() => go({ page: "editor", project, video })} />
          </div>
        </>
      )}
      {menu.node}
    </div>
  );
}
