import { Play } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { slideTransitionKey } from "./presentationTransitions.js";

export function SlideTransitions({ slide, draft, editable, canPreview, onPreview, label }) {
  const key = slideTransitionKey(slide.path);
  const effect = draft.edits.get(key) ?? slide.transition;
  const supported = effect !== "other";
  return <div className="taoffice-ppt-transition-controls">
    <select className="taomni-input" aria-label={label("切换效果", "Transition effect")}
      data-testid="taoffice-ppt-transition-effect" data-effect={effect} disabled={!editable || !supported} value={effect}
      onChange={(event) => draft.edit(key, event.currentTarget.value, slide.transition)}>
      <option value="none">{label("无", "None")}</option>
      <option value="fade">{label("淡入淡出", "Fade")}</option>
      <option value="push">{label("推入", "Push")}</option>
      {!supported && <option value="other">{label("保留原有切换效果", "Keep original transition")}</option>}
    </select>
    <Button data-testid="taoffice-ppt-transition-preview" disabled={!canPreview || !supported || effect === "none"}
      onClick={() => onPreview(effect)}>
      <Play size={14} aria-hidden="true" />{label("预览切换", "Preview transition")}
    </Button>
  </div>;
}
