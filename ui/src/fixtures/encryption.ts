import type { CommandClient, EncryptionStatus } from "../contracts.js";

const DAY_SECONDS = 24 * 60 * 60;
export const FIXTURE_PASSKEY = "correct horse";
export const FIXTURE_RECOVERY_KEY = "AGE-SECRET-KEY-1FIXTURE";

/** In-memory fixture only; real encryption is verified independently in Rust. */
export function createEncryptionFixture(
  startsLocked: boolean,
  changed: () => void,
): Pick<
  CommandClient,
  | "getEncryptionStatus"
  | "unlockHistory"
  | "recoverHistory"
  | "lockHistory"
  | "turnOnEncryption"
  | "turnOffEncryption"
> {
  let passkey = FIXTURE_PASSKEY;
  let status: EncryptionStatus = { state: startsLocked ? "locked" : "off" };
  const unlock = (): EncryptionStatus => {
    status = {
      state: "unlocked",
      expires_at: Math.floor(Date.now() / 1000) + DAY_SECONDS,
    };
    changed();
    return status;
  };
  return {
    getEncryptionStatus: () => Promise.resolve(status),
    async unlockHistory(entered) {
      if (entered !== passkey) throw new Error("the passkey is not correct");
      return Promise.resolve(unlock());
    },
    async recoverHistory(recoveryKey, newPasskey) {
      if (recoveryKey !== FIXTURE_RECOVERY_KEY)
        throw new Error("the recovery key is not correct");
      passkey = newPasskey;
      return Promise.resolve(unlock());
    },
    lockHistory() {
      status = { state: "locked" };
      changed();
      return Promise.resolve(status);
    },
    turnOnEncryption(entered) {
      passkey = entered;
      unlock();
      return Promise.resolve({
        recoveryKey: FIXTURE_RECOVERY_KEY,
        plainBackupsElsewhere: 0,
        backupProblem: null,
      });
    },
    turnOffEncryption() {
      status = { state: "off" };
      return Promise.resolve();
    },
  };
}
