import type { ReactNode } from "react";
import { plural, t } from "@lingui/core/macro";
import {
  Button,
  Dialog,
  DialogDescription,
  DialogTitle,
} from "@createrington/ui";
import { ArrowRight, ExternalLink } from "lucide-react";
import { useLastShown } from "@/hooks/use-last-shown";
import type { ChangeShown } from "@/lib/ai-clients";
import { sizeLabel } from "@/lib/format";
import { keepOpenOnTitleBar } from "@/lib/title-bar";
import { ContentIcon, SitePill } from "@/components/content-tiles";
import { openPage } from "@/components/open-page";
import { Caption } from "@/components/ui/caption";
import { Count } from "@/components/ui/count";
import { DialogBottom, DialogContent, DialogTop } from "@/components/ui/dialog";
import { Muted } from "@/components/ui/muted";
import { Pill } from "@/components/ui/pill";

interface AiClientChangeProps {
  change: ChangeShown | null;
  onAllow: () => void;
  onCancel: () => void;
}

interface PlanRowProps {
  name: string;
  author: string | null;
  iconUrl: string | null;
  line: ReactNode;
  aside?: ReactNode;
}

function PlanRow({ name, author, iconUrl, line, aside }: PlanRowProps) {
  return (
    <li className="flex h-12 items-center gap-3">
      <ContentIcon key={iconUrl ?? ""} sources={[iconUrl]} className="size-8" />
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="flex min-w-0 items-center gap-2 leading-[18px]">
          <span className="truncate font-medium">{name}</span>
          {author && (
            <span className="text-muted-foreground shrink-0 text-xs">
              {author}
            </span>
          )}
        </span>
        <span className="text-muted-foreground flex h-5 min-w-0 items-center gap-1.5 text-xs">
          {line}
        </span>
      </span>
      {aside}
    </li>
  );
}

function Group({
  title,
  count,
  children,
}: {
  title: string;
  count: number;
  children: ReactNode;
}) {
  if (count === 0) return null;
  return (
    <section className="flex flex-col gap-1">
      <Caption as="h3" className="flex items-center gap-2">
        {title}
        <Count>{count}</Count>
      </Caption>
      <ul className="flex flex-col gap-0.5">{children}</ul>
    </section>
  );
}

function Size({ bytes }: { bytes: number }) {
  return (
    <span className="text-muted-foreground text-[13px] tabular-nums">
      {sizeLabel(bytes)}
    </span>
  );
}

function Required() {
  return <Pill tone="primary">{t`Required`}</Pill>;
}

export function AiClientChange({
  change,
  onAllow,
  onCancel,
}: AiClientChangeProps) {
  const shown = useLastShown(change);
  if (!shown) return null;

  const instance = shown.instance;
  const downloads = [...shown.added, ...shown.updated];
  const fileCount = downloads.length;
  const size = sizeLabel(downloads.reduce((sum, file) => sum + file.size, 0));

  return (
    <Dialog
      open={change !== null}
      onOpenChange={(open) => {
        if (!open) onCancel();
      }}
    >
      <DialogContent
        className="flex flex-col gap-0 overflow-hidden p-0 text-sm sm:max-w-140"
        onInteractOutside={(event) => {
          keepOpenOnTitleBar(event);
          event.preventDefault();
        }}
      >
        <DialogTop stacked>
          <DialogTitle>{t`Change the content of ${instance}?`}</DialogTitle>
          <DialogDescription>
            {t`An AI client asks for these changes. Nothing changes until you allow it.`}
          </DialogDescription>
        </DialogTop>
        <div className="flex min-h-0 flex-col gap-4 overflow-y-auto px-5 py-4">
          <Group
            title={t({
              message: "Add",
              comment: "Heading: the files a change adds to an instance",
            })}
            count={shown.added.length}
          >
            {shown.added.map((file) => {
              const { fileName, neededBy } = file;
              return (
                <PlanRow
                  key={fileName}
                  {...file}
                  line={
                    neededBy === null ? (
                      <>
                        <SitePill site={file.site} />
                        <span className="truncate">{fileName}</span>
                      </>
                    ) : (
                      <>
                        <Required />
                        <span className="truncate">
                          {t`${fileName}, for ${neededBy}`}
                        </span>
                      </>
                    )
                  }
                  aside={<Size bytes={file.size} />}
                />
              );
            })}
          </Group>
          <Group
            title={t({
              message: "Not added",
              comment:
                "Heading: the files a change needs and the launcher cannot download",
            })}
            count={shown.notAdded.length}
          >
            {shown.notAdded.map((file) => {
              const { fileName, name } = file;
              return (
                <PlanRow
                  key={fileName}
                  {...file}
                  line={
                    <>
                      {file.neededBy !== null && <Required />}
                      <span className="truncate">
                        {t`${fileName}, manual download`}
                      </span>
                    </>
                  }
                  aside={
                    <Button
                      variant="ghost"
                      size="xs"
                      aria-label={t`Open the page of ${name}`}
                      onClick={() => openPage(file.pageUrl)}
                    >
                      <ExternalLink />
                      {t`Open page`}
                    </Button>
                  }
                />
              );
            })}
          </Group>
          <Group
            title={t({
              message: "Update",
              comment: "Heading: the files a change replaces by newer ones",
            })}
            count={shown.updated.length}
          >
            {shown.updated.map((file) => (
              <PlanRow
                key={file.to}
                {...file}
                line={
                  <>
                    <span className="truncate">{file.from}</span>
                    <ArrowRight className="size-3 shrink-0" />
                    <span className="text-foreground truncate">{file.to}</span>
                  </>
                }
                aside={<Size bytes={file.size} />}
              />
            ))}
          </Group>
          <Group
            title={t({
              message: "Switch off",
              comment: "Heading: the files a change switches off",
            })}
            count={shown.switchedOff.length}
          >
            {shown.switchedOff.map((file) => (
              <PlanRow
                key={file.fileName}
                {...file}
                line={<span className="truncate">{file.fileName}</span>}
                aside={<Muted>{t`Stays in the folder`}</Muted>}
              />
            ))}
          </Group>
          <Group
            title={t({
              message: "Switch on",
              comment: "Heading: the files a change switches on again",
            })}
            count={shown.switchedOn.length}
          >
            {shown.switchedOn.map((file) => (
              <PlanRow
                key={file.fileName}
                {...file}
                line={<span className="truncate">{file.fileName}</span>}
              />
            ))}
          </Group>
        </div>
        <DialogBottom>
          <p className="text-muted-foreground mr-auto text-xs tabular-nums">
            {fileCount > 0 &&
              plural(fileCount, {
                one: `# file, ${size} to download`,
                other: `# files, ${size} to download`,
              })}
          </p>
          <Button variant="outline" size="sm" onClick={onCancel}>
            {t`Cancel`}
          </Button>
          <Button size="sm" onClick={onAllow}>
            {t({
              message: "Allow",
              comment:
                "Button: lets an AI client do what it asked for, this once",
            })}
          </Button>
        </DialogBottom>
      </DialogContent>
    </Dialog>
  );
}
