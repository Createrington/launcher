import { Input, Switch } from "@createrington/ui";
import { Check, Copy } from "lucide-react";
import { i18n } from "@lingui/core";
import { t } from "@lingui/core/macro";
import { useSettings } from "@/pages/settings/hooks/use-settings";
import { useCopied } from "@/hooks/use-copied";
import { useLoaded } from "@/hooks/use-loaded";
import { getAiClientConfiguration } from "@/lib/launcher";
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

function ConfigurationRow() {
  const configuration = useLoaded(getAiClientConfiguration).value;
  const { copied, flash } = useCopied();

  function copy() {
    if (!configuration) return;
    navigator.clipboard
      .writeText(configuration)
      .then(() => flash())
      .catch(showFailure);
  }

  return (
    <SettingBlock
      setting={ROWS.aiClientConfiguration}
      className="flex min-h-9 items-center justify-between gap-4"
    >
      <div className="shrink-0">
        <SettingText setting={ROWS.aiClientConfiguration} />
      </div>
      <div className="flex min-w-0 items-center gap-2">
        <Input
          readOnly
          spellCheck={false}
          aria-label={i18n._(ROWS.aiClientConfiguration.name)}
          value={configuration ?? ""}
          className="w-72 min-w-0 font-mono text-xs"
        />
        <SettingAction
          label={copied === null ? t`Copy the configuration` : t`Copied`}
          disabled={!configuration}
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
      <ConfigurationRow />
    </SettingsSection>
  );
}
