import { Copy } from "lucide-react";
import { useState } from "react";

import { useCommands, useCommandResource } from "../commands/context.js";
import {
  HARNESS_ORDER,
  type Harness,
  type SkillCopyPlan,
} from "../contracts.js";
import { HARNESS_NAMES, HarnessMark } from "./HarnessMark.js";
import {
  Button,
  Disclosure,
  ErrorState,
  LoadingState,
  Modal,
} from "./Primitives.js";

const skills = (count: number) =>
  `${count} ${count === 1 ? "skill" : "skills"}`;
const names = (harnesses: readonly Harness[]) =>
  harnesses.map((harness) => HARNESS_NAMES[harness]).join(", ");
const failures = (plan: SkillCopyPlan) =>
  plan.actions.filter((action) => action.status === "failed");

/** Says what was written, or nothing when no copy was. */
function receipt(applied: SkillCopyPlan): string | null {
  const written = applied.actions.filter(
    (action) => action.status !== "failed",
  );
  if (written.length === 0) return null;
  const perAgent = HARNESS_ORDER.map((harness) => ({
    harness,
    count: written.filter((action) => action.to.includes(harness)).length,
  }))
    .filter(({ count }) => count > 0)
    .map(
      ({ harness, count }) => `${skills(count)} to ${HARNESS_NAMES[harness]}`,
    );
  return `Copied ${perAgent.join(" and ")}. Restart the agent to load them.`;
}

/** Joins entries that differ only in their destination agent, keeping order. */
function merge<T extends { readonly to: readonly Harness[] }>(
  entries: readonly T[],
  key: (entry: T) => string,
): T[] {
  const merged = new Map<string, T>();
  for (const entry of entries) {
    const previous = merged.get(key(entry));
    merged.set(
      key(entry),
      previous === undefined
        ? entry
        : { ...previous, to: [...previous.to, ...entry.to] },
    );
  }
  return [...merged.values()];
}

