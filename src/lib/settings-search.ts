import { i18n, type MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { searchQueryOf, SITE_LABELS } from "./contents";
import { GAME_SETTINGS } from "./game-settings";
import { HOOK_ROWS, HOOK_VARIABLES, type Hook } from "./hooks";
import { CACHE_HINT } from "./troubleshooting";

export interface Setting {
  id: string;
  name: MessageDescriptor;
  hint?: MessageDescriptor;
  words: readonly string[];
}

export interface SettingText {
  name: MessageDescriptor;
  hint?: MessageDescriptor;
  words?: readonly string[];
}

function settingsOf<K extends string>(
  section: string,
  texts: Record<K, SettingText>,
): Record<K, Setting> {
  const settings = {} as Record<K, Setting>;
  for (const key in texts) {
    const { name, hint, words = [] } = texts[key];
    settings[key] = { id: `${section}.${key}`, name, hint, words };
  }
  return settings;
}

const HOOK_WORDS = ["script", "command", "launch"];
const SIDEBAR_WORDS = ["sidebar", "hide", "show", "page"];
const NOTICE_WORDS = ["notification", "notice", "toast"];
const SOURCE_WORDS = ["sources", "hide", "show", "tab"];

function hookTexts(): Record<Hook, SettingText> {
  const texts = {} as Record<Hook, SettingText>;
  for (const { hook, name, hint } of HOOK_ROWS) {
    texts[hook] = { name, hint, words: HOOK_WORDS };
  }
  return texts;
}

export const SETTINGS = {
  account: settingsOf("account", {
    accounts: {
      name: msg`Microsoft accounts`,
      hint: msg`All accounts share instances, settings and playtime`,
      words: ["sign out", "log out", "switch", "add", "Minecraft", "profile"],
    },
  }),
  game: settingsOf("game", GAME_SETTINGS),
  hooks: settingsOf("hooks", {
    ...hookTexts(),
    variables: {
      name: msg`Variables`,
      hint: msg`Commands run in the instance folder, without a shell. These variables work in the command and in its environment.`,
      words: [...HOOK_VARIABLES.map(({ name }) => name), ...HOOK_WORDS],
    },
  }),
  content: settingsOf("content", {
    releases: {
      name: msg`Content updates`,
      hint: msg`Release types offered as updates`,
      words: ["beta", "alpha", "release", "channel", "offered"],
    },
    onStart: {
      name: msg`Check for updates when an instance opens`,
      hint: msg`When off, updates are checked on the Content page only`,
      words: ["startup", "automatic", "content updates", "launcher opens"],
    },
    site: {
      name: msg`Default source`,
      hint: msg`Opened first in Add content and Add instance`,
      words: [SITE_LABELS.curseforge, SITE_LABELS.modrinth, "site", "platform"],
    },
    createrington: {
      name: msg`Createrington`,
      hint: msg`Createrington tab in Add instance`,
      words: ["modpacks", ...SOURCE_WORDS],
    },
    curseforge: {
      name: msg`CurseForge`,
      hint: msg`Mods, resource packs, shaders and modpacks from CurseForge`,
      words: SOURCE_WORDS,
    },
    modrinth: {
      name: msg`Modrinth`,
      hint: msg`Mods, resource packs, shaders and modpacks from Modrinth`,
      words: SOURCE_WORDS,
    },
  }),
  appearance: settingsOf("appearance", {
    theme: {
      name: msg`Theme`,
      hint: msg`Launcher colors`,
      words: ["dark", "light", "system", "colour", "color", "mode"],
    },
    language: {
      name: msg`Language`,
      hint: msg`Text that is not translated yet stays in English`,
      words: ["locale", "translation", "English"],
    },
    translate: {
      name: msg`Help translate the launcher`,
      hint: msg`Translations are written by the community on GitHub`,
      words: ["contribute", "localization", "localisation", "language"],
    },
    scale: {
      name: msg`Interface scale`,
      hint: msg`Size of text and controls`,
      words: ["zoom", "font", "UI"],
    },
    motion: {
      name: msg`Reduce motion`,
      hint: msg`Fewer animations and transitions`,
      words: ["animations", "accessibility"],
    },
    frame: {
      name: msg`System window frame`,
      hint: msg`Use the title bar of the system`,
      words: ["title bar", "decorations", "native", "Windows", "Linux"],
    },
  }),
  preferences: settingsOf("preferences", {
    startPage: {
      name: msg`Start page`,
      hint: msg`Page shown when the launcher opens`,
      words: ["startup", "home", "library", "last opened"],
    },
    launcherUpdates: {
      name: msg`Launcher updates`,
      hint: msg`Install updates automatically or ask first`,
      words: ["automatic", "self-update", "version"],
    },
    releaseNotes: {
      name: msg`Release notes`,
      hint: msg`Show what changed after an update`,
      words: ["changelog", "what's new"],
    },
    servers: {
      name: msg`Servers`,
      hint: msg`Your servers and who is online`,
      words: SIDEBAR_WORDS,
    },
    saves: {
      name: msg`Saves`,
      hint: msg`Worlds and backups of the open instance`,
      words: SIDEBAR_WORDS,
    },
    screenshots: {
      name: msg`Screenshots`,
      hint: msg`Screenshots and videos of the open instance`,
      words: SIDEBAR_WORDS,
    },
    schematics: {
      name: msg`Schematics`,
      hint: msg`Only for instances with schematics`,
      words: SIDEBAR_WORDS,
    },
  }),
  notifications: settingsOf("notifications", {
    desktop: {
      name: msg`Desktop notifications`,
      hint: msg`Shown while the launcher is minimized or in the background`,
      words: ["system", "toast"],
    },
    finished: {
      name: msg`Finished installs`,
      hint: msg`When an install, update or repair finishes`,
      words: NOTICE_WORDS,
    },
    failures: {
      name: msg`Failed installs`,
      hint: msg`When an install, update or repair fails while the launcher is in the background`,
      words: ["errors", ...NOTICE_WORDS],
    },
    updates: {
      name: msg`Updates available`,
      hint: msg`When the launcher, an instance or its content has a newer version`,
      words: NOTICE_WORDS,
    },
    crashes: {
      name: msg`Game crashes`,
      hint: msg`When the game crashes while the launcher is in the background`,
      words: NOTICE_WORDS,
    },
  }),
  integrations: settingsOf("integrations", {
    presence: {
      name: msg`Rich Presence`,
      hint: msg`Show what you play on Discord`,
      words: ["status", "activity"],
    },
    modpack: {
      name: msg`Show instance on Discord`,
      hint: msg`Instance name and icon`,
      words: ["Rich Presence", "modpack"],
    },
    server: {
      name: msg`Show server on Discord`,
      hint: msg`Address of the server you join from the launcher`,
      words: ["Rich Presence", "IP"],
    },
    curseforgeKey: {
      name: msg`CurseForge API key`,
      hint: msg`Optional, for direct access to CurseForge`,
      words: ["token"],
    },
    aiClients: {
      name: msg`MCP server`,
      hint: msg`Let AI clients on this computer use the launcher`,
      words: ["AI", "Model Context Protocol", "agent", "assistant"],
    },
    aiClientConfiguration: {
      name: msg({
        message: "Configuration",
        comment:
          "Setting: the entry that adds the launcher to the MCP servers of an AI client",
      }),
      hint: msg`Add it to the MCP servers of your AI client`,
      words: ["AI", "Model Context Protocol", "command", "JSON", "copy"],
    },
    aiClientInstances: {
      name: msg({
        message: "Instances",
        comment: "Setting: what AI clients may do to the player's instances",
      }),
      hint: msg`Change their content. Starting a game always asks first`,
      words: ["AI", "permission", "content", "install", "start", "play"],
    },
    aiClientLogs: {
      name: msg`Logs and diagnostics`,
      words: ["AI", "permission", "crash", "report", "troubleshooting"],
    },
  }),
  storage: settingsOf("storage", {
    usage: {
      name: msg`Usage`,
      hint: msg`Space used by instances, Minecraft, Java, logs and the cache`,
      words: ["disk", "size"],
    },
    parallelDownloads: {
      name: msg`Parallel downloads`,
      hint: msg`Files downloaded at once`,
      words: ["speed", "concurrent", "simultaneous"],
    },
    unused: {
      name: msg`Unused game files`,
      hint: msg`Minecraft versions, loaders and Java runtimes no instance uses. Downloaded again when needed`,
      words: ["free up space", "clean", "remove"],
    },
    oldLogs: {
      name: msg`Old logs`,
      hint: msg`Earlier launcher logs and archived game logs. The latest are kept`,
      words: ["free up space", "clean", "delete"],
    },
    cache: {
      name: msg`Cache`,
      hint: CACHE_HINT,
      words: ["free up space", "clear", "clean"],
    },
  }),
  troubleshooting: settingsOf("troubleshooting", {
    logFolder: {
      name: msg`Log folder`,
      hint: msg`Launcher log files`,
      words: ["logs", "open", "directory"],
    },
    dataFolder: {
      name: msg`Data folder`,
      hint: msg`Instances, Java, settings and the cache`,
      words: ["files", "location", "directory", "open"],
    },
    diagnostics: {
      name: msg`Diagnostic info`,
      hint: msg`Launcher, system, instance and log details`,
      words: ["bug report", "copy", "save", "system", "diagnostics"],
    },
    verboseLogging: {
      name: msg`Verbose logging`,
      hint: msg`More detail in the launcher log`,
      words: ["debug", "logs", "detail", "bug report"],
    },
    launcherLog: {
      name: msg`Launcher log`,
      hint: msg`Uploads the launcher log to mclo.gs, where anyone with the link can read it`,
      words: ["bug report", "share", "logs"],
    },
    reinstallJava: {
      name: msg`Reinstall Java`,
      hint: msg`Removes the Java installed by the launcher. Downloaded again when needed`,
      words: ["runtime", "repair"],
    },
    reset: {
      name: msg`Reset all settings`,
      hint: msg`Restores all defaults. Instance options, accounts and the CurseForge key are kept`,
      words: ["defaults", "factory"],
    },
  }),
};

export type SettingsSection = keyof typeof SETTINGS;

export interface SearchedSection {
  id: SettingsSection;
  label: string;
}

export interface SettingsFound<S extends SearchedSection> {
  section: S;
  settings: Setting[];
}

const WORD_BREAK = /[^\p{L}\p{N}]+/u;

function wordsOf(text: string): string[] {
  return text.toLowerCase().split(WORD_BREAK).filter(Boolean);
}

function holds(own: string[], query: string[]): boolean {
  return query.every((word) => own.some((each) => each.startsWith(word)));
}

export function searchesSettings(text: string): boolean {
  return searchQueryOf(text) !== "";
}

export function searchSettings<S extends SearchedSection>(
  sections: readonly S[],
  text: string,
): SettingsFound<S>[] {
  const query = wordsOf(searchQueryOf(text));
  if (query.length === 0) return [];
  return sections
    .map((section) => ({
      section,
      settings: Object.values<Setting>(SETTINGS[section.id]).filter(
        ({ name, hint, words }) =>
          holds(
            wordsOf(
              [
                section.label,
                i18n._(name),
                hint ? i18n._(hint) : "",
                ...words,
              ].join(" "),
            ),
            query,
          ),
      ),
    }))
    .filter(({ settings }) => settings.length > 0);
}
