# SSH agent authentication

The SSH engine accepts `AuthMethod::Agent` with a provider and the full SHA-256 fingerprint of the user's public key. Keep the server fingerprint in `Config::fingerprint` separate.

Use `Agent::OpenSsh.keys().await` to populate a picker on request. The result contains algorithms and fingerprints for plain keys. Certificates are omitted because they can share a fingerprint with another identity. Set a deadline around interactive discovery.

On Windows the OpenSSH provider uses the local `openssh-ssh-agent` pipe. Pageant is a separate choice. On Unix the OpenSSH provider uses `SSH_AUTH_SOCK`.

After host verification the engine opens an agent connection, requests [direct session binding](https://github.com/openssh/openssh-portable/blob/master/PROTOCOL.agent) and looks up the selected fingerprint again. Agents that decline the extension can still sign. A missing key, failed signature or transport error ends the attempt. Rusterm never tries another key or forwards the agent. The authentication timeout includes the agent exchange.

Run `cargo test --locked -p rusterm-session --test agent` for the local fixture. It generates two identities and a server key. On Windows the test uses randomly named, local-only pipes.
