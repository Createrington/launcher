import { Input, Switch } from "@createrington/ui";
import { Check, Copy } from "lucide-react";
import { i18n } from "@lingui/core";
import { t } from "@lingui/core/macro";
import { useSettings } from "@/pages/settings/hooks/use-settings";
import { useCopied } from "@/hooks/use-copied";
import { useLoaded } from "@/hooks/use-loaded";
import { getAiClientLine } from "@/lib/launcher";
import { SETTINGS } from "@/lib/settings-search";
import { showFailure } from "@/components/toasts/show";
import {
  SettingAction,
  SettingBlock,
  SettingRow,
  SettingsSection,
  SettingText,
} from "@/components/ui/setting-rows";

const ROWS = SETTINGS.integrations;

function LineRow() {
  const line = useLoaded(getAiClientLine).value;
  const { copied, flash } = useCopied();

  function copy() {
    if (!line) return;
    navigator.clipboard
      .writeText(line)
      .then(() => flash())
      .catch(showFailure);
  }

  return (
    <SettingBlock
      setting={ROWS.aiClientLine}
      className="flex min-h-9 items-center justify-between gap-4"
    >
      <div className="shrink-0">
        <SettingText setting={ROWS.aiClientLine} />
      </div>
      <div className="flex min-w-0 items-center gap-2">
        <Input
          readOnly
          spellCheck={false}
          aria-label={i18n._(ROWS.aiClientLine.name)}
          value={line ?? ""}
          className="w-72 min-w-0 font-mono text-xs"
        />
        <SettingAction
          label={copied === null ? t`Copy the command` : t`Copied`}
          disabled={!line}
          onClick={copy}
        >
          {copied === null ? <Copy /> : <Check />}
        </SettingAction>
      </div>
    </SettingBlock>
  );
}

export function AiClientRows() {
  const { draft } = useSettings().form;
  const values = draft.values;

  return (
    <SettingsSection title={t`AI clients`}>
      <SettingRow setting={ROWS.aiClients}>
        <Switch
          checked={values?.aiClients ?? false}
          disabled={!values}
          className="disabled:cursor-default"
          aria-label={i18n._(ROWS.aiClients.name)}
          onCheckedChange={(on) => draft.change({ aiClients: on })}
        />
      </SettingRow>
      <LineRow />
    </SettingsSection>
  );
}
