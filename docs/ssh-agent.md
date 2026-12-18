# SSH agent authentication

New connections start with OpenSSH. Enter your host and username, then stay with OpenSSH, switch to Pageant or select password or key file login. Search by algorithm or part of the fingerprint. Select a key and check the full fingerprint below the list before choosing Connect. Switching to an agent clears the password and key path fields.

Recent connections remember the provider and your key fingerprint. Refresh the list to pick a different key. Refresh keeps the selected key if it is still available, even when the agent returns the keys in a different order. No other key is selected automatically.

A server fingerprint identifies the machine you are connecting to. Verify it separately when Rusterm asks you to trust a new host.

## SSH engine

The SSH engine accepts `AuthMethod::Agent` with a provider and the full SHA-256 fingerprint of the user's public key. Keep the server fingerprint in `Config::fingerprint` separate.

Use `Agent::OpenSsh.keys().await` to populate a picker on request. The result contains algorithms and fingerprints for plain keys. Certificates are omitted because they can share a fingerprint with another identity. Set a deadline around interactive discovery.

On Windows the OpenSSH provider uses the local `openssh-ssh-agent` pipe. Pageant is a separate choice. On Unix the OpenSSH provider uses `SSH_AUTH_SOCK`.

After host verification the engine opens an agent connection, requests [direct session binding](https://github.com/openssh/openssh-portable/blob/master/PROTOCOL.agent) and looks up the selected fingerprint again. Agents that decline the extension can still sign. A missing key, failed signature or transport error ends the attempt. Rusterm never tries another key or forwards the agent. The authentication timeout includes the agent exchange.

Run `cargo test --locked -p rusterm-session --test agent` for the local fixture. It generates two identities and a server key. On Windows the test uses randomly named, local-only pipes.
