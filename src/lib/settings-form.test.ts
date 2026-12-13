import { describe, expect, test } from "vitest";
import type { LauncherValues } from "./settings";
import {
  launcherChangeOf,
  settingsFieldOf,
  settingsValuesOf,
} from "./settings-form";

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
    extraFlags: "-Xss2m",
    extraFlagsOn: true,
    environment: "A=1",
    environmentOn: false,
  },
  hooks: {
    preLaunch: "sync.exe pull",
    preLaunchOn: true,
    wrapper: "gamemoderun",
    wrapperOn: false,
    postExit: "sync.exe push",
    postExitOn: true,
  },
  windowSize: { width: 1280, height: 720 },
  windowSizeOn: true,
  fullscreen: true,
  whilePlaying: "minimised",
  backAfterGame: true,
  backupsOnExit: true,
  backupsKept: { count: 5, min: 1, max: 20 },
  discordPresence: true,
  discordShowsModpack: false,
  discordShowsServer: true,
  parallelDownloads: { count: 8, min: 1, max: 16 },
  startPage: "library",
  serversShown: false,
  savesShown: true,
  screenshotsShown: false,
  schematicsShown: true,
  createringtonPacksShown: false,
  curseforgeShown: true,
  modrinthShown: false,
  defaultSite: "modrinth",
  updateReleases: "beta",
  contentUpdatesOnStart: true,
  launcherUpdates: "automatic",
  releaseNotesShown: false,
  finishedNotifications: true,
  updateNotifications: false,
  crashNotifications: true,
  failureNotifications: false,
  desktopNotifications: true,
  systemWindowFrame: true,
  verboseLogging: true,
  aiClients: false,
  aiClientLogs: "off",
  aiClientInstances: "ask",
  interfaceScale: { percent: 110, min: 75, max: 150, step: 5 },
  reduceMotion: "on",
  theme: "oled",
  language: "en",
};

const RESHAPED = [
  "memory",
  "jvm",
  "hooks",
  "windowSize",
  "windowSizeOn",
  "backupsKept",
  "parallelDownloads",
  "interfaceScale",
];

const VALUES = settingsValuesOf(STORED, "set");

describe("settingsValuesOf", () => {
  test("every setting stored as one plain value is in the form under its own name", () => {
    const plain = Object.entries(STORED).filter(
      ([name]) => !RESHAPED.includes(name),
    );

    expect(plain.length).toBeGreaterThan(RESHAPED.length);
    for (const [name, value] of plain) {
      expect(VALUES).toHaveProperty(name, value);
    }
  });

  test("a setting stored with its range or in a group is one value of the form", () => {
    expect(VALUES).toMatchObject({
      memoryMb: 6144,
      java: null,
      extraFlags: "-Xss2m",
      extraFlagsOn: true,
      environment: "A=1",
      environmentOn: false,
      preLaunch: "sync.exe pull",
      preLaunchOn: true,
      wrapper: "gamemoderun",
      wrapperOn: false,
      postExit: "sync.exe push",
      postExitOn: true,
      windowWidth: "1280",
      windowHeight: "720",
      backupsKept: 5,
      parallelDownloads: 8,
      interfaceScale: 110,
    });
  });

  test("holds nothing but values a draft can compare", () => {
    for (const value of Object.values(VALUES)) {
      expect(value === null || typeof value !== "object").toBe(true);
    }
  });

  test("a Java picked in Settings is its path", () => {
    const picked = settingsValuesOf(
      {
        ...STORED,
        jvm: {
          ...STORED.jvm,
          java: {
            kind: "own",
            path: "D:/jdk/bin/javaw.exe",
            java: null,
            problem: null,
          },
        },
      },
      "set",
    );

    expect(picked.java).toBe("D:/jdk/bin/javaw.exe");
  });

  test("a size that is switched off or never typed shows the game's own", () => {
    const off = settingsValuesOf({ ...STORED, windowSizeOn: false }, "set");
    const never = settingsValuesOf({ ...STORED, windowSize: null }, "set");

    expect([off.windowWidth, off.windowHeight]).toEqual(["854", "480"]);
    expect([never.windowWidth, never.windowHeight]).toEqual(["854", "480"]);
  });

  test("a stored key stays hidden, and no key is an empty field", () => {
    expect(settingsValuesOf(STORED, "set").curseforgeKey).toBeNull();
    expect(settingsValuesOf(STORED, "refused").curseforgeKey).toBeNull();
    expect(settingsValuesOf(STORED, "none").curseforgeKey).toBe("");
  });
});

describe("launcherChangeOf", () => {
  function sent(changes: Parameters<typeof launcherChangeOf>[0]) {
    const change = launcherChangeOf(changes, VALUES);
    return Object.fromEntries(
      Object.entries(change).filter(([, value]) => value !== undefined),
    );
  }

  test("a plain value travels under its own name, alone", () => {
    expect(sent({ finishedNotifications: false })).toEqual({
      finishedNotifications: false,
    });
    expect(
      sent({
        memoryMb: 8192,
        backupsKept: 9,
        parallelDownloads: 4,
        interfaceScale: 125,
        extraFlags: "",
        extraFlagsOn: false,
        theme: "light",
      }),
    ).toEqual({
      memoryMb: 8192,
      backupsKept: 9,
      parallelDownloads: 4,
      interfaceScale: 125,
      extraFlags: "",
      extraFlagsOn: false,
      theme: "light",
    });
  });

  test("the Java travels as a choice between the launcher's and a picked file", () => {
    expect(sent({ java: "D:/jdk/bin/javaw.exe" })).toEqual({
      java: { kind: "custom", value: "D:/jdk/bin/javaw.exe" },
    });
    expect(sent({ java: null })).toEqual({ java: { kind: "launcher" } });
  });

  test("one changed side of the size travels with the other as stored, switched on", () => {
    expect(sent({ windowHeight: "800" })).toEqual({
      windowSize: { width: 1280, height: 800 },
      windowSizeOn: true,
    });
  });

  test("the game's own size switches the size off", () => {
    expect(sent({ windowWidth: "854", windowHeight: "480" })).toEqual({
      windowSize: { width: 854, height: 480 },
      windowSizeOn: false,
    });
  });

  test("a size that is not two whole numbers is refused on the size row", () => {
    expect(() => sent({ windowWidth: "wide" })).toThrow(
      expect.objectContaining({
        field: "windowWidth",
        message: "Width and height must be whole numbers.",
      }),
    );
  });
});

describe("settingsFieldOf", () => {
  test("hiding both sites is refused on the CurseForge row", () => {
    expect(
      settingsFieldOf({ kind: "sites-hidden", message: "Keep one." }),
    ).toBe("curseforgeShown");
  });

  test("a refused game setting is on its own row, anything else on none", () => {
    expect(settingsFieldOf({ kind: "flag", message: "Refused." })).toBe(
      "extraFlags",
    );
    expect(settingsFieldOf({ kind: "settings", message: "No." })).toBeNull();
  });
});
