import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { writeText } from "../../../lib/clipboard";
import { FeishuChallenge } from "./FeishuChallenge";

vi.mock("../../../lib/clipboard", () => ({ writeText: vi.fn(async () => {}) }));
afterEach(cleanup);

it("encodes the exact current link locally and limits opening and copying to Feishu", async () => {
  const open = vi.fn();
  const renderCode = (url: string) => <FeishuChallenge key={url} url={url} open={open} />;
  const view = render(renderCode("https://open.feishu.cn/page/cli?foo=sample"));
  const path = (await screen.findByRole("img")).querySelector("path")!.getAttribute("d");
  const link = "https://accounts.feishu.cn/oauth/v1/device/verify?flow_id=sample";
  view.rerender(renderCode(link));
  expect((await screen.findByRole("img")).querySelector("path")!.getAttribute("d")).not.toEqual(path);
  fireEvent.click(screen.getByTestId("feishu-auth-copy"));
  expect(writeText).toHaveBeenCalledWith(link);
  fireEvent.click(screen.getByTestId("feishu-auth-open"));
  expect(open).toHaveBeenCalledOnce();
  view.rerender(renderCode("https://open.feishu.cn.example.com/page/cli"));
  expect(screen.queryByRole("img")).toBeNull();
  expect(screen.queryByRole("button")).toBeNull();
});
