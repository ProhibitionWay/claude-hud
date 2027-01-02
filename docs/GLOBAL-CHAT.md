# Global Chat

Owner, 2026-12-31: a public chat for everybody who has Claude HUD, next to "Secure Chat". Text only, no keys to set up ("Less
secure, but it doesn't matter"), every message gone after 24 hours, the writer can edit and delete it, others can react with
emoji. No "Claude Requests" in it, and no Claude reads, judges or logs it. Chosen after questions:

- **No server that keeps messages.** They carry their time, are passed from PC to PC, and a PC that joins gets them from others.
- **They travel through the relay** (`docs/RELAY.md`), which passes them on to whoever is there and keeps none.
- **Each PC keeps its copies**, encrypted, for the 24 hours.
- **A nickname** of 3 to 12 characters.
- **"Vote To Remove":** with 3 votes a message is gone for everyone; a small red line under it says how many have voted.
- **500 characters**, 10 messages a minute.
- PC first, the phone later (added 2027-01-01).

Stage: released with v0.106.0 for testing (owner, 2027-01-01). The built-in relay runs on the owner's PC (`docs/RELAY.md`).

## On the phone
The phone app shows and uses the chat of the PC (`android/lib/global.dart`, `global/phone.rs`): one nickname, one copy of the
messages, and the phone connects to nothing new. It asks for the page every 2 seconds while the page is in front. What is
asked and said there is not written to `phones.log`.

## A relay of your own
Settings, Secure Chat, "Global Chat relay": `name` or `name:port`, empty for the built-in one. Only who has the same address
meets. The address holds in all open windows at once (`global-relay.txt` in the settings folder). The relay is `claude-relay` (`tools/relay-build.ps1`), installed on the PC that runs it with
`tools/relay-install.ps1 -ChatOnly`, which turns phones away. For others to reach it, the router forwards TCP 47831 to that PC
and a name (DuckDNS) points at the home address. Who runs it sees each caller's internet address and can read what is said,
and each caller can find out the address of that home.

## What it does not protect
- It is a public board. The key for the line is in the program, and the program is public: anybody who wants to, the one who
  runs the relay included, can read what is said.
- The relay sees each caller's internet address, as any server does. Other users don't.
- A nickname belongs to nobody: two can have the same.
- One person with several PCs or made-up keys can cast several votes.
- "Delete" takes it from the PCs of those who play by the rules. Nobody can unsend what was read or copied.
- What was said while you were away comes only if somebody who has it is there when you come.
- The copies on a PC are encrypted for its Windows user (`claude-link/src/secret.rs`): a program of that user can open them.
- While Claude HUD is closed, old copies stay in the file; they go when it next starts, before anything is shown.

## The line
- A third kind of caller at the relay, beside PC and phone: `CHR1`, `C`, the 32 bytes of the one hall. The relay answers `1` (go)
  or `2` (full). A relay from before Global Chat just hangs up.
- Frames both ways: length (4 bytes), a number (4 bytes), that many bytes (8 KB at most). Up, the number says to whom: `0`
  everybody else, `ffffffff` one of the others, else the one with that number. Down, it says from whom.
- From the relay itself (number `0`): an empty frame answers an empty one (is the line alive), 4 bytes say how many others are there.
- The relay keeps nothing. It limits how many are in the hall (all, and per address), bytes a second per caller and in all, and
  drops a caller that doesn't take what comes.
- Each frame is encrypted with ChaCha20-Poly1305 and a key that is part of the program.

## What is said
Inside a frame: `W` (send me what you have) or `R` and one record. A record is the writer's public key, a signature and a
small JSON: a post, a reaction or a vote. Each PC has a signing key of its own, made when the nickname is first chosen, so only
the writer can edit or delete a message, and nobody can react or vote in another's name.

Rules every PC holds to by itself, whatever it is sent:
- Older than 24 hours, or more than 5 minutes ahead: refused. A message ends 24 hours after it was first written.
- An edit has a higher version and the same time. Deleted stays deleted.
- More than 10 messages of one writer within a minute of each other, or 200 in all: refused. 2000 messages are kept at most.
- 3 votes of 3 others and the text is thrown away.
- Invisible characters that turn text around are taken out.

On joining, a PC sends its own records to everybody and asks two others for what they have.

## Files
`global.bin` (the records) and `global-me.bin` (signing key and nickname) in the app's folder, both encrypted (Windows DPAPI).

## Code
`claude-line/src/relay.rs` (the frames), `claude-relay/src/lib.rs` (the hall), `claude-hud/src/global.rs` with `global/`
(`store`: records and rules, `net`: the line, `page`: what is on screen).
