# The relay: phones reach their PC over a server

Owner, 2026-12-29: the phone connection shall run through the owner's server and work with several users. Decided: **each person
their own PC** (nobody reaches anybody else's), **every Claude HUD user may use it**, **a port of its own** (what else
runs on that server stays untouched), and **that one port for all users** (47831; "I don't want to open tens of ports").

Stage: steps 1 and 2 are built, see the end.

## How it works
- `claude-relay` is a small program on the server. PC and phone both call it, it joins them and passes on what comes.
  What it passes on is the line of `claude-line`, encrypted between phone and PC: the relay can't read or change it.
- Each PC has a **room**: a key pair, kept in `phones.dat`. The room's name is the public key. The PC proves that it has the
  other half (Noise `NK`, the relay asks), so nobody can wait in a room that is not theirs. No accounts, no names.
- Who knows a room can only knock. To come in, a phone needs its own keys from the pairing, as before.
- An address of a PC is a list with commas. The relay is one more in it: `host:port/room`. The phone tries home and Tailscale
  first, then the relay. Phone apps up to v0.1.1 pass over it. Paired phones get the new list by themselves at the next `hello`.
- The PC keeps `SPARES` calls waiting at the relay. A phone gets one of them, and the PC calls again.

## On the wire (TCP, `claude-line/src/relay.rs`)
1. Caller: `CHR1`, one byte (`H` PC, `G` phone), the room (32 bytes).
2. PC only: relay sends 48 bytes, the PC answers with 48.
3. Relay: `0` are you there (the PC answers `0`), `1` go, `2` too much going on, `3` the PC is not there. After `1`: the line itself.

## Limits (strangers can use it; `Limits` in `claude-relay/src/lib.rs`)
Connections in all and per address, new ones per minute and address, waiting and joined ones per room, bytes per second per pair
and in all, silence. It keeps no log of who called: only counts.

## Steps
1. Relay, PC side, phone side, tests on one PC.
2. Settings in Claude HUD, text in the phone app.
3. On the server (`tools/relay-build.ps1`, then `tools/relay-install.ps1` there): folder, boot task as LOCAL SERVICE, one firewall rule for this exe. The owner forwards the port in the router.
4. A name of its own for the address; it goes into the public app as the default (`RELAY` in `phone.rs`, empty until then).
5. Try with the owner's phone on mobile data, then release both apps.

## State (2026-12-29)
- The relay 0.88.0 runs on the owner's server (task `ClaudeRelay`, `C:\Program Files\Claude Relay`, log in `C:\ProgramData\Claude Relay`). It answers in
  the home network.
- Open: the forward of TCP 47831 in the owner's router; the name for everybody a try over mobile data (step 5); then the release of v0.88.0
  (no tag yet).
- The owner's phone was added to the desktop from afar and connected over Tailscale. The app there is 0.88.0 without the last fix (a phone that leaves
  before its yes, `Phones::wished`): it comes with the next update.
- The name for everybody is `claudehud.duckdns.org` (owner, 2026-12-29), the default in `phone.rs`. It points to the right address; the owner does not want
  a task on the server that keeps it up to date, so a new home address has to be set on the DuckDNS page.
