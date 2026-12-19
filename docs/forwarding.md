# SSH port forwarding

In an open SSH tab, choose Port forwarding in the status bar or press `Ctrl+Shift+P` and search for tunnels. Choose the direction, enter the ports and select Review. Check the account, server and destination before choosing Open tunnel. Esc returns to the form without opening a port.

Leave a local or SOCKS5 listening port blank for automatic assignment. The new row shows the assigned port, current connections and failures. Close returns to the terminal with the tunnel running. To release the port, choose Stop on its row. Remove clears a stopped or failed row. Each tab holds eight rows.

When you connect from a saved server, Review also offers Save to profile. Store up to eight rules there. Next time, open Port forwarding, review a saved rule and choose Open tunnel. Saving a rule never opens a listener. Remove from profile forgets the rule without closing a running tunnel or editing a workspace file.

Rules stay in the local profile database. Renaming a server preserves them. Changing the account, key, address, port or jump path clears them. Server exports omit them.

An authenticated SSH connection owns each tunnel. The local and SOCKS5 listeners bind to `127.0.0.1` on this computer. The remote listener requests `127.0.0.1` on the server. An SSH server administrator can override the bind address with [GatewayPorts](https://man.openbsd.org/sshd_config#GatewayPorts).

| Mode | Listener | Destination |
| --- | --- | --- |
| Local | This computer | A host and port reached by the SSH server |
| Remote | SSH server | A specific port on this computer's IPv4 loopback interface |
| SOCKS5 | This computer | A TCP destination requested by a local SOCKS5 client |

A local program can use a listening port without knowing the SSH password. Other users on the same machine can also reach the listener. Choose remote forwarding only for a trusted SSH server. It can reach the selected service and supplies the source address in each channel request.

## Limits and shutdown

- A local listening port of zero lets Windows pick a free port. Remote listeners require an explicit port.
- The [SOCKS5](https://www.rfc-editor.org/rfc/rfc1928.html) listener supports TCP CONNECT with no additional authentication. It sends DNS names to the SSH server. IPv4 and IPv6 destinations work too. BIND and UDP are unsupported.
- Each tunnel handles up to 16 simultaneous clients. A SOCKS handshake or channel opening can take up to ten seconds.
- Stopping a tunnel closes its connections. Remote channels must match the requested listener and report a loopback source. Rusterm declines new channels after Stop, even if the server refuses to cancel the listener. In that case disconnect the SSH session before reusing the port.
- Closing the SSH connection stops its tunnels. They do not restart on reconnect.

The [SSH connection protocol](https://www.rfc-editor.org/rfc/rfc4254.html#section-7) carries the connections as separate TCP channels. The loopback tests use an ephemeral SSH host key and a private echo service.

```powershell
cargo test --locked -p rusterm-session --test forwarding -j 4 -- --test-threads=2
```
