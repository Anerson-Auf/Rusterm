# Comparing a library over WebDAV

Open Import or export settings, then WebDAV. Enter the full HTTPS URL of a private .json file in an existing folder. Use a WebDAV username and app password if needed. Rusterm clears the password field before the comparison and does not store the login.

Choose Compare for download to bring selected records into this computer. Choose Compare for upload to send local records. The left list shows changes, and the details show what a replacement would change. Pick items individually, check the address and confirm. Review snippet text before sharing. The [library file](library.md) is plain text.

Each direction starts with a fresh comparison. To sync two computers, download the changes you want, then compare for upload. Upload keeps unselected remote records. There is no background polling or automatic deletion.

Rusterm rejects redirects. Updates require a strong ETag and use If-Match. Creating a missing file uses If-None-Match with a wildcard. Use a WebDAV server that honors these conditions. If another client wrote to the file, repeat the comparison. If a connection drops during upload, check the file before retrying.
