import { emit } from "@tauri-apps/api/event";
import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, test } from "vitest";
import type { ChangeShown, ClientAsk } from "@/lib/ai-clients";
import { renderWith } from "@/test/render";
import { AiClientAsk } from "./ai-client-ask";

const FIRST: ClientAsk = { id: 4, area: "logs", change: null, starts: null };
const SECOND: ClientAsk = { ...FIRST, id: 5 };
const TITLE = "Let an AI client read your logs?";

const PROJECT = { author: "someone", iconUrl: null };
const CHANGE: ChangeShown = {
  instance: "Create Test",
  added: [
    {
      ...PROJECT,
      name: "Supplementaries",
      site: "curseforge",
      fileName: "supplementaries.jar",
      size: 6_000_000,
      neededBy: null,
    },
    {
      ...PROJECT,
      name: "Moonlight Lib",
      site: "curseforge",
      fileName: "moonlight.jar",
      size: 1_000_000,
      neededBy: "Supplementaries",
    },
  ],
  notAdded: [
    {
      ...PROJECT,
      name: "Amendments",
      fileName: "amendments.jar",
      pageUrl: "https://site.example/amendments",
      neededBy: "Supplementaries",
    },
  ],
  updated: [
    {
      ...PROJECT,
      name: "Create",
      from: "create-6.0.4.jar",
      to: "create-6.0.6.jar",
      size: 3_000_000,
    },
  ],
  switchedOff: [{ ...PROJECT, name: "Minimap", fileName: "minimap.jar" }],
  switchedOn: [],
};
const CHANGING: ClientAsk = {
  id: 9,
  area: "instances",
  change: CHANGE,
  starts: null,
};
const STARTING: ClientAsk = {
  id: 12,
  area: "instances",
  change: null,
  starts: "Create Test",
};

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

  test("a change is shown as its plan, group by group, and Allow answers it", async () => {
    const { user, backend } = renderWith(<AiClientAsk />, {
      ai_client_asks: [CHANGING],
      ai_client_ask_answer: null,
    });

    const dialog = await screen.findByRole("dialog", {
      name: "Change the content of Create Test?",
    });
    const groups = within(dialog)
      .getAllByRole("heading", { level: 3 })
      .map((heading) => heading.textContent);
    expect(groups).toEqual(["Add2", "Not added1", "Update1", "Switch off1"]);
    expect(
      within(dialog).getByText("moonlight.jar, for Supplementaries"),
    ).toBeTruthy();
    expect(
      within(dialog).getByText("amendments.jar, manual download"),
    ).toBeTruthy();
    expect(within(dialog).getByText("create-6.0.4.jar")).toBeTruthy();
    expect(within(dialog).getByText("create-6.0.6.jar")).toBeTruthy();
    expect(within(dialog).getByText("Stays in the folder")).toBeTruthy();
    expect(within(dialog).getByText("3 files, 10 MB to download")).toBeTruthy();
    expect(screen.queryByRole("alertdialog")).toBeNull();

    await user.click(within(dialog).getByRole("button", { name: "Allow" }));

    expect(backend.argsOf("ai_client_ask_answer")).toEqual([
      { id: 9, allowed: true },
    ]);
  });

  test("a start of the game names its instance, and Allow answers it", async () => {
    const { user, backend } = renderWith(<AiClientAsk />, {
      ai_client_asks: [STARTING],
      ai_client_ask_answer: null,
    });

    const dialog = await screen.findByRole("alertdialog", {
      name: "Let an AI client start the game?",
    });
    expect(
      within(dialog).getByText("It asks to start Create Test."),
    ).toBeTruthy();

    await user.click(within(dialog).getByRole("button", { name: "Allow" }));

    expect(backend.argsOf("ai_client_ask_answer")).toEqual([
      { id: 12, allowed: true },
    ]);
  });

  test("Cancel and Escape on a change answer that the player does not allow it", async () => {
    const { user, backend } = renderWith(<AiClientAsk />, {
      ai_client_asks: [CHANGING, { ...CHANGING, id: 10 }],
      ai_client_ask_answer: null,
    });

    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(backend.argsOf("ai_client_ask_answer")).toEqual([
      { id: 9, allowed: false },
    ]);

    await tell([{ ...CHANGING, id: 10 }]);
    await user.keyboard("{Escape}");
    await waitFor(() =>
      expect(backend.argsOf("ai_client_ask_answer")).toEqual([
        { id: 9, allowed: false },
        { id: 10, allowed: false },
      ]),
    );
  });
});
