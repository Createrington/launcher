import {
  Input,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from "@createrington/ui";
import { useState } from "react";
import { Check, Copy } from "lucide-react";
import { i18n, type MessageDescriptor } from "@lingui/core";
import { msg, t } from "@lingui/core/macro";
import { useSettings } from "@/pages/settings/hooks/use-settings";
import { useCopied } from "@/hooks/use-copied";
import { useLoaded } from "@/hooks/use-loaded";
import type { Permission } from "@/lib/ai-clients";
import { getAiClientConfiguration } from "@/lib/launcher";
import { SETTINGS } from "@/lib/settings-search";
import { showFailure } from "@/components/toasts/show";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { Hint } from "@/components/ui/hint";
import { Select } from "@/components/ui/select";
import {
  SettingAction,
  SettingBlock,
  SettingRow,
  SettingsSection,
  SettingText,
} from "@/components/ui/setting-rows";

const ROWS = SETTINGS.integrations;

const PERMISSIONS: { value: Permission; label: MessageDescriptor }[] = [
  {
    value: "off",
    label: msg({
      message: "Off",
      comment: "Permission of AI clients: they cannot do it",
    }),
  },
  {
    value: "ask",
    label: msg({
      message: "Ask",
      comment: "Permission of AI clients: the launcher asks the player first",
    }),
  },
  {
    value: "allow",
    label: msg({
      message: "Allow",
      comment: "Permission of AI clients: they do it without asking",
    }),
  },
];

interface PermissionSelectProps {
  name: string;
  value: Permission;
  serving: boolean;
  onChoose: (permission: Permission) => void;
}

function PermissionSelect({
  name,
  value,
  serving,
  onChoose,
}: PermissionSelectProps) {
  return (
    <Hint
      text={t`Turn on the MCP server first`}
      side="top"
      when={() => !serving}
    >
      <span className="inline-flex">
        <Select value={value} disabled={!serving} onValueChange={onChoose}>
          <SelectTrigger size="sm" aria-label={name} className="w-24">
            <SelectValue />
          </SelectTrigger>
          <SelectContent align="end">
            {PERMISSIONS.map((permission) => (
              <SelectItem key={permission.value} value={permission.value}>
                {i18n._(permission.label)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </span>
    </Hint>
  );
}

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
  const serving = values?.aiClients ?? false;
  const [confirming, setConfirming] = useState(false);

  function chooseInstances(aiClientInstances: Permission) {
    if (
      aiClientInstances === "allow" &&
      values?.aiClientInstances !== "allow"
    ) {
      setConfirming(true);
      return;
    }
    draft.change({ aiClientInstances });
  }

  return (
    <>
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
      <SettingsSection title={t`AI client permissions`}>
        <SettingRow setting={ROWS.aiClientInstances}>
          <PermissionSelect
            name={i18n._(ROWS.aiClientInstances.name)}
            value={values?.aiClientInstances ?? "ask"}
            serving={serving}
            onChoose={chooseInstances}
          />
        </SettingRow>
        <SettingRow setting={ROWS.aiClientLogs}>
          <PermissionSelect
            name={i18n._(ROWS.aiClientLogs.name)}
            value={values?.aiClientLogs ?? "off"}
            serving={serving}
            onChoose={(aiClientLogs) => draft.change({ aiClientLogs })}
          />
        </SettingRow>
      </SettingsSection>
      <ConfirmDialog
        open={confirming}
        title={t`Allow without asking?`}
        description={t`An AI client changes the content of your instances without showing you first. A mod is code that runs on your computer.`}
        confirmLabel={t({
          message: "Allow",
          comment: "Button: lets AI clients change instances without asking",
        })}
        onClose={() => setConfirming(false)}
        onConfirm={() => {
          setConfirming(false);
          draft.change({ aiClientInstances: "allow" });
        }}
      />
    </>
  );
}
