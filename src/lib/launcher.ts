import { i18n, type MessageDescriptor } from "@lingui/core";
import { msg, plural, t } from "@lingui/core/macro";
import type { Channel } from "./generated/Channel";
import type { LastCrash } from "./generated/LastCrash";
import type { LauncherInfo } from "./generated/LauncherInfo";
import type { Page } from "./generated/Page";
import { invoke } from "./invoke";

export type { Channel, LauncherInfo };

const CHANNEL_NAMES: Record<Channel, MessageDescriptor> = {
  dev: msg({ message: "dev", comment: "Release channel of the launcher" }),
  staging: msg({
    message: "preview",
    comment: "Release channel of the launcher",
  }),
  production: msg({
    message: "production",
    comment: "Release channel of the launcher",
  }),
};

export function channelName(channel: Channel): string {
  return i18n._(CHANNEL_NAMES[channel]);
}

export function getLauncherInfo(): Promise<LauncherInfo> {
  return invoke<LauncherInfo>("launcher_info");
}

export function getAiClientConfiguration(): Promise<string | null> {
  return invoke<string | null>("ai_client_configuration");
}

export function takeLastCrash(): Promise<LastCrash | null> {
  return invoke<LastCrash | null>("crash_last_take");
}

export function launcherCrashText(count: number): string {
  if (count <= 1) return t`The launcher closed unexpectedly last time.`;
  return plural(count, {
    one: "The launcher closed unexpectedly # time.",
    other: "The launcher closed unexpectedly # times.",
  });
}

export function openApplyPage(): Promise<void> {
  return invoke<void>("apply_open");
}

let reported: Promise<unknown> = Promise.resolve();

function inOrder<T>(report: () => Promise<T>): Promise<T> {
  const sent = reported.then(report);
  reported = sent.catch(() => undefined);
  return sent;
}

export function reportPage(instance: string | null, page: Page): Promise<void> {
  return inOrder(() => invoke<void>("presence_page", { instance, page }));
}

export function reportNoPage(): Promise<void> {
  return inOrder(() => invoke<void>("presence_leave"));
}
