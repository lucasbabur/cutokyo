import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { BootScreen, SLOW_START_MS } from "./BootScreen.js";

describe("BootScreen", () => {
  afterEach(() => vi.useRealTimers());

  it("explains a long start only once it is long", () => {
    vi.useFakeTimers();
    render(<BootScreen />);
    expect(screen.queryByText("Opening your history")).not.toBeNull();
    expect(screen.queryByText(/several minutes/u)).toBeNull();
    act(() => vi.advanceTimersByTime(SLOW_START_MS));
    expect(screen.queryByText(/several minutes/u)).not.toBeNull();
  });
});
