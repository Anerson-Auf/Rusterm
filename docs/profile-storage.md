# Connection history and host keys

On Windows the data directory is `%LOCALAPPDATA%\Rusterm`. Close Rusterm before copying it. Keep the directory private. Server names, account names and key paths can identify your infrastructure.

## Saved servers

[Saved servers](servers.md) keep names, folders, tags, favorites and login methods independently of the 20 most recent connections. A newer build can change the database format on first launch. Keep a copy of the data directory before switching builds. An older version may no longer be able to open the upgraded database.

## During an in-app update

Rusterm opens the existing database and prepares any schema changes in a transaction. The first window signals that it is ready. The profile writer waits for the updater to exit before committing the new format and processing queued writes.

If the new process exits before confirmation, the previous executable can still open the old database. A failed migration stops the candidate before it signals readiness. If the final commit fails after the updater has exited, Rusterm reports the storage error and leaves SSH login disabled. The local terminal stays available.

## Moving from profiles.json

Rusterm imports the recent connections in their original order, the pin for each host and port, and the accounts previously used for equipment checks. File keys stay as paths. Agent keys keep the selected provider and public fingerprint. A saved agent identity cannot confirm a server key.

Rusterm leaves `profiles.json` in place and saves a byte-for-byte copy as `profiles.json.bak`. If a backup with different contents exists, Rusterm stops the import. Keep both files and compare them before moving the old backup aside. A malformed entry or a failed write rolls back the import. After a successful import, edits to the JSON file have no effect.

## Subsequent launches

The database is `profiles.sqlite3`. The most recent 20 connections appear in the connection form. Removing a connection from that list by opening newer sessions keeps its trusted fingerprint. Changing the username or port does not grant another account access to equipment checks.

One background queue writes connection history and host verification decisions in order. Rusterm confirms a new host to the waiting SSH session only after the transaction commits. A different key for an existing host and port fails the check. If Rusterm cannot read the database or the schema is newer than the app, SSH login stays disabled. The local terminal remains available.
