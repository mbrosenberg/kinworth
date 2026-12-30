import assert from "node:assert/strict";
import { describe, it } from "node:test";

function historyQuery(ownerId: number | null): string {
  return ownerId == null ? "/api/history" : `/api/history?ownerId=${encodeURIComponent(String(ownerId))}`;
}

describe("history owner filter", () => {
  it("keeps the household path when no person is selected", () => {
    assert.equal(historyQuery(null), "/api/history");
  });

  it("adds the selected owner id to the history query", () => {
    assert.equal(historyQuery(2), "/api/history?ownerId=2");
  });
});
