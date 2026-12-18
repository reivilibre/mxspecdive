import assert from "node:assert/strict";
import { test } from "node:test";

import { githubLogins } from "./avatars.ts";

test("keeps GitHub logins, once each, and drops bots and ghosts", () => {
  assert.deepEqual(githubLogins(["richvdh", "tulir", "richvdh", "dependabot[bot]", "", "a b", "turt2live"]), [
    "richvdh",
    "tulir",
    "turt2live",
  ]);
});
