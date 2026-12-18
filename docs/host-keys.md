# A server changed its SSH key

Rusterm stops before sign-in if a server presents a different host key. Keep the saved key until you know why it changed. A rebuilt server, a different machine behind the same address and an intercepted connection can all produce this warning.

1. Check the host, port and jump route. Ask the administrator for the full new SHA256 fingerprint through an independent trusted channel. The connection error alone cannot establish trust.
2. Close other sessions to this host and port in all windows and stop any equipment checks. In [Saved servers](servers.md), forget passwords for all accounts at that address. For a password saved from the manual login form, choose Forget saved password on that form before replacing the key. Windows stores that entry under the old fingerprint. Rusterm cannot use it with the new key. Close any other running copies of Rusterm.
3. Choose Review key in the failed tab. Check the address and previous fingerprint. Enter the complete new fingerprint, including `SHA256:`. Esc cancels the review. Enter alone never changes a key.
4. Choose Replace saved key. If the fingerprint differs from the one presented by the server, or if someone changed the saved key during review, the update fails. Investigate before retrying.
5. Choose Reopen and sign in again. Rusterm never reconnects automatically after a key change.

The change applies to all usernames at the same hostname and port, including connections through jump hosts. A different port or alias keeps its own key. Server entries and recent visits stay in place.

Equipment checks require a successful direct password login for each account after the key change. An older profile with only a recent visit and no verified account also requires a fresh login.