/** Copies every user-level skill of one agent into others, after a preview. */
export function CopySkills({
  present,
  onClose,
  onComplete,
}: {
  /** Agents with something installed; they start selected as destinations. */
  readonly present: ReadonlySet<Harness>;
  readonly onClose: () => void;
  readonly onComplete: (message: string) => void;
}) {
  const commands = useCommands();
  const [from, setFrom] = useState<Harness>("claude_code");
  const [chosen, setChosen] = useState<ReadonlySet<Harness>>(present);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<SkillCopyPlan | null>(null);
  const [error, setError] = useState<string | null>(null);

  const to = HARNESS_ORDER.filter(
    (harness) => harness !== from && chosen.has(harness),
  );
  const key = `${from}:${to.join(",")}`;
  // The key travels with the plan, so a plan for an earlier choice is never offered.
  const preview = useCommandResource(
    async () => ({
      key,
      plan: to.length === 0 ? null : await commands.copySkills(from, to, false),
    }),
    key,
  );
  const plan = preview.data?.key === key ? preview.data.plan : null;
  const shown = result ?? plan;
  const total = new Set(plan?.actions.map((action) => action.name)).size;

  const copy = async () => {
    setBusy(true);
    setError(null);
    try {
      const applied = await commands.copySkills(from, to, true);
      if (failures(applied).length > 0) setResult(applied);
      // The agents can change after the preview, leaving nothing to write.
      else onComplete(receipt(applied) ?? "Nothing to copy. The skills match.");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(false);
    }
  };

  // After a partial failure some copies were written, so the page must hear of them.
  const written = result === null ? null : receipt(result);
  const close = () => (written === null ? onClose() : onComplete(written));

  return (
    <Modal
      title="Copy skills"
      size="wide"
      onClose={close}
      closeDisabled={busy}
      footer={
        <>
          <Button disabled={busy} onClick={close}>
            {result === null ? "Cancel" : "Close"}
          </Button>
          {result === null ? (
            <Button
              variant="primary"
              disabled={busy || total === 0}
              onClick={() => void copy()}
            >
              <Copy aria-hidden="true" />
              {busy
                ? "Copying…"
                : total === 0
                  ? "Copy"
                  : `Copy ${skills(total)}`}
            </Button>
          ) : null}
        </>
      }
    >
      <div className="copy-skills">
        {error === null ? null : (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        {result === null ? (
          <div className="copy-skills__route">
            <label className="inline-field">
              <span>From</span>
              <select
                aria-label="Copy from"
                value={from}
                disabled={busy}
                onChange={(event) =>
                  setFrom(event.currentTarget.value as Harness)
                }
              >
                {HARNESS_ORDER.map((harness) => (
                  <option key={harness} value={harness}>
                    {HARNESS_NAMES[harness]}
                  </option>
                ))}
              </select>
            </label>
            <div
              className="copy-skills__targets"
              role="group"
              aria-label="Copy to"
            >
              <span aria-hidden="true">To</span>
              {HARNESS_ORDER.filter((harness) => harness !== from).map(
                (harness) => (
                  <label key={harness}>
                    <input
                      type="checkbox"
                      checked={chosen.has(harness)}
                      disabled={busy}
                      onChange={(event) => {
                        const next = new Set(chosen);
                        if (event.currentTarget.checked) next.add(harness);
                        else next.delete(harness);
                        setChosen(next);
                      }}
                    />
                    <HarnessMark harness={harness} /> {HARNESS_NAMES[harness]}
                  </label>
                ),
              )}
            </div>
          </div>
        ) : (
          <p className="form-error" role="alert">
            {failures(result).length} of {result.actions.length} copies failed.
            {written === null ? "" : " The others were written."}
          </p>
        )}
        {to.length === 0 ? (
          <p>Choose at least one agent to copy to.</p>
        ) : preview.state === "error" && result === null ? (
          <ErrorState
            title="Skills could not be compared"
            error={preview.error}
            onRetry={preview.reload}
          />
        ) : shown === null ? (
          <LoadingState label="Comparing skills" />
        ) : (
          <PlanDetails plan={shown} />
        )}
      </div>
    </Modal>
  );
}

function PlanDetails({ plan }: { readonly plan: SkillCopyPlan }) {
  const copies = merge(plan.actions, (action) =>
    JSON.stringify([
      action.name,
      action.operation,
      action.status,
      action.message,
      action.droppedFields,
    ]),
  );
  const left = merge(
    [
      ...plan.conflicts.map((entry) => ({ ...entry, to: [] })),
      ...plan.skipped.map((entry) => ({ ...entry, to: [entry.harness] })),
    ],
    (entry) => `${entry.name}:${entry.reason}`,
  );
  return (
    <>
      {plan.actions.length === 0 ? (
        <p>
          {plan.inSync > 0
            ? `Nothing to copy. ${skills(plan.inSync)} already match.`
            : "This agent has no skills that can be copied."}
        </p>
      ) : (
        <div
          className="copy-skills__list"
          tabIndex={0}
          role="region"
          aria-label="Copies"
        >
          <table>
            <thead>
              <tr>
                <th scope="col">Skill</th>
                <th scope="col">To</th>
                <th scope="col">Change</th>
              </tr>
            </thead>
            <tbody>
              {copies.map((action) => (
                <tr key={action.destination}>
                  <td title={action.destination}>
                    <strong>{action.name}</strong>
                    {action.droppedFields.map((field) => (
                      <small key={field}>{field}</small>
                    ))}
                    {action.status === "failed" ? (
                      <small className="form-error">{action.message}</small>
                    ) : null}
                  </td>
                  <td>{names(action.to)}</td>
                  <td>
                    {action.status === "failed"
                      ? "Failed"
                      : action.operation === "add"
                        ? "New"
                        : "Replaces a different copy"}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {left.length === 0 ? null : (
        <section className="manage-section" aria-label="Not copied">
          <h3>Not copied</h3>
          <ul className="note-list">
            {left.map((entry) => (
              <li key={`${entry.name}:${entry.reason}`}>
                <strong>{entry.name}</strong>
                {entry.to.length === 0 ? "" : ` (${names(entry.to)})`}:{" "}
                {entry.reason}
              </li>
            ))}
          </ul>
        </section>
      )}
      <Disclosure>
        Copies your own skills, not project ones. A replaced copy is kept for
        recovery.
      </Disclosure>
    </>
  );
}
