import { act, waitFor } from "@testing-library/react";
import { describe, expect, test } from "vitest";
import type { LauncherValues } from "@/lib/settings";
import { fails, type Commands } from "@/test/backend";
import { renderHookWith } from "@/test/render";
import { useSettingsForm } from "./use-settings-form";

const STORED: LauncherValues = {
  memory: {
    launcherMb: 6144,
    customMb: null,
    minMb: 2048,
    maxMb: 16384,
    stepMb: 512,
  },
  jvm: {
    java: { kind: "launcher", java: null, problem: null },
    extraFlags: "",
    extraFlagsOn: false,
    environment: "",
    environmentOn: false,
  },
  hooks: {
    preLaunch: "",
    preLaunchOn: false,
    wrapper: "",
    wrapperOn: false,
    postExit: "",
    postExitOn: false,
  },
  windowSize: null,
  windowSizeOn: false,
  fullscreen: false,
  whilePlaying: "open",
  backAfterGame: false,
  backupsOnExit: false,
  backupsKept: { count: 5, min: 1, max: 20 },
  discordPresence: true,
  discordShowsModpack: true,
  discordShowsServer: true,
  parallelDownloads: { count: 8, min: 1, max: 16 },
  startPage: "lastOpened",
  serversShown: true,
  savesShown: true,
  screenshotsShown: true,
  schematicsShown: true,
  createringtonPacksShown: true,
  curseforgeShown: true,
  modrinthShown: true,
  defaultSite: "curseforge",
  updateReleases: "release",
  contentUpdatesOnStart: true,
  launcherUpdates: "ask",
  releaseNotesShown: true,
  finishedNotifications: true,
  updateNotifications: true,
  crashNotifications: true,
  failureNotifications: true,
  desktopNotifications: true,
  systemWindowFrame: false,
  verboseLogging: false,
  aiClients: false,
  aiClientLogs: "off",
  aiClientInstances: "ask",
  interfaceScale: { percent: 100, min: 75, max: 150, step: 5 },
  reduceMotion: "system",
  theme: "dark",
  language: "en",
};

const VERBOSE: LauncherValues = { ...STORED, verboseLogging: true };

const UNREADABLE = {
  kind: "settings-unreadable",
  message: "Could not read the stored settings.",
};

function start(commands: Commands = {}) {
  return renderHookWith(() => useSettingsForm(), {
    launcher_settings_get: STORED,
    curseforge_key_status: "none",
    ...commands,
  });
}

async function read(commands: Commands = {}) {
  const hook = start(commands);
  await waitFor(() => expect(hook.result.current.draft.values).not.toBeNull());
  return hook;
}

async function saved(hook: Awaited<ReturnType<typeof read>>) {
  act(() => hook.result.current.draft.save());
  await waitFor(() => expect(hook.result.current.draft.saving).toBe(false));
}

describe("useSettingsForm", () => {
  test("has the form once the settings and the state of the key are read, in the shape the rows edit", async () => {
    const { result } = start({ curseforge_key_status: "set" });

    expect(result.current.draft.values).toBeNull();
    await waitFor(() => expect(result.current.draft.values).not.toBeNull());

    expect(result.current.stored).toEqual(STORED);
    expect(result.current.keyStatus).toBe("set");
    expect(result.current.draft.values).toMatchObject({
      memoryMb: 6144,
      java: null,
      backupsKept: 5,
      parallelDownloads: 8,
      interfaceScale: 100,
      curseforgeKey: null,
    });
  });

  test("counts a key whose state cannot be read as no key, so the form still opens", async () => {
    const { result } = await read({
      curseforge_key_status: fails({ kind: "keyring", message: "Locked." }),
    });

    expect(result.current.keyStatus).toBe("none");
    expect(result.current.draft.values?.curseforgeKey).toBe("");
    expect(result.current.failed).toBe(false);
  });

  test("says that the settings could not be read and with what, and reads them again on retry", async () => {
    const { result, backend } = start({
      launcher_settings_get: fails(UNREADABLE),
    });

    await waitFor(() => expect(result.current.failed).toBe(true));
    expect(result.current.error).toEqual(UNREADABLE);
    expect(result.current.draft.values).toBeNull();

    backend.answer("launcher_settings_get", STORED);
    act(() => result.current.retry());

    await waitFor(() => expect(result.current.stored).toEqual(STORED));
    expect(result.current.failed).toBe(false);
  });

  test("stores a typed key without the spaces around it, then the other changes, and follows what Rust answers", async () => {
    const hook = await read({
      curseforge_key_set: "set",
      launcher_settings_save: VERBOSE,
    });
    const { result, backend } = hook;
    act(() =>
      result.current.draft.change({
        curseforgeKey: "  $2a$10$key  ",
        verboseLogging: true,
      }),
    );

    await saved(hook);

    expect(backend.argsOf("curseforge_key_set")).toEqual([
      { key: "$2a$10$key" },
    ]);
    expect(backend.argsOf("launcher_settings_save")).toEqual([
      { change: { verboseLogging: true } },
    ]);
    expect(result.current.keyStatus).toBe("set");
    expect(result.current.stored).toEqual(VERBOSE);
    expect(result.current.draft.changed).toBe(false);
    expect(result.current.draft.values?.curseforgeKey).toBeNull();
  });

  test("clears the key when the typed one is empty, and saves no settings for it", async () => {
    const hook = await read({
      curseforge_key_status: "set",
      curseforge_key_clear: "none",
    });
    const { result, backend } = hook;
    act(() => result.current.draft.change({ curseforgeKey: "   " }));

    await saved(hook);

    expect(backend.argsOf("curseforge_key_clear")).toHaveLength(1);
    expect(backend.argsOf("launcher_settings_save")).toEqual([]);
    expect(result.current.keyStatus).toBe("none");
    expect(result.current.draft.values?.curseforgeKey).toBe("");
  });

  test("a refused key says why on its own row and holds the other changes back", async () => {
    const hook = await read({
      curseforge_key_set: fails({
        kind: "key-refused",
        message: "CurseForge refused the key.",
      }),
    });
    const { result, backend } = hook;
    act(() =>
      result.current.draft.change({ curseforgeKey: "wrong", theme: "light" }),
    );

    await saved(hook);

    expect(result.current.draft.refusal).toEqual({
      field: "curseforgeKey",
      message: "CurseForge refused the key.",
    });
    expect(backend.argsOf("launcher_settings_save")).toEqual([]);
    expect(result.current.draft.changed).toBe(true);
    expect(result.current.draft.values?.theme).toBe("light");
  });

  test("a save refused for hiding every site points at the site switch", async () => {
    const hook = await read({
      launcher_settings_save: fails({
        kind: "sites-hidden",
        message: "One site has to stay shown.",
      }),
    });
    const { result } = hook;
    act(() => result.current.draft.change({ modrinthShown: false }));

    await saved(hook);

    expect(result.current.draft.refusal).toEqual({
      field: "curseforgeShown",
      message: "One site has to stay shown.",
    });
    expect(result.current.stored).toEqual(STORED);
  });

  test("a reset takes the values Rust answers and drops what was being changed", async () => {
    const { result } = await read({ launcher_settings_reset: VERBOSE });
    act(() => result.current.draft.change({ theme: "light" }));
    expect(result.current.draft.changed).toBe(true);

    await act(() => result.current.reset());

    expect(result.current.stored).toEqual(VERBOSE);
    expect(result.current.draft.changed).toBe(false);
    expect(result.current.draft.values).toMatchObject({
      theme: "dark",
      verboseLogging: true,
    });
  });
});
