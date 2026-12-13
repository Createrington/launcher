import { emit } from "@tauri-apps/api/event";
import { act, screen, waitFor } from "@testing-library/react";
import { describe, expect, test } from "vitest";
import type { ClientAsk } from "@/lib/ai-clients";
import { renderWith } from "@/test/render";
import { AiClientAsk } from "./ai-client-ask";

const FIRST: ClientAsk = { id: 4, area: "logs" };
const SECOND: ClientAsk = { id: 5, area: "logs" };
const TITLE = "Let an AI client read your logs?";

async function tell(waiting: ClientAsk[]) {
  await act(() => emit("ai-client-asks", waiting));
}

describe("AiClientAsk", () => {
  test("asks nothing while no AI client waits", async () => {
    const { backend } = renderWith(<AiClientAsk />, { ai_client_asks: [] });

    await waitFor(() =>
      expect(backend.argsOf("ai_client_asks")).toHaveLength(1),
    );

    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  test("shows the question that waited before the window opened, and Allow answers it", async () => {
    const { user, backend } = renderWith(<AiClientAsk />, {
      ai_client_asks: [FIRST],
      ai_client_ask_answer: null,
    });

    await user.click(await screen.findByRole("button", { name: "Allow" }));

    expect(screen.getByText(TITLE)).toBeTruthy();
    expect(backend.argsOf("ai_client_ask_answer")).toEqual([
      { id: 4, allowed: true },
    ]);
  });

  test("Cancel answers that the player does not allow it", async () => {
    const { user, backend } = renderWith(<AiClientAsk />, {
      ai_client_asks: [FIRST],
      ai_client_ask_answer: null,
    });

    await user.click(await screen.findByRole("button", { name: "Cancel" }));

    expect(backend.argsOf("ai_client_ask_answer")).toEqual([
      { id: 4, allowed: false },
    ]);
  });

  test("follows the questions as they come and go, the oldest first", async () => {
    const { user, backend } = renderWith(<AiClientAsk />, {
      ai_client_asks: [],
      ai_client_ask_answer: null,
    });
    await waitFor(() =>
      expect(backend.argsOf("ai_client_asks")).toHaveLength(1),
    );

    await tell([FIRST, SECOND]);
    expect(await screen.findByText(TITLE)).toBeTruthy();

    await tell([SECOND]);
    await user.click(screen.getByRole("button", { name: "Allow" }));
    expect(backend.argsOf("ai_client_ask_answer")).toEqual([
      { id: 5, allowed: true },
    ]);

    await tell([]);
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  });
});
