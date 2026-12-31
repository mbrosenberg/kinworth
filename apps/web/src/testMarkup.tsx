/** Static render for tests that must run without a DOM. */

import { createElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { I18nProvider } from "./i18n";
import { ThemeProvider } from "./theme";

/** German markup of one component inside the providers of the app. */
export function render(node: ReactElement): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}
