import { act, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { absent, add, agree, click, endpoint, id, invoke, open, preview, requests, shown } from "./sessionDirectoryFixture";
import { setLocale } from "../../../lib/i18n";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";

async function twoPages() {
  await open("&dirPageRollback=1");
  click("open");
  await shown("source");
  add(0, "frontend");
  add(3, "api");
  add(4, "docs");
  click("preview");
  expect(await shown("review")).toHaveTextContent("3. Documentation");
  click("agree-3");
  agree();
  await shown("revoke");
  expect(id("history")).toHaveTextContent("decision · 2");
  expect(id("history")).not.toHaveTextContent("One name released");
}

async function manualCheck() {
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(absent("history")).toBeNull();
  expect(absent("revoke")).toBeNull();
  expect(id("open")).toBeDisabled();
  expect(id("refresh")).toHaveFocus();
  expect(requests("startDirectory")).toHaveLength(1);
  click("refresh");
}

it("keeps both released pages when the first withdrawal readback drops the last page", async () => {
  await twoPages();
  click("revoke");
  await manualCheck();
  await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
  expect(id("history")).toHaveTextContent("decision · 2");
  expect(absent("revoke")).toBeNull();
  expect(id("open")).toBeEnabled();
  expect(requests("cancel")).toHaveLength(1);
});

it("checks the approval-specific page count immediately and on subsequent manual refresh", async () => {
  await open("&dirPageOverrun=1&dirPage=1");
  await preview();
  agree();
  await manualCheck();
  await shown("revoke");
  expect(id("history")).toHaveTextContent("decision · 1");
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
  expect(id("history")).toHaveTextContent("decision · 1");
  expect(requests("cancel")).toHaveLength(1);
});

it("pauses polling on a lost page and rejects another inconsistent refresh until the count recovers", async () => {
  await twoPages();
  invoke.mockImplementation(async (name, args) => {
    const value = await invokeOrchestration(name, args);
    if (name === endpoint && args.request.profile?.request?.command.type === "history") {
      (value as { items: { pagesReleased: number }[] }).items[0].pagesReleased = 1;
    }
    return value;
  });
  const notice = await screen.findByTestId("fleet-sessions-dir-notice", {}, { timeout: 8000 });
  expect(notice).toHaveTextContent("Delivery history is unavailable");
  expect(absent("history")).toBeNull();
  expect(absent("revoke")).toBeNull();
  const prior = requests("history").length;
  click("refresh");
  expect(await shown("notice")).toHaveTextContent("Delivery history is unavailable");
  expect(requests("history")).toHaveLength(prior + 1);
  expect(id("open")).toBeDisabled();
  invoke.mockImplementation(invokeOrchestration);
  click("refresh");
  await shown("revoke");
  expect(id("history")).toHaveTextContent("decision · 2");
  expect(requests("cancel")).toHaveLength(0);
  expect(requests("startDirectory")).toHaveLength(1);
});

it("keeps withdrawal available without presenting unverified pages as a usable directory", async () => {
  await open("&dirUnknownPages=1");
  await preview();
  agree();
  await shown("revoke");
  expect(id("history")).toHaveTextContent("You can still withdraw remaining access");
  expect(id("history")).not.toHaveTextContent("The Worker can browse purposes");
  expect(id("history")).not.toHaveTextContent("decision · 0");
  act(() => setLocale("zh-CN"));
  expect(id("history")).toHaveTextContent("仍可撤回本次授权的剩余访问权");
  click("revoke");
  await waitFor(() => expect(absent("revoke")).toBeNull());
  expect(id("history")).toHaveTextContent("无法核对页面记录");
  expect(requests("cancel")).toHaveLength(1);
});

it("does not claim a name was released when a closed receipt lacks its journal", async () => {
  await open("&dirConsumed=1&dirUnknownPages=1");
  await preview();
  agree();
  await waitFor(() => expect(id("history")).toHaveTextContent("The name release could not be verified"));
  expect(id("history")).not.toHaveTextContent("One name released");
  expect(id("history")).not.toHaveTextContent("Dev ·");
  expect(absent("revoke")).toBeNull();
  expect(id("open")).toBeEnabled();
  act(() => setLocale("zh-CN"));
  expect(id("history")).toHaveTextContent("无法核实名称是否已提供");
});
