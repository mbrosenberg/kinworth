import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "node:test";

import { resolveTheme, THEME_STORAGE_KEY } from "./themePreference";

describe("theme preference", () => {
  it("follows the OS when nothing is stored", () => {
    assert.equal(resolveTheme(null, false), "light");
    assert.equal(resolveTheme(undefined, true), "dark");
  });

  it("lets a stored light or dark choice override the OS", () => {
    assert.equal(resolveTheme("light", true), "light");
    assert.equal(resolveTheme("dark", false), "dark");
  });

  it("ignores unknown stored values", () => {
    assert.equal(resolveTheme("system", true), "dark");
    assert.equal(resolveTheme("", false), "light");
  });

  it("applies the stored or OS theme before paint", () => {
    const html = readFileSync(join(import.meta.dirname, "../index.html"), "utf8");
    // The content security policy allows scripts from files only.
    assert.match(html, /<script src="\/theme\.js"><\/script>[\s\S]*<body>/);
    assert.doesNotMatch(html, /<script>/);
    const script = readFileSync(join(import.meta.dirname, "../public/theme.js"), "utf8");
    assert.match(script, new RegExp(THEME_STORAGE_KEY));
    assert.match(script, /prefers-color-scheme: dark/);
    assert.match(script, /classList\.add\("dark"\)/);
    assert.match(html, /viewport-fit=cover/);
  });

  it("uses the Dark Bento and Swiss slate palettes", () => {
    const css = readFileSync(join(import.meta.dirname, "index.css"), "utf8");
    assert.match(css, /--color-paper: #f8fafc;/);
    assert.match(css, /--color-card: #ffffff;/);
    assert.match(css, /--color-line: #e2e8f0;/);
    assert.match(css, /--color-ink: #0f172a;/);
    assert.match(css, /--color-pine: #059669;/);
    assert.match(css, /--color-paper: #0a0d12;/);
    assert.match(css, /--color-card: #11161f;/);
    assert.match(css, /--color-sand: #161d29;/);
    assert.match(css, /--color-line: #1e2633;/);
    assert.match(css, /--color-line-strong: #2a3547;/);
    assert.match(css, /--color-ink: #f1f5f9;/);
    assert.match(css, /--color-muted: #94a3b8;/);
    assert.match(css, /--color-pine: #34d399;/);
    assert.match(css, /--color-pine-hover: #10b981;/);
    assert.match(css, /--color-scrim: rgb\(2 6 12 \/ 0\.72\);/);
    assert.doesNotMatch(css, /#f4f1eb|#141311|#ece4d8|#1c1916/);
  });
});
