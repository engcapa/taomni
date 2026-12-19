import type { ReactNode } from "react";
import { useT } from "../../../lib/i18n";

export interface BrowserSettingsSectionProps {
  /** Stable section id used for test ids (`browser-settings-section-<id>`). */
  id: "popups" | "links" | "search" | "network" | "data" | "local-html";
  title: string;
  description: string;
  icon: ReactNode;
  /** Whether the section differs from the shipped default (design §3.4). */
  changed?: boolean;
  children: ReactNode;
}

/** One titled block inside Settings → Browser with an optional modified badge. */
export function BrowserSettingsSection({
  id,
  title,
  description,
  icon,
  changed = false,
  children,
}: BrowserSettingsSectionProps) {
  const t = useT();
  return (
    <section
      data-testid={`browser-settings-section-${id}`}
      data-changed={changed || undefined}
      className="mb-4 rounded-md border border-[var(--taomni-divider)] bg-[var(--taomni-panel-bg)] p-3"
    >
      <div className="mb-2 flex items-start gap-2">
        <span className="mt-0.5 shrink-0 text-[var(--taomni-accent)]" aria-hidden="true">{icon}</span>
        <div className="min-w-0 flex-1">
          <h3 className="flex flex-wrap items-center gap-2 text-ui-body font-semibold">
            <span>{title}</span>
            {changed && (
              <span
                data-testid={`browser-settings-modified-${id}`}
                className="rounded border border-[var(--taomni-accent)] px-1.5 py-px text-ui-caption font-normal text-[var(--taomni-accent)]"
              >
                {t("browserSettings.modified")}
              </span>
            )}
          </h3>
          <p className="mt-0.5 text-ui-small text-[var(--taomni-text-muted)]">{description}</p>
        </div>
      </div>
      {children}
    </section>
  );
}
