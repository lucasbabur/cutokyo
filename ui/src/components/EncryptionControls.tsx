import { LockKeyhole } from "lucide-react";
import { useState } from "react";

import { useCommands, useCommandResource } from "../commands/context.js";
import type { EncryptionReceipt } from "../contracts.js";
import { LITERAL_TEXT } from "../domain/literalText.js";
import { useAnnounce } from "./Announcer.js";
import {
  Button,
  Disclosure,
  LoadingState,
  Modal,
  SuccessMessage,
  formatDateTime,
} from "./Primitives.js";
import { PASSKEY_MIN_CHARS, useHistoryLocked } from "./VaultGate.js";

export function EncryptionControls({
  onChanged,
}: {
  readonly onChanged: () => void;
}) {
  const commands = useCommands();
  const announce = useAnnounce();
  const locked = useHistoryLocked();
  const status = useCommandResource(
    () => commands.getEncryptionStatus(),
    `encryption-status-${String(locked)}`,
  );
  const [modal, setModal] = useState<"on" | "off" | null>(null);
  const [passkey, setPasskey] = useState("");
  const [repeated, setRepeated] = useState("");
  const [receipt, setReceipt] = useState<EncryptionReceipt | null>(null);
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const open = (next: "on" | "off") => {
    setError(null);
    setModal(next);
  };
  const close = () => {
    setError(null);
    setModal(null);
    setReceipt(null);
    setSaved(false);
    setPasskey("");
    setRepeated("");
  };
  const run = async (work: () => Promise<string>) => {
    setBusy(true);
    setError(null);
    try {
      announce(await work());
      status.reload();
      onChanged();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(false);
    }
  };
  const turnOn = () =>
    run(async () => {
      setReceipt(await commands.turnOnEncryption(passkey));
      return "History is encrypted. Save the recovery key.";
    });
  const turnOff = () =>
    run(async () => {
      await commands.turnOffEncryption();
      close();
      return "Encryption is off.";
    });
  const lock = () =>
    run(async () => {
      await commands.lockHistory();
      return "History is locked.";
    });

  const tooShort = passkey.length < PASSKEY_MIN_CHARS;
  const alert =
    error === null ? null : (
      <p className="form-error" role="alert">
        {error}
      </p>
    );
  return (
    <section className="panel" aria-labelledby="encryption-heading">
      <div className="panel__header">
        <div>
          <h2 id="encryption-heading">Encryption</h2>
        </div>
        <LockKeyhole aria-hidden="true" />
      </div>
      {status.state === "error" ? (
        <p className="form-error" role="alert">
          {status.error.message}
        </p>
      ) : null}
      {status.data?.state === "unlocked" ? (
        <>
          <p>
            History is encrypted. It locks on{" "}
            {formatDateTime(
              new Date(status.data.expires_at * 1000).toISOString(),
            )}
            .
          </p>
          <div className="control-row">
            <Button
              variant="primary"
              disabled={busy}
              onClick={() => void lock()}
            >
              Lock now
            </Button>
            <Button disabled={busy} onClick={() => open("off")}>
              Turn off…
            </Button>
          </div>
        </>
      ) : null}
      {status.data?.state === "off" ? (
        <>
          <p>
            Lock your history behind a passkey. Each unlock lasts 24 hours, and
            new sessions are still recorded while it is locked.
          </p>
          <div className="control-row">
            <Button onClick={() => open("on")}>Turn on…</Button>
          </div>
        </>
      ) : null}
      {modal === null ? alert : null}

      {modal === "on" ? (
        <Modal
          title={receipt === null ? "Encrypt your history" : "Recovery key"}
          closeDisabled={busy || (receipt !== null && !saved)}
          onClose={close}
          footer={
            receipt === null ? (
              <>
                <Button disabled={busy} onClick={close}>
                  Cancel
                </Button>
                <Button
                  variant="primary"
                  disabled={busy || tooShort || passkey !== repeated}
                  onClick={() => void turnOn()}
                >
                  {busy ? "Encrypting…" : "Encrypt history"}
                </Button>
              </>
            ) : (
              <Button variant="primary" disabled={!saved} onClick={close}>
                Done
              </Button>
            )
          }
        >
          {alert}
          {receipt === null ? (
            <div className="encryption-form">
              <label className="field-stack">
                <span>Passkey</span>
                <input
                  {...LITERAL_TEXT}
                  type="password"
                  disabled={busy}
                  value={passkey}
                  onChange={(event) => setPasskey(event.currentTarget.value)}
                  placeholder={`${PASSKEY_MIN_CHARS} characters or more`}
                />
              </label>
              <label className="field-stack">
                <span>Repeat the passkey</span>
                <input
                  {...LITERAL_TEXT}
                  type="password"
                  disabled={busy}
                  value={repeated}
                  onChange={(event) => setRepeated(event.currentTarget.value)}
                />
              </label>
              {repeated !== "" && passkey !== repeated ? (
                <p className="form-error">The two passkeys differ.</p>
              ) : null}
              {busy ? (
                <LoadingState label="Encrypting and checking a copy. A large history takes a few minutes" />
              ) : (
                <Disclosure>
                  This covers Cutokyo’s history and its backups. The files your
                  agents keep themselves, such as ~/.claude and ~/.codex, are
                  not encrypted. While unlocked, any program you run can read
                  your history. Copies made before now can remain in free disk
                  space.
                </Disclosure>
              )}
            </div>
          ) : (
            <div className="encryption-form">
              <SuccessMessage>Your history is encrypted.</SuccessMessage>
              <p>
                This key replaces a forgotten passkey. It is shown only once. If
                you lose both, nobody can open your history.
              </p>
              <code className="recovery-key">{receipt.recoveryKey}</code>
              <div className="control-row">
                <Button
                  onClick={() =>
                    void navigator.clipboard
                      .writeText(receipt.recoveryKey)
                      .then(() => announce("Recovery key copied."))
                      .catch(() => setError("Could not copy. Select the key."))
                  }
                >
                  Copy key
                </Button>
              </div>
              {receipt.plainBackupsElsewhere > 0 ? (
                <p>
                  {receipt.plainBackupsElsewhere} older{" "}
                  {receipt.plainBackupsElsewhere === 1 ? "backup" : "backups"}{" "}
                  outside the default folder stayed unencrypted.
                </p>
              ) : null}
              {receipt.backupProblem === null ? null : (
                <p className="form-error" role="alert">
                  Some older backups are still unencrypted:{" "}
                  {receipt.backupProblem}
                </p>
              )}
              <label className="check-row">
                <input
                  type="checkbox"
                  checked={saved}
                  onChange={(event) => setSaved(event.currentTarget.checked)}
                />
                <span>I saved the recovery key.</span>
              </label>
            </div>
          )}
        </Modal>
      ) : null}

      {modal === "off" ? (
        <Modal
          title="Turn off encryption?"
          closeDisabled={busy}
          onClose={close}
          footer={
            <>
              <Button disabled={busy} onClick={close}>
                Cancel
              </Button>
              <Button
                variant="danger"
                disabled={busy}
                onClick={() => void turnOff()}
              >
                {busy ? "Decrypting…" : "Decrypt history"}
              </Button>
            </>
          }
        >
          {alert}
          {busy ? (
            <LoadingState label="Decrypting and checking a copy" />
          ) : (
            <p>
              History and the backups in the default folder return to plain
              files that only your user account can open.
            </p>
          )}
        </Modal>
      ) : null}
    </section>
  );
}
