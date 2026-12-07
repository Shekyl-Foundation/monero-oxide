# monero-oxide

> **Archived: this fork is no longer used.** It carried Shekyl's copy of the
> FCMP++ cryptography until shekyl-core moved those crates first-party in
> December 2026. They live in
> [shekyl-core](https://github.com/Shekyl-Foundation/shekyl-core) under
> `rust/`, where upstream monero-oxide's changes are read and ported by review;
> [`rust/UPSTREAM_WATCH.toml`](https://github.com/Shekyl-Foundation/shekyl-core/blob/dev/rust/UPSTREAM_WATCH.toml)
> records how far upstream has been read. The branch
> `chore/crypto-resync-from-tip` holds this fork's last state. Nothing here is
> maintained.

monero-oxide is an organization to maintain and develop the `monero-oxide`
family of libraries, implementing large swaths of the Monero protocol in Rust.
For information on the organization's information, please see our
[governance document](./Governance.md).

The organization primarily develops and maintains two crates (with many crates
underneath them):

- [`monero-oxide`](./monero-oxide): A Rust implementation of the Monero
  blockchain protocol.
- [`monero-wallet`](./monero-oxide/wallet): Wallet functionality for the Monero
  protocol.

The latest copy of the documentation is available [here](
  https://monero-oxide.github.io/monero-oxide/monero_wallet/index.html
).

We welcome contributions, either via making issues or opening pull requests.
For the latter, please see our [contributing guidelines](./Contributing.md).

To report a security issue, please see our [disclosure policy](./Security.md).
