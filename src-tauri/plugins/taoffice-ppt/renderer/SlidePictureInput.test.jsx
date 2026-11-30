import * as React from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

let SlidePictureInput;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ SlidePictureInput } = await import("./SlidePictureInput.jsx"));
  vi.unstubAllGlobals();
});
afterEach(cleanup);

it("sends a chosen file only to the slide revision that opened the chooser", async () => {
  let respond;
  const choosePicture = vi.fn(() => new Promise((resolve) => { respond = resolve; }));
  const change = vi.fn();
  const props = { slide: "slide1.xml", revision: 1, active: true, choosePicture, change, label: (_zh, en) => en };
  const { rerender } = render(<SlidePictureInput {...props} />);
  const button = screen.getByRole("button", { name: "Insert picture…" });
  const file = new File(["test"], "review.png", { type: "image/png" });

  fireEvent.click(button);
  expect(button).toHaveAttribute("aria-busy", "true");
  fireEvent.click(button);
  expect(choosePicture).toHaveBeenCalledOnce();
  await act(async () => respond(null));
  expect(button).toHaveFocus();
  expect(change).not.toHaveBeenCalled();

  fireEvent.click(button);
  rerender(<SlidePictureInput {...props} slide="slide2.xml" revision={2} />);
  await act(async () => respond(file));
  expect(change).not.toHaveBeenCalled();
  fireEvent.click(button);
  await act(async () => respond(file));
  expect(change).toHaveBeenCalledExactlyOnceWith("picture", file);
});
