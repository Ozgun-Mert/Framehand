import { describe, expect, it } from "vitest";
import type { Choice, CliModels, ModelInfo } from "./api";
import { buttonLabel, menuEntries } from "./ModelMenu";

const model = (m: Partial<ModelInfo>): ModelInfo => ({
  cli: "claude", id: "x", name: "X", description: "", more: false, default: false, efforts: [], default_effort: null, ...m,
});
const MODELS: CliModels[] = [
  {
    cli: "claude", label: "Claude Code", installed: true, models: [
      model({ id: "default", name: "Default (recommended)", description: "Use the default model (currently Large 2.1) · fast", default: true, efforts: ["low", "high"] }),
      model({ id: "large", name: "Large 2.1", efforts: ["low", "high"] }),
      model({ id: "small", name: "Small 2.0" }),
      model({ id: "old", name: "Large 1.9", more: true }),
    ],
  },
  { cli: "codex", label: "Codex", installed: false, models: [] },
];
const c = (model: string | null, effort: string | null = null): Choice => ({ cli: "claude", model, effort });
const labels = (choice: Choice) => menuEntries(MODELS, choice, () => {}).flatMap((e) => (typeof e === "object" && "label" in e ? [e.label] : []));

describe("the model menu", () => {
  it("names the button by version and effort", () => {
    expect(buttonLabel(MODELS, c("large", "high"))).toBe("Large 2.1 High");
    expect(buttonLabel(MODELS, c(null))).toBe("Large 2.1");
    expect(buttonLabel(MODELS, c(null, "low"))).toBe("Large 2.1 Low");
    expect(buttonLabel(MODELS, c("small", "high"))).toBe("Small 2.0");
    expect(buttonLabel([], c(null))).toBe("Default");
  });

  it("hides Effort for a model without levels", () => {
    expect(labels(c("large"))).toContain("Effort");
    expect(labels(c("small"))).not.toContain("Effort");
    expect(labels(c("small"))).toEqual(["Default (recommended)", "Large 2.1", "Small 2.0", "More models"]);
  });

  it("numbers the models and says how to install a missing CLI", () => {
    const e = menuEntries(MODELS, c("small"), () => {});
    expect(e.flatMap((x) => (typeof x === "object" && "label" in x && x.hint ? [x.hint] : []))).toEqual(["1", "2", "3"]);
    expect(e.some((x) => typeof x === "object" && "text" in x && x.text.startsWith("Codex isn't installed"))).toBe(true);
  });

  it("drops an effort the new model doesn't have", () => {
    let got: Choice | null = null;
    const pick = (name: string) => {
      for (const e of menuEntries(MODELS, c("large", "high"), (x) => { got = x; })) if (typeof e === "object" && "label" in e && e.label === name) e.onPick?.();
      return got;
    };
    expect(pick("Small 2.0")).toEqual(c("small", null));
    expect(pick("Default (recommended)")).toEqual(c(null, "high"));
  });
});
