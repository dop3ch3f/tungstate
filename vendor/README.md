# Vendored crates

## smb-transport 0.12.3

The network layer of [smb-rs](https://github.com/afiffon/smb-rs) (MIT), as
published, with one fix: a reply that paused for over 100 ms part way, as Wi-Fi
does, was half forgotten, and the connection lost its place. Every reply after
it was lost too. Reported as afiffon/smb-rs#207.

Changed: `fill` in `src/tcp/transport.rs` and `receive_rest` in
`src/traits.rs` and `src/netbios/transport.rs`. The dev-dependencies are gone.
Look for "tungstate:".

The project's own fix is merged for 0.14. Its 0.13 loses the reason a sign-in
was refused, so a wrong password reads as a protocol error. When 0.14 is out,
delete this folder and the `[patch.crates-io]` entry. Both suites in
`crates/tungstate-backend-smb/tests/samba.rs` and
`crates/tungstate-cli/tests/smb.rs` have to pass.
