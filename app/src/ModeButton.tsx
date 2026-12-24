// Plan or Make, at the bottom left of the message box (plan M10 3). Shift+Tab
// switches it there, as in Claude Code.
import { ChevronDown, Clapperboard, ClipboardList } from "lucide-react";
import { under, useMenu } from "./ui/Menu";

export default function ModeButton({ plan, set }: { plan: boolean; set: (plan: boolean) => void }) {
  const menu = useMenu();
  return (
    <>
      <button className={"quiet mode" + (plan ? " on" : "")} aria-haspopup="menu" title="Plan or Make (Shift+Tab)"
        onClick={(e) => menu.open(under(e.currentTarget, { up: true }), [
          { label: "Make", note: "The agent edits the video right away", icon: <Clapperboard size={15} />, checked: !plan, onPick: () => set(false) },
          { label: "Plan", note: "It asks and shows a storyboard first. Nothing changes until you approve it", icon: <ClipboardList size={15} />, checked: plan, onPick: () => set(true) },
        ], 290)}>
        {plan ? <ClipboardList size={15} /> : <Clapperboard size={15} />} <span>{plan ? "Plan" : "Make"}</span> <ChevronDown size={13} />
      </button>
      {menu.node}
    </>
  );
}
