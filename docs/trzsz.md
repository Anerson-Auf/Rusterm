# Trzsz over SSH

Open a connected SSH terminal, search for Trzsz in the command palette and choose upload or download. Enter a remote path including the filename. A relative path uses the login directory. Pick a local file, review the target and confirm the transfer.

The server needs a POSIX shell and trz for uploads or tsz for downloads. Rusterm uses a separate SSH exec channel and Trzsz protocol 1 with Base64 and zlib. It ignores any tunnel port advertised by the server.

Transfer one regular file of up to 1 GiB to a new name. Directories, overwrite and resume are disabled. The two sides confirm the filename, byte count and protocol checksum before completing. A download is published only after a successful exit. Check the destination on the server for partial uploads after a cancellation.

The optional interoperability test needs Python 3 and the trzsz-svr package.

```sh
cargo test --locked -p rusterm-session --lib exchange_with_trzsz -- --ignored
```
