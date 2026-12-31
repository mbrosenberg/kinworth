/**
 * Client render for interaction tests. Import this module first: it installs
 * the test DOM before React DOM loads.
 */

import { installTestDom } from "./installTestDom";
import { act, createElement, type ReactElement } from "react";
import { createRoot } from "react-dom/client";

import { I18nProvider } from "./i18n";
import { ThemeProvider } from "./theme";

/** Mount one component in German inside a fresh document. */
export async function renderClient(node: ReactElement) {
  installTestDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
  });
  return { host, root };
}

/** Change a controlled field the way a browser does, so React sees the new value. */
export function setNativeValue(element: HTMLInputElement | HTMLSelectElement, value: string) {
  const proto = element instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  const tracker = (element as unknown as { _valueTracker?: { setValue: (next: string) => void } })._valueTracker;
  tracker?.setValue(element.value);
  setter?.call(element, value);
  element.dispatchEvent(new window.InputEvent("input", { bubbles: true, data: value, inputType: "insertText" }));
  element.dispatchEvent(new window.Event("change", { bubbles: true }));
}
