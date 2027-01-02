# The relay: phones reach their PC over a server

Owner, 2026-12-29: the phone connection shall run through the owner's server and work with several users. Decided: **each person
their own PC** (nobody reaches anybody else's), **every Claude HUD user may use it**, **a port of its own** (what else
runs on that server stays untouched), and **that one port for all users** (47831; "I don't want to open tens of ports").

Stage: live, see the end.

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
1. Caller: `CHR1`, one byte (`H` PC, `G` phone, `C` Global Chat, see `docs/GLOBAL-CHAT.md`), the room (32 bytes).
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
- All five steps are done: tried by the owner with a phone over mobile data, without Tailscale. Released in v0.88.0, phone app v0.3.0.
- The relay 0.88.0 runs as the task `ClaudeRelay`, `C:\Program Files\Claude Relay`, log in `C:\ProgramData\Claude Relay`: counts, once an hour.
- Its name is `claudehud.duckdns.org`, the default in `phone.rs`. Nothing on the server keeps the name up to date (the owner's choice): if its address
  changes, the owner sets it on the DuckDNS page.
- A change of what is said on the wire needs a new relay on the server as well (`tools/relay-build.ps1`, `tools/relay-install.ps1`).

## The move to another built-in relay (2027-01-01)
- Until v0.105 the built-in relay was `claudehud.duckdns.org`. Now it is `frg-osiris.duckdns.org`, on the owner's PC (owner:
  "Everyone, built in"), so it is there only while that PC is on.
- While phones move, a PC on the built-in relay waits at both (`OLD_RELAY` in `phone.rs`) and gives phones both addresses, the
  new one first. A paired phone gets them at its next connection, wherever it is.
- Later, once phones have the new one, `OLD_RELAY` can go.
