import { useEffect, useRef, useState } from "react";
import { i18n, type MessageDescriptor } from "@lingui/core";
import { msg, t } from "@lingui/core/macro";
import {
  answerAiClientAsk,
  onAiClientAsks,
  type ClientAsk,
  type ToolArea,
} from "@/lib/ai-clients";
import { AiClientChange } from "@/components/ai-client-change";
import { showFailure } from "@/components/toasts/show";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";

const ASKED: Record<
  ToolArea,
  { title: MessageDescriptor; description: MessageDescriptor }
> = {
  logs: {
    title: msg`Let an AI client read your logs?`,
    description: msg`The diagnostic report and the logs name your computer, your instances and your settings. They go to the service behind the AI client.`,
  },
  instances: {
    title: msg`Let an AI client change your instances?`,
    description: msg`It asks to change what an instance holds.`,
  },
};

function textsOf(ask: ClientAsk): { title: string; description: string } {
  const instance = ask.starts;
  if (instance !== null) {
    return {
      title: t`Let an AI client start the game?`,
      description: t`It asks to start ${instance}.`,
    };
  }
  const asked = ASKED[ask.area];
  return {
    title: i18n._(asked.title),
    description: i18n._(asked.description),
  };
}

export function AiClientAsk() {
  const [waiting, setWaiting] = useState<ClientAsk[]>([]);
  useEffect(() => onAiClientAsks(setWaiting), []);
  const ask = waiting.length > 0 ? waiting[0] : null;
  const change = ask?.change ?? null;
  const asked = ask && !change ? textsOf(ask) : null;

  const answered = useRef<number | null>(null);

  // The dialog closes after Allow too, which must not be taken for a Cancel of the same question.
  function answer(allowed: boolean) {
    if (!ask || answered.current === ask.id) return;
    answered.current = ask.id;
    answerAiClientAsk(ask.id, allowed).catch(showFailure);
  }

  return (
    <>
      <AiClientChange
        change={change}
        onAllow={() => answer(true)}
        onCancel={() => answer(false)}
      />

      <ConfirmDialog
        open={asked !== null}
        title={asked?.title ?? ""}
        description={asked?.description ?? ""}
        confirmLabel={t({
          message: "Allow",
          comment: "Button: lets an AI client do what it asked for, this once",
        })}
        onClose={() => answer(false)}
        onConfirm={() => answer(true)}
      />
    </>
  );
}
