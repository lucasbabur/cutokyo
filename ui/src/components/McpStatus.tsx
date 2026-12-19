import type { McpCheck } from "../contracts.js";

const LABELS: Record<McpCheck["status"], string> = {
  up: "Up",
  login_required: "Login needed",
  down: "Down",
  unknown: "Not checked",
};
/** Most urgent first, so a tool installed twice shows its worse copy. */
const URGENCY: readonly McpCheck["status"][] = [
  "down",
  "login_required",
  "unknown",
  "up",
];

export function worstCheck(
  checks: readonly (McpCheck | undefined)[],
): McpCheck | undefined {
  return checks
    .filter((check) => check !== undefined)
    .sort((a, b) => URGENCY.indexOf(a.status) - URGENCY.indexOf(b.status))[0];
}

export function McpStatusBadge({ check }: { readonly check: McpCheck }) {
  return (
    <span
      className={`quiet-badge mcp-status--${check.status}`}
      title={check.detail ?? undefined}
    >
      {LABELS[check.status]}
    </span>
  );
}
