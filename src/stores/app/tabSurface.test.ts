import { afterEach, expect, it } from "vitest";
import { useAppStore } from "../appStore";

const initial = useAppStore.getState();
afterEach(() => useAppStore.setState(initial, true));

it.each([true, false])("keeps the Sessions sidebar and selected tab across views (collapsed %s)", (collapsed) => {
  const app = useAppStore.getState();
  app.addTab({ id: "term", type: "terminal", title: "Terminal", closable: true });
  app.setSidebarCollapsed(collapsed);
  app.setActiveSideTab("tools");
  app.addTab({ id: "tunnel", type: "nettools", title: "Tunnel", closable: true });
  app.addTab({ id: "calc", type: "plugin", plugin: { slug: "calculator", kind: "calculator" }, title: "Calc", closable: true });
  app.setActiveTab("tunnel");
  app.addTab({ id: "mail", type: "mail", title: "Inbox", closable: true });
  expect(useAppStore.getState().activeSideTab).toBe("taoffice-mail");
  app.setActiveSideTab("home");
  app.setActiveSideTab("sessions");
  app.applySidebarForActiveTab();
  expect(useAppStore.getState()).toMatchObject({ activeTabId: "term", sidebarCollapsed: collapsed });
  app.setActiveSideTab("tools");
  expect(useAppStore.getState().activeTabId).toBe("tunnel");
  app.removeTab("tunnel");
  expect(useAppStore.getState().activeTabId).toBe("calc");
  app.removeTab("calc");
  expect(useAppStore.getState().activeTabId).toBeNull();
  app.setActiveTab("mail");
  expect(useAppStore.getState().activeSideTab).toBe("taoffice-mail");
});

it("preserves the temporary collapse of a newly opened terminal", () => {
  const app = useAppStore.getState();
  app.addTab({ id: "term", type: "terminal", title: "Terminal", closable: true });
  app.setActiveSideTab("explorer");
  app.setActiveSideTab("sessions");
  expect(useAppStore.getState().sidebarCollapsed).toBe(true);
});
