import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { ImportNotice } from "./components/ImportNotice";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";

describe("statement import notice", () => {
  function notice(lines: number[]): string {
    return renderToStaticMarkup(
      createElement(I18nProvider, { initial: "de" },
        createElement(ImportNotice, {
          parsed: 12,
          inserted: 10,
          duplicates: 2,
          sourceName: "sample.csv",
          skippedRows: lines.map((line) => ({ line, rowType: line % 2 === 0 ? "Transfer" : "Withdrawal" })),
        }),
      ),
    );
  }

  it("reports a clean import as a success", () => {
    const html = notice([]);
    assert.match(html, /bg-pine-soft/);
    assert.match(html, /sample\.csv/);
    assert.equal(html.includes(de.import.skippedOne), false);
  });

  it("names each skipped row with its line and type", () => {
    const one = notice([4]);
    assert.match(one, /bg-gold-soft/);
    assert.ok(one.includes(de.import.skippedOne));
    assert.ok(one.includes(de.import.skippedRow.replace("{line}", "4").replace("{type}", "Transfer")));

    const three = notice([3, 4, 9]);
    assert.ok(three.includes(de.import.skippedMany.replace("{count}", "3")));
    assert.ok(three.includes(de.import.skippedRow.replace("{line}", "3").replace("{type}", "Withdrawal")));
    assert.ok(three.includes(de.import.skippedRow.replace("{line}", "9").replace("{type}", "Withdrawal")));
  });

  it("summarizes a long list after the first five rows", () => {
    const html = notice([2, 3, 4, 5, 6, 7, 8]);
    assert.ok(html.includes(de.import.skippedMany.replace("{count}", "7")));
    assert.ok(html.includes(de.import.skippedRow.replace("{line}", "6").replace("{type}", "Transfer")));
    assert.equal(html.includes(de.import.skippedRow.replace("{line}", "7").replace("{type}", "Withdrawal")), false);
    assert.ok(html.includes(de.import.skippedMore.replace("{count}", "2")));
  });
});
