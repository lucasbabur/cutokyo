# Encryption

Off by default. When on, Cutokyo's history can only be read for 24 hours after
you enter your passkey. Recording never stops: new events are encrypted even
while history is locked, and appear after the next unlock.

## Use it

In the app, open **Data controls → Encryption → Turn on**. In a terminal:

```bash
cutokyo encryption on        # choose a passkey, get a recovery key
cutokyo encryption unlock    # open history for 24 hours
cutokyo encryption lock      # close it now
cutokyo encryption status
cutokyo encryption recover   # forgot the passkey: set a new one with the recovery key
cutokyo encryption off       # return to plain files
```

Close the app before running `on` or `off` in a terminal. Commands ask for the
passkey; a script can pipe it to standard input, one line per question.

**Save the recovery key in a password manager.** It is shown once. If you lose it
and the passkey, nobody can open your history, including us.

## What is covered

| Encrypted | Not encrypted |
| --- | --- |
| The history database and its search index | Your agents' own files, such as `~/.claude` and `~/.codex` |
| Events waiting to be stored, and rejected ones | Settings, logs and crash records, which hold no session text |
| Backups in the default folder, including older ones | Backups you made elsewhere before turning encryption on |

## Limits

- While unlocked, any program running as you can read history. That is what lets
  your agents search it.
- The 24 hours count from the unlock and are checked at every read.
- Copies from before you turned encryption on can remain in free disk space,
  snapshots and other backup tools.
- On Linux the unlocked key lives in `$XDG_RUNTIME_DIR`, in memory, and a logout
  or restart locks history. On macOS and Windows it is in the system credential
  store until it expires, and is deleted the next time Cutokyo runs after that.

## Backups and other machines

Every backup carries `cutokyo-vault.json`, the locked box that holds its key. To
restore one on another machine:

```bash
cutokyo encryption unlock --backup <directory>
cutokyo restore <directory> --confirm
```

Do not delete `cutokyo-vault.json` from the data directory. Without it, neither
the passkey nor the recovery key can open anything.

## How it works

The database uses [SQLCipher](https://www.zetetic.net/sqlcipher/) (AES-256). A
random [age](https://age-encryption.org) key pair is made when you turn
encryption on. The database key is derived from its private half, which is
stored twice: encrypted by your passkey (scrypt) and by the recovery key. Waiting
events are encrypted to the public half, so recording needs no passkey.

Turning encryption on or off writes a converted copy, checks its integrity,
compares its history with the original, and only then replaces it. If the machine
stops halfway, the original is intact and the next start finishes the job.
