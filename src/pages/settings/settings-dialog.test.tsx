import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, test } from "vitest";
import type { Session } from "@/hooks/use-session";
import type { Profile } from "@/lib/auth";
import type { Instance } from "@/lib/instances";
import type {
  LauncherChange,
  LauncherValues,
  Overrides,
  Own,
} from "@/lib/settings";
import {
  SETTINGS,
  type Setting,
  type SettingsSection,
} from "@/lib/settings-search";
import type { LogsUsage, StorageUsage } from "@/lib/storage";
import type { CacheUsage } from "@/lib/troubleshooting";
import { deferred, fails, type Commands } from "@/test/backend";
import { renderWith } from "@/test/render";
import { useSettingsForm } from "./hooks/use-settings-form";
import { SettingsDialog } from "./settings-dialog";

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

const PROFILE: Profile = {
  name: "Steve",
  uuid: "abc",
  skinUrl: null,
  skinTexture: null,
  skinVariant: "classic",
  membership: "member",
  appReachable: true,
  offline: false,
};

const SESSION: Session = {
  view: { status: "signed-in", profile: PROFILE },
  accounts: [],
  adding: false,
  retrying: false,
  restore: () => undefined,
  retryApp: () => undefined,
  signIn: () => undefined,
  cancelSignIn: () => undefined,
  signOut: () => undefined,
  switchTo: () => undefined,
  addAccount: () => undefined,
  cancelAdding: () => undefined,
  refuse: () => undefined,
  worn: () => undefined,
};

const NO_OVERRIDES: Overrides = {
  memory: [],
  java: [],
  flags: [],
  environment: [],
  preLaunch: [],
  wrapper: [],
  postExit: [],
  windowSize: [],
  fullscreen: [],
  backupsOnExit: [],
  backupsKept: [],
};

const PACK: Instance = {
  id: "a1b2",
  name: "All the Mods",
  origin: { source: "createrington", slug: "createrington" },
  createdAt: 0,
  project: null,
};

function own<T>(value: T): Own<T>[] {
  return [{ instance: PACK, value }];
}

const OVERRIDES: Overrides = {
  memory: own(6144),
  java: own({ path: "D:/jdk/bin/javaw.exe", java: null }),
  flags: own("-XX:+UseZGC"),
  environment: own(""),
  preLaunch: own("sync.exe pull"),
  wrapper: own("gamemoderun"),
  postExit: own(""),
  windowSize: own({ width: 1280, height: 720 }),
  fullscreen: own(true),
  backupsOnExit: own(false),
  backupsKept: own(3),
};

const UNREADABLE = {
  kind: "settings-unreadable",
  message: "Could not read the stored settings.",
};

function Settings({
  section = "notifications",
  onOpenOptions = () => undefined,
}: {
  section?: SettingsSection;
  onOpenOptions?: (instance: string) => void;
}) {
  const form = useSettingsForm();
  return (
    <SettingsDialog
      open
      section={section}
      info={null}
      form={form}
      profile={PROFILE}
      session={SESSION}
      playing={false}
      busy={false}
      downloading={false}
      onSectionChange={() => undefined}
      onOpenOptions={onOpenOptions}
      onSignOut={() => undefined}
      onClose={() => undefined}
    />
  );
}

async function renderSettings(commands: Commands = {}) {
  const rendered = renderWith(<Settings />, {
    launcher_settings_get: STORED,
    curseforge_key_status: "none",
    launcher_overrides_get: NO_OVERRIDES,
    ...commands,
  });
  const finished = await screen.findByRole("switch", {
    name: "Finished installs",
  });
  return { ...rendered, finished };
}

const USAGE = {
  storage_usage: {
    instances: [],
    java: 0,
    minecraft: 0,
    loaders: 0,
    cache: 0,
    data: 0,
    total: 0,
    unused: { parts: [], freed: 0 },
  } satisfies StorageUsage,
  logs_usage: { total: 0, old: 0 } satisfies LogsUsage,
  instances_list: [],
  cache_usage: {
    projects: 0,
    webview: 0,
    leftovers: 0,
    previews: 0,
    total: 0,
    webviewClearing: false,
  } satisfies CacheUsage,
};

const AI_CLIENT_CONFIGURATION =
  '{"command":"C:\\\\Program Files\\\\Createrington Launcher\\\\createrington-launcher.exe","args":["--mcp"]}';

function rowsMissing(section: SettingsSection): string[] {
  return Object.values<Setting>(SETTINGS[section])
    .filter(({ id }) => !document.querySelector(`[data-setting="${id}"]`))
    .map(({ id }) => id);
}

function isBarShown(): boolean {
  return (
    screen.getByRole("button", { name: "Save" }).closest("[inert]") === null
  );
}

