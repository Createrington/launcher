import { i18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import React from "react";
import { flushSync } from "react-dom";
import ReactDOM, { type Root } from "react-dom/client";
import App from "@/app";
import { AiClientAsk } from "@/components/ai-client-ask";
import { Announcer } from "@/components/announcer";
import { ErrorBoundary } from "@/components/error-boundary";
import { Toasts } from "@/components/toasts/toasts";
import { guardAgainstBrowser } from "@/lib/browser-guard";
import { chooseFrame, followWindowFrame } from "@/lib/frame";
import { followKeyboardFocus } from "@/lib/keyboard-focus";
import { loadLanguage } from "@/lib/language";
import { chooseMotion, followSystemMotion } from "@/lib/motion";
import { getLauncherSettings } from "@/lib/settings";
import { chooseTheme, followSystemTheme } from "@/lib/theme";
import { startTranslateMode } from "@/lib/translate-mode";
import { logUncaught } from "@/lib/ui-log";
import { followCloseRequests } from "@/lib/window";
import "@/index.css";

logUncaught();
const language = loadLanguage();
if (import.meta.env.PROD) guardAgainstBrowser();
followKeyboardFocus();
followSystemMotion();
followSystemTheme();
followWindowFrame();
followCloseRequests();
getLauncherSettings()
  .then(({ reduceMotion, theme, systemWindowFrame }) => {
    chooseMotion(reduceMotion);
    chooseTheme(theme);
    chooseFrame(systemWindowFrame);
  })
  .catch(() => undefined);

let root: Root | null = null;

function show() {
  root ??= ReactDOM.createRoot(document.getElementById("root") as HTMLElement);
  root.render(
    <React.StrictMode>
      <I18nProvider i18n={i18n}>
        <ErrorBoundary>
          <App />
        </ErrorBoundary>
        <Toasts />
        <AiClientAsk />
        <Announcer />
      </I18nProvider>
    </React.StrictMode>,
  );
}

const translating = startTranslateMode(() => flushSync(show));
if (language || translating)
  void Promise.all([language, translating]).then(show);
else show();
