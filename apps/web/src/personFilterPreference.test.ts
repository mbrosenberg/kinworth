import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  filterableMembers,
  parsePersonFilterValue,
  readInitialPersonFilter,
  readPersonFilterFromSearch,
  sanitizePersonFilter,
  sanitizedPersonSearch,
  serializePersonFilter,
} from "./personFilter";
import type { FamilyMember } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

describe("household person filter", () => {
  it("lists only non-joint members for the header pills", () => {
    assert.deepEqual(
      filterableMembers(members).map((member) => member.name),
      ["Person A", "Person B"],
    );
  });

  it("falls back to the household when a stored or URL id is joint or missing", () => {
    assert.equal(sanitizePersonFilter(null, members), null);
    assert.equal(sanitizePersonFilter(1, members), 1);
    assert.equal(sanitizePersonFilter(3, members), null);
    assert.equal(sanitizePersonFilter(99, members), null);
  });

  it("parses household aliases and numeric person ids", () => {
    assert.equal(parsePersonFilterValue(null), null);
    assert.equal(parsePersonFilterValue("haushalt"), null);
    assert.equal(parsePersonFilterValue("all"), null);
    assert.equal(parsePersonFilterValue("2"), 2);
    assert.equal(parsePersonFilterValue("joint"), null);
    assert.equal(serializePersonFilter(null), "haushalt");
    assert.equal(serializePersonFilter(1), "1");
  });

  it("prefers a URL person id over a stored joint id", () => {
    assert.equal(readPersonFilterFromSearch("?person=3"), 3);
    assert.equal(readPersonFilterFromSearch("?person=haushalt"), null);
    assert.equal(readPersonFilterFromSearch(""), undefined);
    const storage = {
      getItem: () => "3",
    };
    assert.equal(readInitialPersonFilter("?person=1", storage), 1);
    assert.equal(readInitialPersonFilter("", storage), 3);
    assert.equal(sanitizePersonFilter(readInitialPersonFilter("", storage), members), null);
  });

  it("clears a stale joint id from the URL after falling back to the household", () => {
    assert.equal(sanitizedPersonSearch("?person=3", null), "");
    assert.equal(sanitizedPersonSearch("?person=1&view=cashflow", 1), "?person=1&view=cashflow");
    assert.equal(sanitizedPersonSearch("", null), "");
  });
});
