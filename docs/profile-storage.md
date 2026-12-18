# Connection history and host keys

On Windows the data directory is `%LOCALAPPDATA%\Rusterm`. Close Rusterm before copying it. Keep the directory private. Server names, account names and key paths can identify your infrastructure.

## Saved servers

Choose a name, optional group and login method on the connection form. Save adds a server without connecting or trusting a host key. Select an existing entry to edit it, or use + to start a new one. The star moves a saved entry above the other groups. Search by group, name or address here or with Ctrl+K. Only connection metadata is saved in this list. Removing an entry leaves connection history and trusted host keys intact.

Opening the server library upgrades the profile database to schema version 2 at startup. Older builds that only support version 1 cannot use the upgraded database.

## Moving from profiles.json

Rusterm imports the recent connections in their original order, the pin for each host and port, and the accounts previously used for equipment checks. File keys stay as paths. Agent keys keep the selected provider and public fingerprint. A saved agent identity cannot confirm a server key.

Rusterm leaves `profiles.json` in place and saves a byte-for-byte copy as `profiles.json.bak`. If a backup with different contents exists, Rusterm stops the import. Keep both files and compare them before moving the old backup aside. A malformed entry or a failed write rolls back the import. After a successful import, edits to the JSON file have no effect.

## Subsequent launches

The database is `profiles.sqlite3`. The most recent 20 connections appear in the connection form. Removing a connection from that list by opening newer sessions keeps its trusted fingerprint. Changing the username or port does not grant another account access to equipment checks.

One background queue writes connection history and host verification decisions in order. Rusterm confirms a new host to the waiting SSH session only after the transaction commits. A different key for an existing host and port fails the check. If Rusterm cannot read the database or the schema is newer than the app, SSH login stays disabled. The local terminal remains available.
