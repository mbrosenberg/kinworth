import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  accountPillarBadge,
  formatAccountDisplayLabel,
} from "./accountDisplay";
import type { FamilyMember } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

describe("account display labels", () => {
  it("joins institution, account name, and person", () => {
    assert.equal(
      formatAccountDisplayLabel(
        { key: "depot-a", name: "Free Depot", institution: "Sample Broker", ownerId: 1 },
        members,
        "de",
      ),
      "Sample Broker · Free Depot · Person A",
    );
  });

  it("does not repeat the institution when the account name already contains it", () => {
    assert.equal(
      formatAccountDisplayLabel(
        {
          key: "depot-a",
          name: "Sample Broker · Free Depot",
          institution: "Sample Broker",
          ownerId: 1,
        },
        members,
        "de",
      ),
      "Sample Broker · Free Depot · Person A",
    );
  });

  it("labels a joint owner as Gemeinsam", () => {
    assert.equal(
      formatAccountDisplayLabel(
        { key: "cash-joint", name: "Private Account", institution: "Sample Bank", ownerId: 3, kind: "cash" },
        members,
        "de",
      ),
      "Sample Bank · Private Account · Gemeinsam",
    );
  });

  it("uses Reserve for cash accounts and Frei for free depots", () => {
    assert.equal(accountPillarBadge({ category: "free_assets", kind: "cash" }, "de"), "Reserve");
    assert.equal(accountPillarBadge({ category: "free_assets", kind: "broker" }, "de"), "Frei");
    assert.equal(accountPillarBadge({ category: "pillar3a", kind: "broker" }, "de"), "Säule 3a");
    assert.equal(accountPillarBadge({ category: "pillar2", kind: "cash" }, "de"), "Säule 2");
  });
});
