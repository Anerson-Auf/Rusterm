# Moving a library

Open the command palette and choose Import or export settings. Export library creates a JSON file for another computer. Import library opens a comparison before writing to the local database.

Use the arrow keys to inspect a record and Space to include it. Click a row to toggle it. New items except commands skips existing records and command snippets. Review snippets individually. The file is plain text and any secrets typed into commands, tags or names travel with them.

A library can include language, appearance and shortcuts as one record, the saved startup layout, server addresses with jump routes, and command snippets. It omits passwords, private key paths, agent identities, trusted host keys and history. The startup layout contains no local server IDs. Importing it leaves open tabs alone and starts no connections.

Rusterm matches a server by folder, name, username, host, port and route. An update keeps the existing login and connection options. Snippets match by group and name. Ambiguous names add a record instead of overwriting one. Clear selection to keep your current entries. Import never removes missing items.

The library limit is 16 MiB, 5,000 servers and 5,000 snippets. Choose a new filename when exporting. If the destination changed during review, start the comparison again.
