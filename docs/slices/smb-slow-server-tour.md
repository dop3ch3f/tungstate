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

## A second fault behind it

With the credits fixed, the same move stopped freezing and started failing:
"took >30s". A relay between the phone and the server showed that every reply
had come within a second. The app was losing them.

smb-rs wakes every 100 ms to see whether it should shut down. If a reply was
half read at that moment, it threw that half away and took the next bytes for
the start of a new message. The connection had lost its place, and nothing
after that made sense. Wi-Fi pauses for 100 ms all the time, so any large file
could meet this, on any NAS (afiffon/smb-rs#207).

## The change

- smb-rs 0.12.3 adds the credits from both answers. `Cargo.toml` now asks for
  at least that version. Its login library (`sspi`) moved with it.
- `vendor/smb-transport` is smb-rs's network layer with one fix: once a message
  has begun, keep reading until it is whole, or until nothing arrives for 30
  seconds. The project merged its own fix, but only for 0.14, which is not out,
  and 0.13 reports a wrong password as a protocol error. `vendor/README.md`
  says when to delete the folder.
- `a_server_that_is_slow_to_answer_never_runs_the_connection_dry` moves half a
  gigabyte on four threads, with a server that gives out 256 credits instead of
  8192. On a slow disk the old version hangs and the new one takes 23 seconds.
  CI's disk is fast, so there it only shows nothing else broke; bind-mount the
  share from a Mac folder to see the fault.
- `a_reply_that_pauses_half_way_is_still_read_whole` reads through a relay that
  stops for a quarter of a second inside each large reply. It fails every time
  without the fix.

## Still open

- A wait for credits has no time limit inside smb-rs, so Stop could not
  interrupt one if credits were ever lost another way.
- A full server shows a raw status (`0xc000007f`) instead of plain words.
