# ZMODEM over SSH

In a connected SSH tab open the command palette and choose Transfer a file with ZMODEM. The server needs a POSIX shell and the rz and sz utilities. Rusterm runs one command on a separate SSH channel. Interactive input, shell output and SFTP stay separate.

Choose upload or download, enter the remote path including the filename, then pick the local source or a new destination. A relative path starts in the SSH login directory. Use letters, numbers, spaces, dots, underscores and hyphens in names. Parent components, leading options and shell syntax are rejected.

Transfer starts only after confirmation. The limit is one regular file of up to 1 GiB. Rusterm negotiates CRC-16, checks block positions and validates the remote exit status. Downloads use a temporary file in the destination folder. Uploads request overwrite protection. Check the server for partial files after an interruption.

The optional interoperability test runs rz and sz from PATH inside a temporary directory. Windows also needs Python 3 for anonymous pipes.

```sh
cargo test --locked -p rusterm-session --lib exchange_with_lrzsz -- --ignored
```
