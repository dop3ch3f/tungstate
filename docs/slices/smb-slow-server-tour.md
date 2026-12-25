# Moves to a slow NAS no longer stop for ever

Found on 25 December 2026 while recording the Google Play permission video.

## What happened

A 1.3 GB move from the phone reached 100% and stayed there. Nothing was being
sent, no error appeared, and Stop did nothing. The originals were untouched.

## Why

SMB is the protocol a NAS speaks. A client may only ask for as much as it has
credits for, and gets them back with each answer. A 1 MB read costs 16.

A server that needs a moment answers twice: "still working", then the result.
It hands the credits back on the first answer. smb-rs 0.12.1 threw the first
answer away, credits included. Each slow answer lost a few, until a request
needed 16 and 14 were left. No request was in flight to bring more, so it
waited for ever. The 30 second timeout covers waiting for an answer, not
waiting for credits, so it never fired.

A fast disk never answers "still working", which is why earlier tests passed.

## The change

- smb-rs 0.12.3 adds the credits from both answers. `Cargo.toml` now asks for
  at least that version. Its login library (`sspi`) moved with it.
- `a_server_that_is_slow_to_answer_never_runs_the_connection_dry` moves half a
  gigabyte on four threads, with a server that gives out 256 credits instead of
  8192. On a slow disk the old version hangs and the new one takes 23 seconds.

CI's disk is fast, so there the test only shows nothing else broke. To see the
fault, bind-mount the share from a Mac folder.

## Still open

- A wait for credits still has no time limit inside smb-rs, so Stop could not
  interrupt one if credits were ever lost another way.
- A full server shows a raw status (`0xc000007f`) instead of plain words.
