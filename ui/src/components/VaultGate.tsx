import {
  type FormEvent,
  type PropsWithChildren,
  createContext,
  useContext,
  useEffect,
  useState,
} from "react";

import { useCommands } from "../commands/context.js";
import { LITERAL_TEXT } from "../domain/literalText.js";
import { BrandMark } from "./BrandMark.js";
import { Button } from "./Primitives.js";

/** Shortest passkey the vault accepts. */
export const PASSKEY_MIN_CHARS = 8;
/** How often an open window looks whether the 24 hours are over. */
const LOCK_CHECK_MS = 15_000;

export function UnlockScreen({
  onUnlocked,
}: {
  readonly onUnlocked: () => void;
}) {
  const commands = useCommands();
  const [recovering, setRecovering] = useState(false);
  const [recoveryKey, setRecoveryKey] = useState("");
  const [passkey, setPasskey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await (recovering
        ? commands.recoverHistory(recoveryKey, passkey)
        : commands.unlockHistory(passkey));
      onUnlocked();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setPasskey("");
      setBusy(false);
    }
  };

  return (
    <main className="boot-screen">
      <div className="boot-screen__mark" aria-hidden="true">
        <BrandMark />
      </div>
      <form
        className="unlock-form"
        aria-labelledby="unlock-heading"
        onSubmit={(event) => void submit(event)}
      >
        <h1 id="unlock-heading">
          {recovering ? "Set a new passkey" : "Your history is locked"}
        </h1>
        {recovering ? (
          <label className="field-stack">
            <span>Recovery key</span>
            <input
              {...LITERAL_TEXT}
              autoFocus
              type="password"
              value={recoveryKey}
              onChange={(event) => setRecoveryKey(event.currentTarget.value)}
            />
          </label>
        ) : null}
        <label className="field-stack">
          <span>{recovering ? "New passkey" : "Passkey"}</span>
          <input
            {...LITERAL_TEXT}
            key={String(recovering)}
            autoFocus={!recovering}
            type="password"
            minLength={recovering ? PASSKEY_MIN_CHARS : undefined}
            value={passkey}
            onChange={(event) => setPasskey(event.currentTarget.value)}
          />
        </label>
        {error === null ? null : (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <Button
          type="submit"
          variant="primary"
          disabled={
            busy || passkey === "" || (recovering && recoveryKey === "")
          }
        >
          {busy ? "Unlocking…" : "Unlock for 24 hours"}
        </Button>
        <Button
          variant="quiet"
          disabled={busy}
          onClick={() => {
            setRecovering(!recovering);
            setError(null);
          }}
        >
          {recovering ? "Use the passkey" : "Forgot the passkey?"}
        </Button>
      </form>
    </main>
  );
}

const LockedContext = createContext(false);

/** Whether the gate covers the app, for content that changes with it. */
export const useHistoryLocked = () => useContext(LockedContext);

/**
 * Covers the app while history is locked. The app stays mounted but hidden, so an
 * unsaved edit survives a lock that comes in the middle of it.
 */
export function VaultGate({ children }: PropsWithChildren) {
  const commands = useCommands();
  const [locked, setLocked] = useState(false);

  useEffect(() => {
    let current = true;
    const check = () =>
      void commands
        .getEncryptionStatus()
        .then((status) => {
          if (current) setLocked(status.state === "locked");
        })
        .catch(() => undefined);
    check();
    const timer = setInterval(check, LOCK_CHECK_MS);
    const stop = commands.onHistoryImported(check);
    globalThis.addEventListener("focus", check);
    return () => {
      current = false;
      clearInterval(timer);
      stop();
      globalThis.removeEventListener("focus", check);
    };
  }, [commands]);

  return (
    <LockedContext value={locked}>
      <div className="vault-content" hidden={locked}>
        {children}
      </div>
      {locked ? <UnlockScreen onUnlocked={() => setLocked(false)} /> : null}
    </LockedContext>
  );
}
