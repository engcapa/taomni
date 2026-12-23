import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { IdentityRules } from "./BrowserIdentityRouting";

vi.mock("../../stores/browserStore", () => ({
  useBrowserStore: (select: (state: object) => unknown) => select({
    identityDirectory: {
      defaultId: "local",
      identities: [{ id: "local", name: "Default", state: "active" }],
      rules: [],
    },
    identityBinding: { context: { kind: "regular", identityId: "local" } },
  }),
}));

afterEach(cleanup);

it("keeps the actual route label in its native disclosure and opens the editable pattern", () => {
  render(<IdentityRules />);
  const details = screen.getByTestId("browser-route-rules") as HTMLDetailsElement;
  const label = screen.getByTestId("browser-route-rules-label");
  expect(label.parentElement?.tagName).toBe("SUMMARY");
  expect(label.parentElement?.parentElement).toBe(details);
  expect(label).toHaveTextContent(/link routing rules/i);
  expect(details.open).toBe(false);
  fireEvent.click(label);
  expect(details.open).toBe(true);
  expect(screen.getByTestId("browser-route-pattern")).toBeVisible();
  fireEvent.click(label);
  expect(details.open).toBe(false);
});
