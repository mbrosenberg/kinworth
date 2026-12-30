import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { Header } from "./components/Header";
import { UndoToast } from "./components/UndoToast";
import { shouldDismissMenu } from "./components/useDismissableMenu";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import { UNDO_TIMEOUT_MS } from "./undo";

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

describe("menus and undo toast", () => {

  it("closes the menu on Escape or an outside click", () => {
    assert.equal(shouldDismissMenu({ type: "keydown", key: "Escape", targetInside: true }), true);
    assert.equal(shouldDismissMenu({ type: "keydown", key: "Enter", targetInside: true }), false);
    assert.equal(shouldDismissMenu({ type: "pointer", targetInside: false }), true);
    assert.equal(shouldDismissMenu({ type: "pointer", targetInside: true }), false);
  });

  it("keeps the header free of a global plus button and leaves family management reachable", () => {
    const html = render(
      createElement(Header, {
        view: "wealth",
        members: [{ id: 1, name: "Person A", kind: "person", sortOrder: 1 }],
        personFilter: null,
        pendingRefresh: false,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, /aria-haspopup="dialog"/);
    assert.doesNotMatch(html, />\+</);
    assert.match(html, new RegExp(de.header.profile));
    assert.match(html, new RegExp(de.personFilter.all));
    assert.doesNotMatch(html, /role="menuitem"/);
  });

  it("renders an undo toast above the mobile nav and at the desktop corner", () => {
    const html = render(
      createElement(UndoToast, {
        toastId: 1,
        kind: "deleted",
        pending: false,
        error: false,
        onUndo: () => undefined,
        onDismiss: () => undefined,
      }),
    );
    assert.match(html, /role="status"/);
    assert.match(html, new RegExp(de.undo.action));
    assert.match(html, new RegExp(de.undo.deleted));
    assert.match(html, new RegExp(de.undo.dismiss));
    assert.match(html, /bottom-\[calc\(5\.75rem\+env\(safe-area-inset-bottom\)\)\]/);
    assert.match(html, /safe-area-inset-left/);
    assert.match(html, /safe-area-inset-right/);
    assert.match(html, /sm:bottom-4/);
    assert.match(html, /sm:right-4/);
    assert.match(html, /min-h-11/);
    assert.equal(UNDO_TIMEOUT_MS >= 8000 && UNDO_TIMEOUT_MS <= 10000, true);
  });

  it("shows a restore error on the toast", () => {
    const html = render(
      createElement(UndoToast, {
        toastId: 2,
        kind: "saved",
        pending: false,
        error: true,
        onUndo: () => undefined,
        onDismiss: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.undo.failed));
    assert.match(html, new RegExp(de.undo.action));
  });
});