describe("SettingsDialog", () => {
  test("shows the save bar once a setting changes", async () => {
    const { user, finished } = await renderSettings();
    expect(isBarShown()).toBe(false);

    await user.click(finished);

    expect(finished.getAttribute("aria-checked")).toBe("false");
    expect(isBarShown()).toBe(true);
    expect(screen.getByText("Unsaved changes")).toBeTruthy();
  });

  test("Discard puts the saved value back and hides the bar", async () => {
    const { user, finished, backend } = await renderSettings();
    await user.click(finished);

    await user.click(screen.getByRole("button", { name: "Discard" }));

    expect(finished.getAttribute("aria-checked")).toBe("true");
    expect(isBarShown()).toBe(false);
    expect(backend.argsOf("launcher_settings_save")).toHaveLength(0);
  });

  test("Save sends only the change and hides the bar once it is stored", async () => {
    const saved = deferred<LauncherValues>();
    const { user, finished, backend } = await renderSettings({
      launcher_settings_save: () => saved.promise,
    });
    await user.click(finished);

    await user.click(screen.getByRole("button", { name: "Save" }));

    const [{ change }] = backend.argsOf("launcher_settings_save") as {
      change: LauncherChange;
    }[];
    expect(change).toEqual({ finishedNotifications: false });
    expect(isBarShown()).toBe(true);
    saved.resolve({ ...STORED, finishedNotifications: false });
    await waitFor(() => expect(isBarShown()).toBe(false));
    expect(finished.getAttribute("aria-checked")).toBe("false");
  });

  test("Language lists every language with how far it is, and Save sends the picked one", async () => {
    const { user, backend } = renderWith(<Settings section="appearance" />, {
      launcher_settings_get: STORED,
      curseforge_key_status: "none",
      launcher_overrides_get: OVERRIDES,
      launcher_settings_save: { ...STORED, language: "sk" },
    });
    const language = await screen.findByRole("combobox", { name: "Language" });
    expect(language.textContent).toBe("English");

    await user.click(language);
    const options = within(screen.getByRole("listbox")).getAllByRole("option");
    expect(options.map((option) => option.textContent)).toEqual([
      "English",
      expect.stringMatching(/^Čeština/),
      expect.stringMatching(/^Deutsch/),
      expect.stringMatching(/^Français/),
      expect.stringMatching(/^Slovenčina/),
    ]);
    await user.click(options[4]);
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() =>
      expect(backend.argsOf("launcher_settings_save")).toEqual([
        { change: { language: "sk" } },
      ]),
    );
  });

  test("Language shows English for a stored language this launcher has no texts for", async () => {
    renderWith(<Settings section="appearance" />, {
      launcher_settings_get: { ...STORED, language: "pt-BR" },
      curseforge_key_status: "none",
      launcher_overrides_get: OVERRIDES,
    });

    const language = await screen.findByRole("combobox", { name: "Language" });
    expect(language.textContent).toBe("English");
  });

  test("Help translate opens the page where the translations are written", async () => {
    const { user, backend } = renderWith(<Settings section="appearance" />, {
      launcher_settings_get: STORED,
      curseforge_key_status: "none",
      launcher_overrides_get: OVERRIDES,
      link_open: null,
    });

    await user.click(
      await screen.findByRole("button", {
        name: "Open the translations on GitHub",
      }),
    );

    expect(backend.argsOf("link_open")).toEqual([
      {
        url: "https://github.com/Createrington/launcher",
      },
    ]);
  });

  test("a failed save keeps the change and names the problem", async () => {
    const { user, finished } = await renderSettings({
      launcher_settings_save: fails({
        kind: "io",
        message: "The settings file is read-only.",
      }),
    });
    await user.click(finished);

    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(
      await screen.findByText("The settings file is read-only."),
    ).toBeTruthy();
    expect(isBarShown()).toBe(true);
    expect(finished.getAttribute("aria-checked")).toBe("false");
  });

  test.each<[SettingsSection, string[]]>([
    [
      "game",
      [
        "6 GB",
        "D:/jdk/bin/javaw.exe",
        "-XX:+UseZGC",
        "None",
        "1280 × 720",
        "On",
        "Off",
        "3 backups",
      ],
    ],
    ["hooks", ["sync.exe pull", "gamemoderun", "None"]],
  ])(
    "the %s section names each instance with its own value as the row shows it",
    async (section, values) => {
      const { user } = renderWith(<Settings section={section} />, {
        launcher_settings_get: STORED,
        curseforge_key_status: "none",
        launcher_overrides_get: OVERRIDES,
      });
      const owners = await screen.findAllByRole("button", {
        name: "1 instance uses its own value",
      });

      const shown: string[] = [];
      for (const owner of owners) {
        await user.click(owner);
        const list = await screen.findByRole("dialog", {
          name: /^Instances with their own/,
        });
        const row = within(list).getByRole("button", { name: /All the Mods/ });
        shown.push((row.textContent ?? "").replace(PACK.name, ""));
        await user.keyboard("{Escape}");
        await waitFor(() =>
          expect(
            screen.queryByRole("dialog", { name: /^Instances with their own/ }),
          ).toBeNull(),
        );
      }

      expect(shown).toEqual(values);
    },
  );

  test("says in the words Rust gave that the settings could not be read, and reads them again", async () => {
    const { user, backend } = renderWith(<Settings />, {
      launcher_settings_get: fails(UNREADABLE),
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
    });

    const problem = await screen.findByRole("alert");
    expect(problem.textContent).toContain(UNREADABLE.message);
    expect(screen.queryByRole("switch")).toBeNull();

    backend.answer("launcher_settings_get", STORED);
    await user.click(screen.getByRole("button", { name: "Try again" }));

    expect(
      await screen.findByRole("switch", { name: "Finished installs" }),
    ).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  test("a section that also works without the settings keeps only those rows under the problem", async () => {
    renderWith(<Settings section="troubleshooting" />, {
      launcher_settings_get: fails(UNREADABLE),
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
    });

    const problem = await screen.findByRole("alert");
    expect(problem.textContent).toContain(UNREADABLE.message);
    expect(screen.getByText("Log folder")).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Open the log folder" }),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Reinstall Java" })).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "Reset all settings" }),
    ).toBeNull();
    expect(screen.queryByRole("switch")).toBeNull();
  });

  test("a section whose rows all need the settings shows only the problem", async () => {
    renderWith(<Settings section="integrations" />, {
      launcher_settings_get: fails(UNREADABLE),
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
      ai_client_configuration: AI_CLIENT_CONFIGURATION,
    });

    const problem = await screen.findByRole("alert");
    expect(problem.textContent).toContain(UNREADABLE.message);
    expect(screen.queryByRole("switch")).toBeNull();
    expect(screen.queryByText("Turn on Rich Presence first")).toBeNull();
  });

  test("AI clients are off until the switch is saved, and the configuration for one is copied whole", async () => {
    const { user, backend } = renderWith(<Settings section="integrations" />, {
      launcher_settings_get: STORED,
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
      ai_client_configuration: AI_CLIENT_CONFIGURATION,
      launcher_settings_save: { ...STORED, aiClients: true },
    });
    const server = await screen.findByRole("switch", { name: "MCP server" });
    expect(server.getAttribute("aria-checked")).toBe("false");
    const configuration = await screen.findByDisplayValue(
      AI_CLIENT_CONFIGURATION,
    );
    expect(configuration.hasAttribute("readonly")).toBe(true);

    await user.click(
      screen.getByRole("button", { name: "Copy the configuration" }),
    );
    expect(await navigator.clipboard.readText()).toBe(AI_CLIENT_CONFIGURATION);
    expect(screen.getByRole("button", { name: "Copied" })).toBeTruthy();

    await user.click(server);
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(backend.argsOf("launcher_settings_save")).toEqual([
        { change: { aiClients: true } },
      ]),
    );
  });

  test("what AI clients may read of the logs is chosen once the server is on, and saved with it", async () => {
    const { user, backend } = renderWith(<Settings section="integrations" />, {
      launcher_settings_get: STORED,
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
      ai_client_configuration: AI_CLIENT_CONFIGURATION,
      launcher_settings_save: {
        ...STORED,
        aiClients: true,
        aiClientLogs: "ask",
      },
    });
    const logs = await screen.findByRole("combobox", {
      name: "Logs and diagnostics",
    });
    expect(logs.textContent).toBe("Off");
    expect(logs.hasAttribute("disabled")).toBe(true);

    await user.click(screen.getByRole("switch", { name: "MCP server" }));
    expect(logs.hasAttribute("disabled")).toBe(false);
    await user.click(logs);
    const options = within(screen.getByRole("listbox")).getAllByRole("option");
    expect(options.map((option) => option.textContent)).toEqual([
      "Off",
      "Ask",
      "Allow",
    ]);
    await user.click(options[1]);
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() =>
      expect(backend.argsOf("launcher_settings_save")).toEqual([
        { change: { aiClients: true, aiClientLogs: "ask" } },
      ]),
    );
  });

  test("letting AI clients change instances without asking is confirmed first", async () => {
    const { user, backend } = renderWith(<Settings section="integrations" />, {
      launcher_settings_get: { ...STORED, aiClients: true },
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
      ai_client_configuration: AI_CLIENT_CONFIGURATION,
      launcher_settings_save: {
        ...STORED,
        aiClients: true,
        aiClientInstances: "allow",
      },
    });
    const instances = await screen.findByRole("combobox", {
      name: "Instances",
    });
    expect(instances.textContent).toBe("Ask");

    await user.click(instances);
    await user.click(screen.getByRole("option", { name: "Allow" }));
    const confirm = await screen.findByRole("alertdialog", {
      name: "Allow without asking?",
    });
    await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(instances.textContent).toBe("Ask");

    await user.click(instances);
    await user.click(screen.getByRole("option", { name: "Allow" }));
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", {
        name: "Allow",
      }),
    );
    expect(instances.textContent).toBe("Allow");
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() =>
      expect(backend.argsOf("launcher_settings_save")).toEqual([
        { change: { aiClientInstances: "allow" } },
      ]),
    );
  });

  test("the configuration for an AI client cannot be copied when the launcher cannot tell it", async () => {
    renderWith(<Settings section="integrations" />, {
      launcher_settings_get: STORED,
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
      ai_client_configuration: null,
    });

    const copy = await screen.findByRole("button", {
      name: "Copy the configuration",
    });
    expect(copy.hasAttribute("disabled")).toBe(true);
  });

  test.each(Object.keys(SETTINGS) as SettingsSection[])(
    "the %s section has a row for every setting the search can jump to",
    async (section) => {
      renderWith(<Settings section={section} />, {
        launcher_settings_get: STORED,
        curseforge_key_status: "none",
        launcher_overrides_get: NO_OVERRIDES,
        ai_client_configuration: AI_CLIENT_CONFIGURATION,
        ...USAGE,
      });

      await waitFor(() => expect(rowsMissing(section)).toEqual([]));
    },
  );

  test("the old logs are deleted only once the player confirms", async () => {
    const { user, backend } = renderWith(<Settings section="storage" />, {
      launcher_settings_get: STORED,
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
      ...USAGE,
      logs_usage: { total: 2048, old: 1024 } satisfies LogsUsage,
      logs_remove_old: 1024,
    });
    const button = await screen.findByRole<HTMLButtonElement>("button", {
      name: "Delete the old logs",
    });
    await waitFor(() => expect(button.disabled).toBe(false));

    await user.click(button);
    const question = await screen.findByRole("alertdialog", {
      name: "Delete old logs?",
    });
    expect(backend.argsOf("logs_remove_old")).toHaveLength(0);
    await user.click(within(question).getByRole("button", { name: "Delete" }));

    expect(backend.argsOf("logs_remove_old")).toHaveLength(1);
  });

  test("a typed line opens with its switch, and Save sends the text with the switch", async () => {
    const { user, backend } = renderWith(<Settings section="hooks" />, {
      launcher_settings_get: STORED,
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
      launcher_settings_save: {
        ...STORED,
        hooks: { ...STORED.hooks, wrapper: "gamemoderun", wrapperOn: true },
      },
    });
    const line = await screen.findByRole<HTMLInputElement>("textbox", {
      name: "Wrapper command",
    });
    expect(line.disabled).toBe(true);

    await user.click(
      screen.getByRole("switch", { name: "Wrapper command on" }),
    );
    await user.type(line, "gamemoderun");
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() =>
      expect(backend.argsOf("launcher_settings_save")).toHaveLength(1),
    );
    const [{ change }] = backend.argsOf("launcher_settings_save") as {
      change: LauncherChange;
    }[];
    expect(change).toEqual({ wrapper: "gamemoderun", wrapperOn: true });
  });

  test("a refused line says why on its own row", async () => {
    const { user } = renderWith(<Settings section="game" />, {
      launcher_settings_get: STORED,
      curseforge_key_status: "none",
      launcher_overrides_get: NO_OVERRIDES,
      launcher_settings_save: fails({
        kind: "flag",
        message: "-Xmx is set by the memory slider.",
      }),
    });
    const line = await screen.findByRole("textbox", { name: "Java arguments" });

    await user.click(screen.getByRole("switch", { name: "Java arguments on" }));
    await user.type(line, "-Xmx8G");
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(line.getAttribute("aria-invalid")).toBe("true"));
    expect(
      screen
        .getByRole("textbox", { name: "Environment variables" })
        .getAttribute("aria-invalid"),
    ).toBeNull();
  });

  test("an instance with its own value opens its Options from the row", async () => {
    const opened: string[] = [];
    const { user } = renderWith(
      <Settings section="hooks" onOpenOptions={(id) => opened.push(id)} />,
      {
        launcher_settings_get: STORED,
        curseforge_key_status: "none",
        launcher_overrides_get: {
          ...NO_OVERRIDES,
          wrapper: own("gamemoderun"),
        },
      },
    );

    await user.click(
      await screen.findByRole("button", {
        name: "1 instance uses its own value",
      }),
    );
    await user.click(
      await screen.findByRole("button", { name: /All the Mods/ }),
    );

    expect(opened).toEqual([PACK.id]);
  });
});
