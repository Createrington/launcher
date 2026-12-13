import { follow } from "./events";
import type { ChangeShown } from "./generated/ChangeShown";
import type { ClientAsk } from "./generated/ClientAsk";
import type { Permission } from "./generated/Permission";
import type { ToolArea } from "./generated/ToolArea";
import { invoke } from "./invoke";

export type { ChangeShown, ClientAsk, Permission, ToolArea };

export function listAiClientAsks(): Promise<ClientAsk[]> {
  return invoke<ClientAsk[]>("ai_client_asks");
}

export function answerAiClientAsk(id: number, allowed: boolean): Promise<void> {
  return invoke<void>("ai_client_ask_answer", { id, allowed });
}

export function onAiClientAsks(
  listener: (waiting: ClientAsk[]) => void,
): () => void {
  return follow<ClientAsk[]>("ai-client-asks", listAiClientAsks, listener);
}
