import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "node:test";

const root = join(import.meta.dirname, ".");

/** German UI words, stored as code points so this test file stays in English. */
const leakedUiWords = [
  "Verm\u00f6gen",
  "S\u00e4ule",
  "W\u00e4hrung",
  String.fromCharCode(66, 97, 114, 103, 101, 108, 100),
  String.fromCharCode(83, 112, 101, 105, 99, 104, 101, 114, 110),
  String.fromCharCode(75, 111, 110, 116, 111),
  String.fromCharCode(87, 101, 114, 116, 112, 97, 112, 105, 101, 114),
  String.fromCharCode(69, 105, 110, 115, 116, 97, 110, 100),
  String.fromCharCode(65, 110, 116, 101, 105, 108, 101),
  String.fromCharCode(65, 117, 115, 122, 117, 103),
];

function filesUnder(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) {
      return filesUnder(path);
    }
    return path.endsWith(".ts") || path.endsWith(".tsx") ? [path] : [];
  });
}

function stripComments(source: string): string {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:])\/\/.*$/gm, "$1");
}

describe("interface copy", () => {
  const sources = filesUnder(root).filter(
    (path) =>
      !path.endsWith(`${join("i18n", "de.ts")}`) && !path.endsWith(".test.ts") && !path.endsWith(".test.tsx"),
  );

  it("keeps German copy inside the German catalog", () => {
    const leaks = sources.flatMap((path) => {
      const text = readFileSync(path, "utf8");
      return leakedUiWords.filter((word) => text.includes(word)).map((word) => `${path}: ${word}`);
    });
    assert.deepEqual(leaks, []);
  });

  it("does not hardcode visible strings in components", () => {
    const violations = sources
      .filter((path) => path.endsWith(".tsx"))
      .flatMap((path) => jsxViolations(readFileSync(path, "utf8")).map((text) => `${path}: ${text}`));
    assert.deepEqual(violations, []);
  });
});

function jsxViolations(source: string): string[] {
  const stripped = stripComments(source);
  const violations: string[] = [];
  const textNodes = />\s*([A-Za-z][^<{}\n]*)\s*</g;
  let match: RegExpExecArray | null;
  while ((match = textNodes.exec(stripped))) {
    const text = match[1].trim();
    if (text.length > 0) {
      violations.push(text);
    }
  }
  const attributes = /\b(?:placeholder|aria-label|aria-description|title|alt)\s*=\s*"([^"]*[A-Za-z][^"]*)"/g;
  while ((match = attributes.exec(stripped))) {
    violations.push(match[1]);
  }
  return violations;
}
